//! Spike 15, piece `valleys`: rivers cut into the uplifted chains on the macro grid, before the
//! drainage. Each round routes the water anew and lets it cut by stream power where enough of it
//! gathers, so a valley starts at the chain's foot and works its way in; above a cut the walls
//! give way to a set slope. Crests, with little water, keep their height until a valley head
//! reaches them: that is a pass. Idea: uplift against fluvial erosion (Tzathas et al.,
//! Eurographics 2024); the steps here are the drainage's own.
use crate::drainage::{accumulate, erode, key, route, Mesh, RadixHeap, NONE};
use crate::recipe::{Erosion, ValleySpec};

/// Below this much chain a node is left as it is, and the water ends there.
const OUTSIDE: f32 = 0.02;

/// The ground with valleys in it: `h0` where there is no chain, never above `h0`, and never
/// lowered below the chains' foot. `chain` is the plates' mask per node, `spec` in metres at this
/// radius.
///
/// Water ends where it leaves the chains, so each connected patch of them is cut by itself (on all
/// cores) and only its own nodes and the ring round them are ever visited.
pub fn grow(mesh: &impl Mesh, h0: &[f32], chain: &[f32], sea_level: f32, spec: &ValleySpec) -> Vec<f32> {
    let n = mesh.len();
    let foot = sea_level + spec.foot_m as f32;
    let outside: Vec<bool> = (0..n).map(|v| mesh.is_node(v) && (chain[v] < OUTSIDE || h0[v] <= foot)).collect();
    let patches = patches(mesh, &outside);
    let mut h = h0.to_vec();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get()).min(patches.len());
    let cut = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut done = Vec::new();
                    let mut local = vec![NONE; n];
                    while let Some(nodes) = patches.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        let patch = Patch::new(mesh, nodes, &mut local);
                        done.push((nodes, carve(&patch, h0, chain, &outside, foot, spec)));
                    }
                    done
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect::<Vec<_>>()
    });
    // (Patches share only nodes outside the chains, and those keep `h0`.)
    for (nodes, heights) in cut {
        for (&v, z) in nodes.iter().zip(heights) {
            if !outside[v as usize] {
                h[v as usize] = z;
            }
        }
    }
    h
}

/// The connected patches of nodes inside the chains, each with the outside nodes beside it, in
/// node order (ties in the flood go by it), largest first.
fn patches(mesh: &impl Mesh, outside: &[bool]) -> Vec<Vec<u32>> {
    let n = mesh.len();
    let inside = |v: usize| mesh.is_node(v) && !outside[v];
    // Union-find over inside nodes and the outside nodes they touch: two patches meeting at one
    // outside node go together.
    let mut root: Vec<u32> = (0..n as u32).collect();
    fn find(root: &mut [u32], mut v: u32) -> u32 {
        while root[v as usize] != v {
            root[v as usize] = root[root[v as usize] as usize];
            v = root[v as usize];
        }
        v
    }
    let mut member = vec![false; n];
    let mut nb = Vec::with_capacity(16);
    for v in (0..n).filter(|&v| inside(v)) {
        member[v] = true;
        mesh.neighbours(v, &mut nb);
        for &u in &nb {
            member[u] = true;
            let (a, b) = (find(&mut root, v as u32), find(&mut root, u as u32));
            if a != b {
                root[a.max(b) as usize] = a.min(b);
            }
        }
    }
    let mut id = vec![NONE; n];
    let mut out: Vec<Vec<u32>> = Vec::new();
    for v in (0..n).filter(|&v| member[v]) {
        let r = find(&mut root, v as u32) as usize;
        if id[r] == NONE {
            id[r] = out.len() as u32;
            out.push(Vec::new());
        }
        out[id[r] as usize].push(v as u32);
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.len()));
    out
}

/// A patch of the mesh as a mesh of its own, numbered from 0 in the same order.
struct Patch<'a, M> {
    mesh: &'a M,
    nodes: &'a [u32],
    /// Neighbours of node `v`: `near[start[v]..start[v + 1]]`.
    start: Vec<u32>,
    near: Vec<u32>,
}

