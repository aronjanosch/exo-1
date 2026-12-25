// The sky behind the air (#404): stars, a dim band of the galaxy and a black hole with its disc,
// standing where the sun stands so that light, shadows and reflections agree with it. Drawn with
// the opaque meshes and without depth, so the atmosphere pass dims it like any far thing.
// Lengths are in Schwarzschild radii. Light is bent by the usual pseudo-force -1.5 h² r / r⁵,
// which gives the exact photon paths; only rays that come near the hole are marched.
import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::{view, globals}};

struct DeepSky {
    // xyz towards the hole, w its distance (radii): larger is smaller on the sky
    hole: vec4<f32>,
    // xyz the disc's axis, w its outer radius
    axis: vec4<f32>,
    // x disc brightness, y star brightness, z turn speed (rad/s)
    light: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> look: DeepSky;

const INNER: f32 = 2.7;
const STEPS: i32 = 90;

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.1031);
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash3(i), hash3(i + vec3(1.0, 0.0, 0.0)), u.x), mix(hash3(i + vec3(0.0, 1.0, 0.0)), hash3(i + vec3(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash3(i + vec3(0.0, 0.0, 1.0)), hash3(i + vec3(1.0, 0.0, 1.0)), u.x), mix(hash3(i + vec3(0.0, 1.0, 1.0)), hash3(i + vec3(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

fn star_layer(d: vec3<f32>, cells: f32, px: f32, rare: f32) -> vec3<f32> {
    let p = d * cells;
    let c = floor(p);
    let pick = hash3(c + 91.7);
    if pick < rare { return vec3(0.0); }
    let at = c + 0.3 + 0.4 * vec3(hash3(c + 1.3), hash3(c + 7.9), hash3(c + 23.1));
    // Stars are points: at least a pixel wide, or they flicker as the ship turns.
    let size = max(px * cells * 1.1, 0.012);
    let off = length(cross(normalize(at), p));
    let mag = pow((pick - rare) / (1.0 - rare), 5.0) * 2.6 + 0.10;
    let warm = hash3(c + 47.0);
    return mix(vec3(0.66, 0.79, 1.0), vec3(1.0, 0.80, 0.58), warm) * mag * exp(-off * off / (size * size));
}

fn backdrop(d: vec3<f32>, px: f32) -> vec3<f32> {
    var c = star_layer(d, 34.0, px, 0.86) * 1.5 + star_layer(d.zxy, 83.0, px, 0.88) * 0.7;
    // The galaxy's band, broken by dust.
    let pole = normalize(vec3(0.42, 0.55, -0.72));
    let b = dot(d, pole);
    let cloud = value_noise(d * 4.1) * 0.55 + value_noise(d * 9.7 + 4.0) * 0.3 + value_noise(d * 23.0) * 0.15;
    let band = exp(-b * b * 16.0) * smoothstep(0.36, 0.78, cloud);
    c += band * mix(vec3(0.030, 0.042, 0.075), vec3(0.085, 0.050, 0.040), value_noise(d * 3.0 + 9.0));
    return c * look.light.y;
}

// Colour and cover of the disc where a ray passes its plane at `p`, moving along `dir`.
fn disc(p: vec3<f32>, dir: vec3<f32>, u: vec3<f32>, w: vec3<f32>, footprint: f32) -> vec4<f32> {
    let r = length(p);
    let outer = look.axis.w;
    if r < INNER || r > outer { return vec4(0.0); }
    let x = (r - INNER) / (outer - INNER);
    let ca = vec2(dot(p, u), dot(p, w)) / r;
    let turn = globals.time * look.light.z;
    let a = vec2(ca.x * cos(turn) - ca.y * sin(turn), ca.x * sin(turn) + ca.y * cos(turn));
    // Long threads: slow around the circle, fast across it, trailing outwards like a spiral.
    let lane = r + 1.1 * (value_noise(vec3(a * 1.7, r * 0.6)) - 0.5) + 0.25 * (value_noise(vec3(a * 6.0, r * 1.9)) - 0.5);
    let blur = 1.0 - smoothstep(0.1, 0.7, footprint * 14.0);
    // Ridged noise: thin bright crests with dark gaps between them.
    let n0 = value_noise(vec3(a * 1.9, lane * 1.6));
    let n1 = 1.0 - abs(2.0 * value_noise(vec3(a * 3.4 + 3.0, lane * 5.2)) - 1.0);
    let n2 = 1.0 - abs(2.0 * value_noise(vec3(a * 7.5 + 11.0, lane * 14.0)) - 1.0);
    let n3 = 1.0 - abs(2.0 * value_noise(vec3(a * 15.0 + 5.0, lane * 37.0)) - 1.0);
    let fine = mix(0.5, n2 * n2, blur) * 0.34 + mix(0.45, n3 * n3, 1.0 - smoothstep(0.1, 0.7, footprint * 37.0)) * 0.26;
    let threads = smoothstep(0.16, 0.80, n0 * 0.30 + n1 * n1 * 0.28 + fine);
    // Torn outer edge.
    let ragged = 1.0 - smoothstep(0.55, 1.0, x + (value_noise(vec3(a * 5.0, lane * 1.7)) - 0.5) * 0.7);
    let cover = clamp(ragged * smoothstep(0.0, 0.05, x) * (0.10 + 1.35 * threads), 0.0, 1.0);
    // Orbiting gas: the side coming towards us is brighter and whiter.
    let speed = sqrt(0.5 / max(r - 1.0, 0.6));
    let along = normalize(cross(look.axis.xyz, p));
    let shift = sqrt(1.0 - speed * speed) / (1.0 + speed * dot(along, dir));
    let heat = clamp(pow(INNER / r, 0.85) * (0.55 + 0.85 * threads) * shift, 0.0, 1.8);
    let red = vec3(0.62, 0.055, 0.004);
    let gold = vec3(1.0, 0.33, 0.045);
    let white = vec3(1.0, 0.83, 0.58);
    var c = mix(red, gold, smoothstep(0.18, 0.72, heat));
    c = mix(c, white, smoothstep(0.80, 1.55, heat));
    return vec4(c * (0.05 + 6.0 * heat * heat * heat) * look.light.x, cover);
}

// Broken dust lanes follow a fixed galactic plane independently of the
// nearest planet. Fade only the fine structure as pixels get wider.
fn galaxy(d: vec3<f32>, px: f32) -> vec3<f32> {
    let latitude = dot(d, normalize(vec3(0.42, 0.55, -0.72)));
    let broad = exp(-latitude * latitude * 14.0);
    if broad < 0.003 { return vec3(0.0); }
    let knots = value_noise(d * 8.0) - 0.5;
    let dust = value_noise(d * 25.7 + 4.0) - 0.5;
    let veil = latitude + 0.16 * knots + 0.065 * dust;
    let flecks = (value_noise(d * 102.0) - 0.5) * (1.0 - smoothstep(0.003, 0.01, px));
    let lane = exp(-veil * veil * 670.0);
    let core = exp(-veil * veil * 60.0) * (1.0 - 0.86 * lane);
    let clump = smoothstep(-0.32, 0.48, knots + dust * 0.8 + flecks * 0.48);
    return (vec3(0.016, 0.028, 0.066) * broad + vec3(0.13, 0.086, 0.075) * core) * (0.18 + 1.5 * clump);
}

fn night_sky(d: vec3<f32>, px: f32) -> vec3<f32> {
    let up = look.axis.xyz;
    let radius = look.light.w;
    let air = max(look.light.z, 1.0);
    let height = max(look.axis.w - radius, 0.0);
    let space = smoothstep(0.06, 0.94, height / air);
    let night = 1.0 - smoothstep(-0.24, 0.02, dot(up, look.hole.xyz));
    let visible = mix(night, 1.0, space);
    if visible < 0.001 { discard; }
    let elevation = dot(d, up);
    // The horizon dips below the local horizontal as the observer climbs.
    // Use the angular separation near the surface, then the closest approach
    // of the ray from space so the glow shrinks with the planet.
    let ratio = saturate(radius / max(look.axis.w, 1.0));
    let dip = sqrt(max(0.0, 1.0 - ratio * ratio));
    let tangent = look.axis.w * sqrt(max(0.0, 1.0 - elevation * elevation));
    let closest = select(height, tangent - radius, elevation < 0.0);
    let limb = exp(-abs(closest / air - 0.065) * 11.0);
    let horizon = mix(exp(-abs(elevation + dip) * 7.0), limb, space);
    let haze = mix(vec3(0.016, 0.052, 0.115), vec3(0.105, 0.028, 0.045), look.light.y) * horizon * night;
    let stars = star_layer(d, 38.0, px, 0.88) * 0.82 + star_layer(d.zxy, 94.0, px, 0.95) * 0.27;
    let light = (stars + galaxy(d, px) * 0.84) * (1.0 - 0.84 * horizon);
    return visible * (haze + light + vec3(0.0016, 0.0024, 0.006));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.world_position.xyz - view.world_position);
    let px = max(length(dpdx(d)), length(dpdy(d)));
    if look.hole.w == 0.0 { return vec4(night_sky(d, px), 1.0); }
    let far = look.hole.w;
    let outer = look.axis.w;
    var pos = -look.hole.xyz * far;
    var dir = d;
    var color = vec3(0.0);
    var clear = 1.0;
    var caught = false;
    let along = -dot(pos, d);
    let impact = length(pos + d * along);
    let bound = outer * 1.04;
    if along > 0.0 && impact < bound {
        // Straight up to the hole's neighbourhood: bending outside it is under a pixel's worth.
        pos += d * max(along - sqrt(bound * bound - impact * impact), 0.0);
        let u = normalize(cross(look.axis.xyz, vec3(0.31, 0.87, 0.39)));
        let w = cross(look.axis.xyz, u);
        let h = cross(pos, dir);
        let h2 = dot(h, h);
        for (var i = 0; i < STEPS; i++) {
            let r = length(pos);
            if r < 1.02 { caught = true; break; }
            if r > bound * 1.01 && dot(pos, dir) > 0.0 { break; }
            let dt = clamp(0.11 * (r - 0.75), 0.03, 0.9);
            dir += pos * (-1.5 * h2 / pow(r, 5.0)) * dt;
            let next = pos + dir * dt;
            let s0 = dot(pos, look.axis.xyz);
            let s1 = dot(next, look.axis.xyz);
            if s0 * s1 < 0.0 {
                let hit = mix(pos, next, s0 / (s0 - s1));
                let slant = max(abs(dot(normalize(dir), look.axis.xyz)), 0.12);
                let g = disc(hit, normalize(dir), u, w, px * far / slant);
                color += clear * g.a * g.rgb;
                clear *= 1.0 - g.a;
                if clear < 0.02 { break; }
            }
            pos = next;
        }
    }
    if !caught { color += clear * backdrop(normalize(dir), px); }
    // Gas too thin to see threads in still glows around the disc.
    let close = max(0.0, dot(d, look.hole.xyz));
    color += vec3(0.95, 0.40, 0.12) * look.light.x * (0.012 * pow(close, 30.0)) * f32(!caught);
    return vec4(color, 1.0);
}
