//! Spike 15, piece `valleys`: rivers cut into the uplifted chains on the macro grid, before the
//! drainage. Each round routes the water anew and lets it cut by stream power where enough of it
//! gathers, so a valley starts at the chain's foot and works its way in; above a cut the walls
//! give way to a set slope. Crests, with little water, keep their height until a valley head
//! reaches them: that is a pass. Idea: uplift against fluvial erosion (Tzathas et al.,
//! Eurographics 2024); the steps here are the drainage's own.
use crate::drainage::{accumulate, erode, key, route, Mesh};
use crate::recipe::{Erosion, ValleySpec};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Below this much chain a node is left as it is, and the water ends there.
const OUTSIDE: f32 = 0.02;

/// The ground with valleys in it: `h0` where there is no chain, never above `h0`, and never
/// lowered below the chains' foot. `chain` is the plates' mask per node, `spec` in metres at this
/// radius.
pub fn grow(mesh: &impl Mesh, h0: &[f32], chain: &[f32], sea_level: f32, spec: &ValleySpec) -> Vec<f32> {
    let n = mesh.len();
    let foot = sea_level + spec.foot_m as f32;
    let outside: Vec<bool> = (0..n).map(|v| mesh.is_node(v) && (chain[v] < OUTSIDE || h0[v] <= foot)).collect();
    let area: Vec<f32> = (0..n).map(|v| if mesh.is_node(v) { mesh.area_m2(v) as f32 } else { 0.0 }).collect();
    let step = Erosion { iterations: 1, strength: spec.strength, area_exponent: 0.5, max_m: spec.max_step_m };
    let channel = (spec.channel_km2 * 1e6).sqrt() as f32;
    let mut h = h0.to_vec();
    for _ in 0..spec.rounds {
        let r = route(mesh, &h, &outside, &[]);
        // The erosion takes the root of this: nothing below the channel's catchment, and fading
        // with the chain.
        let flow: Vec<f32> = accumulate(&r, &area).iter().zip(chain).map(|(a, c)| ((a.sqrt() - channel).max(0.0) * c.min(1.0)).powi(2)).collect();
        erode(mesh, &r, &flow, &mut h, foot, &step);
        walls(mesh, &mut h, h0, &outside, spec.wall_slope as f32);
    }
    h
}

/// Lowers the ground beside every cut to at most `slope` above it, lowest first, and so on up.
fn walls(mesh: &impl Mesh, h: &mut [f32], h0: &[f32], outside: &[bool], slope: f32) {
    let mut heap: BinaryHeap<Reverse<(u32, u32)>> = (0..mesh.len()).filter(|&v| mesh.is_node(v) && h[v] < h0[v]).map(|v| Reverse((key(h[v]), v as u32))).collect();
    let mut nb = Vec::with_capacity(16);
    while let Some(Reverse((at, v))) = heap.pop() {
        let v = v as usize;
        if at != key(h[v]) {
            continue;
        }
        mesh.neighbours(v, &mut nb);
        for &u in &nb {
            // Never more than was cut below it, so ground steeper than the slope on its own stays.
            let top = (h[v] + slope * mesh.dist_m(u, v) as f32).max(h0[u] - (h0[v] - h[v]));
            if !outside[u] && h[u] > top {
                h[u] = top;
                heap.push(Reverse((key(top), u as u32)));
            }
        }
    }
}