impl<'a, M: Mesh> Patch<'a, M> {
    /// `local` maps the mesh's nodes to the patch's: all `NONE`, and left so.
    fn new(mesh: &'a M, nodes: &'a [u32], local: &mut [u32]) -> Self {
        for (i, &v) in nodes.iter().enumerate() {
            local[v as usize] = i as u32;
        }
        let (mut start, mut near) = (Vec::with_capacity(nodes.len() + 1), Vec::with_capacity(8 * nodes.len()));
        let mut nb = Vec::with_capacity(16);
        start.push(0);
        for &v in nodes {
            mesh.neighbours(v as usize, &mut nb);
            near.extend(nb.iter().map(|&u| local[u]).filter(|&u| u != NONE));
            start.push(near.len() as u32);
        }
        for &v in nodes {
            local[v as usize] = NONE;
        }
        Patch { mesh, nodes, start, near }
    }
}

impl<M: Mesh> Mesh for Patch<'_, M> {
    fn len(&self) -> usize {
        self.nodes.len()
    }
    #[inline]
    fn neighbours(&self, v: usize, out: &mut Vec<usize>) {
        out.clear();
        out.extend(self.near[self.start[v] as usize..self.start[v + 1] as usize].iter().map(|&u| u as usize));
    }
    #[inline]
    fn dist_m(&self, a: usize, b: usize) -> f64 {
        self.mesh.dist_m(self.nodes[a] as usize, self.nodes[b] as usize)
    }
    fn area_m2(&self, v: usize) -> f64 {
        self.mesh.area_m2(self.nodes[v] as usize)
    }
}

/// The valleys of one patch: its new heights, in the patch's order.
fn carve<M: Mesh>(patch: &Patch<M>, h0: &[f32], chain: &[f32], outside: &[bool], foot: f32, spec: &ValleySpec) -> Vec<f32> {
    let pick = |v: &[f32]| patch.nodes.iter().map(|&g| v[g as usize]).collect::<Vec<f32>>();
    let (h0, chain) = (pick(h0), pick(chain));
    let outside: Vec<bool> = patch.nodes.iter().map(|&g| outside[g as usize]).collect();
    let area: Vec<f32> = (0..patch.len()).map(|v| patch.area_m2(v) as f32).collect();
    let step = Erosion { iterations: 1, strength: spec.strength, area_exponent: 0.5, max_m: spec.max_step_m };
    let channel = (spec.channel_km2 * 1e6).sqrt() as f32;
    let mut h = h0.clone();
    for _ in 0..spec.rounds {
        let r = route(patch, &h, &outside, &[]);
        // The erosion takes the root of this: nothing below the channel's catchment, and fading
        // with the chain.
        let flow: Vec<f32> = accumulate(&r, &area).iter().zip(&chain).map(|(a, c)| ((a.sqrt() - channel).max(0.0) * c.min(1.0)).powi(2)).collect();
        erode(patch, &r, &flow, &mut h, foot, &step);
        walls(patch, &mut h, &h0, &outside, spec.wall_slope as f32);
    }
    h
}

/// Lowers the ground beside every cut to at most `slope` above it, lowest first, and so on up.
fn walls(mesh: &impl Mesh, h: &mut [f32], h0: &[f32], outside: &[bool], slope: f32) {
    let mut heap = RadixHeap::new();
    for v in (0..mesh.len()).filter(|&v| h[v] < h0[v]) {
        heap.push(key(h[v]) as u64, v as u32);
    }
    let mut nb = Vec::with_capacity(16);
    while let Some((at, v)) = heap.pop() {
        let v = v as usize;
        if at != key(h[v]) as u64 {
            continue;
        }
        mesh.neighbours(v, &mut nb);
        for &u in &nb {
            // Never more than was cut below it, so ground steeper than the slope on its own stays.
            let top = (h[v] + slope * mesh.dist_m(u, v) as f32).max(h0[u] - (h0[v] - h[v]));
            if !outside[u] && h[u] > top {
                h[u] = top;
                heap.push(key(top) as u64, u as u32);
            }
        }
    }
}
