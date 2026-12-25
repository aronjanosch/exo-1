// Terrain material (#66): StandardMaterial lighting with our own base colour.
// Ground on flats, rock on steep faces (radial up per fragment), strata bands on rock keyed by
// height above the base radius, a cap high up, a grain near the camera. Patterns are solid 3D
// noise in planet space: no projection, so no seams at chunk or cube-face edges and no
// stretching on cliffs (what triplanar mapping is for with textures). No colour constants here:
// every colour comes from the recipe (vertex palette and the uniform).
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    mesh_view_bindings::view,
};
@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct TerrainLook {
    // xyz planet centre in render space, w base radius
    centre: vec4<f32>,
    // x sea height above the base radius, y/z rock slope start/full (deg), w strata band (m)
    shape: vec4<f32>,
    strata0: vec4<f32>,
    strata1: vec4<f32>,
    strata2: vec4<f32>,
    strata3: vec4<f32>,
    // rgb cap colour, w cap height above sea (m)
    cap: vec4<f32>,
    // x cap fade (m), y strata jitter (m), z detail strength, w detail far (m)
    misc: vec4<f32>,
    // x number of strata colours, y how uneven the bands are (0..1), z their strength,
    // w how much of the cap steep faces lose (0..1)
    counts: vec4<f32>,
    // rgb ground tint deep under water, w depth (m) where it is full
    water: vec4<f32>,
    // rgb wet band along the shore, w its half width (m)
    shore: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> look: TerrainLook;
// w: how much the ambient light takes a sky tone from above and a ground tone from below
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var<uniform> sky: vec4<f32>;

struct Rock {
    // rgb talus colour, w the number of layers
    talus: vec4<f32>,
    // per layer: rgb colour, w its top above the base radius (m); from the bottom up
    layers: array<vec4<f32>, 32>,
    // xyz the region's east, w the layers' rise per metre that way; then north the same
    east: vec4<f32>,
    north: vec4<f32>,
    // two faults: normal (east, north), distance along it, step (m)
    faults: array<vec4<f32>, 2>,
    // x the planet's radius (m), y enables the basalt experiment
    shape: vec4<f32>,
    // per painted rock (granite, basalt, slate): rgb light, w 1 to paint; rgb dark
    paint: array<vec4<f32>, 6>,
}

// How far the layers are lifted here (badlands.rs `lift`).
fn badlands_lift(up: vec3<f32>) -> f32 {
    let p = vec2(dot(up, badlands.east.xyz), dot(up, badlands.north.xyz)) * badlands.shape.x;
    var lift = p.x * badlands.east.w + p.y * badlands.north.w;
    for (var i = 0; i < 2; i++) {
        let f = badlands.faults[i];
        lift += f.w * smoothstep(-25.0, 25.0, dot(p, f.xy) - f.z);
    }
    return lift;
}
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var<uniform> badlands: Rock;

// The badlands' rock at height `h`: its layer, thin darker seams, dark varnish streaked down the
// cliffs and lighter scree on the slopes under them. Far away the layers fade to their mean.
fn badlands_rock(rel: vec3<f32>, h: f32, slope: f32) -> vec3<f32> {
    let n = i32(badlands.talus.w);
    let z = h - badlands_lift(normalize(rel)) + (value_noise(rel * 0.006) - 0.5) * 7.0 + (value_noise(rel * 0.04) - 0.5) * 1.6;
    var k = 0;
    var below = badlands.layers[0].w - 60.0;
    while k < n - 1 && z >= badlands.layers[k].w {
        below = badlands.layers[k].w;
        k += 1;
    }
    var c = badlands.layers[k].rgb;
    // Seams a few metres thick inside a layer.
    // Stepped, so their edges are sharp at any distance they can be told apart.
    let seam = value_noise(vec3(floor(z / 2.6) * 0.7 + 0.5, 5.3, 1.7));
    c *= mix(1.0, 0.82 + 0.36 * seam, 1.0 - smoothstep(0.8, 3.0, fwidth(h)));
    // A border a pixel wide to the layer below.
    if k > 0 {
        c = mix(badlands.layers[k - 1].rgb, c, smoothstep(0.0, max(fwidth(h), 0.15), z - below));
    }
    var mean = vec3(0.0);
    for (var i = 0; i < n; i++) {
        mean += badlands.layers[i].rgb;
    }
    c = mix(c, mean / f32(max(n, 1)), smoothstep(8.0, 30.0, fwidth(h)));
    // Joints: the face breaks into blocks some metres across, and into grain.
    let block = value_noise(vec3(rel.x * 0.16, rel.y * 0.16, rel.z * 0.16) + vec3(floor(z / 5.5) * 7.3));
    c *= mix(1.0, 0.84 + 0.32 * block, 1.0 - smoothstep(1.0, 4.0, fwidth(h)));
    c *= mix(1.0, 0.9 + 0.2 * value_noise(rel * 0.55), 1.0 - smoothstep(0.3, 1.2, fwidth(h)));
    let cliff = smoothstep(48.0, 66.0, slope);
    // Streaks run down: the noise hardly changes with height.
    let across = rel - normalize(rel) * h;
    let streak = smoothstep(0.45, 0.75, value_noise(across * 0.11 + vec3(h * 0.004)) * 0.6 + value_noise(across * 0.031 + 7.0 + vec3(h * 0.006)) * 0.4);
    c *= 1.0 - 0.42 * cliff * streak;
    let scree = smoothstep(20.0, 30.0, slope) * (1.0 - cliff);
    // Close by, upright cracks in the rock faces.
    let crack = smoothstep(0.03, 0.0, abs(value_noise(across * 0.3 + vec3(h * 0.012)) - 0.5));
    c *= 1.0 - 0.25 * crack * cliff * (1.0 - smoothstep(0.1, 0.6, fwidth(h)));
    return mix(c, badlands.talus.rgb, scree * 0.6);
}

struct Far {
    // x, y: camera distance where the far maps start and are all (m; y 0 = none), z normal
    // exaggeration, w occlusion strength
    fade: vec4<f32>,
    surface: vec4<f32>,
    deep: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> far: Far;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var far_color: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var far_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var far_normal: texture_cube<f32>;

// Equal-angle cube map, as planet_core::farmap::cube_dir bakes it.
// A rock face at `rel` (height `h`): 1 granite, 2 basalt, 3 slate.
fn region_rock(rel: vec3<f32>, h: f32, kind: f32, light: vec3<f32>, dark: vec3<f32>) -> vec3<f32> {
    // `across` hardly changes with height: what is drawn from it runs upright.
    let across = rel - normalize(rel) * h;
    let px = fwidth(h);
    let near = 1.0 - smoothstep(0.4, 2.0, px);
    var c = light;
    if kind < 1.5 {
        // Massive granite: broad sheets of its own shades, upright cracks, water stains. No bands.
        c *= 0.82 + 0.36 * value_noise(across * 0.028 + vec3(h * 0.004));
        // Water stains run down the face; cracks stand upright (no height in their noise).
        let stain = smoothstep(0.55, 0.8, value_noise(across * 0.11 + vec3(value_noise(rel * 0.02))));
        c = mix(c, dark, 0.55 * stain);
        let cell = floor(across * 0.13 + vec3(value_noise(rel * 0.012) * 1.5));
        let upright = value_noise(cell * 3.7 + 0.5);
        c *= mix(1.0, 0.86 + 0.28 * upright, 1.0 - smoothstep(1.0, 5.0, px));
        c *= mix(1.0, 0.86 + 0.28 * value_noise(rel * 0.33), 1.0 - smoothstep(0.6, 2.5, px));
        let crack = smoothstep(0.035, 0.0, abs(value_noise(across * 0.12) - 0.5)) + 0.6 * smoothstep(0.05, 0.0, abs(value_noise(across * 0.37 + 5.0) - 0.5)) * near;
        c *= 1.0 - 0.4 * crack * (1.0 - smoothstep(1.0, 4.0, px));
        // Sheet joints: a few level seams where slabs broke off.
        c *= 1.0 - 0.22 * smoothstep(0.78, 0.86, value_noise(vec3(h * 0.11, 2.0, 7.0))) * value_noise(across * 0.03) * near;
        c *= mix(1.0, 0.9 + 0.2 * value_noise(rel * 1.1), near);
    } else if kind < 2.5 {
        // Basalt: upright columns a few metres wide, each its own shade.
        let cell = across * 0.42;
        let column = value_noise(floor(cell) * 7.31 + 0.5);
        c = mix(dark, light, mix(0.5, column, 1.0 - smoothstep(0.8, 3.0, px)));
    } else {
        // Slate and gneiss: a tilted, folded grain.
        let z = h * 0.55 + rel.x * 0.6 + rel.z * 0.3 + value_noise(rel * 0.004) * 30.0 + value_noise(rel * 0.03) * 7.0;
        let grain = value_noise(vec3(z * 0.11, 3.7, 9.1));
        let fine = value_noise(vec3(z * 0.45, 8.2, 1.3));
        let mid = mix(dark, light, 0.6);
        c = mix(mid, mix(dark, light, smoothstep(0.3, 0.7, grain)), 0.45 * (1.0 - smoothstep(2.0, 9.0, px)));
        c = mix(c, light * 1.35, 0.3 * smoothstep(0.74, 0.82, fine) * near);
        // Broad faces of their own shade, and dark gullies running down.
        c *= 0.8 + 0.4 * value_noise(across * 0.022 + vec3(h * 0.003));
        c = mix(c, dark, 0.5 * smoothstep(0.58, 0.8, value_noise(across * 0.07 + vec3(value_noise(rel * 0.015)))));
        c *= mix(1.0, 0.86 + 0.28 * value_noise(rel * 0.5), near);
    }
    return c;
}

fn far_lookup(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    return atan(d / max(a.x, max(a.y, a.z))) * 1.2732395;
}

// Rougher than the near water (0.25): its ripples break the sun's glint into specks, and on the
// far maps' smooth water the same glint is a white patch that reads as snow.
const FAR_WATER_ROUGHNESS: f32 = 0.45;

// The far maps at direction `d`: xyz colour, and through `normal` and `wet` the rest. Water is
// drawn per pixel from the dryness (0.5 at a shore), flat.
fn far_surface(c: vec4<f32>, m: vec4<f32>, d: vec3<f32>, normal: ptr<function, vec3<f32>>, wet: ptr<function, f32>) -> vec3<f32> {
    let water = smoothstep(0.45, 0.55, 1.0 - c.a);
    // As the near view looks: the sheet (surface.w its opacity) over ground tinted deep.
    let under = mix(far.surface.rgb, far.deep.rgb, smoothstep(0.5, 0.0, c.a));
    let sea = mix(under, far.surface.rgb, far.surface.w);
    let nm = normalize(m.xyz * 2.0 - 1.0);
    let tangent = nm - d * dot(nm, d);
    let land_normal = normalize(d * max(dot(nm, d), 0.05) + tangent * far.fade.z);
    *normal = normalize(mix(land_normal, d, water));
    *wet = water;
    return mix(c.rgb * mix(1.0, m.a, far.fade.w), sea, water);
}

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

fn strata_color(k: i32) -> vec3<f32> {
    let n = max(i32(look.counts.x), 1);
    let i = ((k % n) + n) % n;
    if i == 0 { return look.strata0.rgb; }
    if i == 1 { return look.strata1.rgb; }
    if i == 2 { return look.strata2.rgb; }
    return look.strata3.rgb;
}

// The slope of the value noise at `p`: how the rock's face turns there.
fn noise_slope(p: vec3<f32>) -> vec3<f32> {
    let n = value_noise(p);
    return vec3(value_noise(p + vec3(0.35, 0.0, 0.0)), value_noise(p + vec3(0.0, 0.35, 0.0)), value_noise(p + vec3(0.0, 0.0, 0.35))) - vec3(n);
}

// Each tetrahedron interpolates four random heights linearly. The zero crossing
// cuts a straight joint through the facet, bending where it meets the next one.
fn basalt_joint(p: vec3<f32>, footprint: f32) -> vec4<f32> {
    if footprint >= 0.32 { return vec4(0.0); }
    let skew = p + vec3(dot(p, vec3(1.0 / 3.0)));
    let i = floor(skew);
    let f = fract(skew);
    // Order the axes by fractional part, resolving ties in x, y, z order.
    let xy = step(f.y, f.x);
    let xz = step(f.z, f.x);
    let yz = step(f.z, f.y);
    let rank = vec3(xy + xz, 1.0 - xy + yz, 2.0 - xz - yz);
    let first = step(vec3(1.5), rank);
    let last = 1.0 - step(vec3(0.5), rank);
    let a = hash3(i);
    let b = hash3(i + first);
    let c = hash3(i + 1.0 - last);
    let d = hash3(i + 1.0);
    let g = (b - a) * first + (c - b) * (1.0 - first - last) + (d - c) * last;
    let gradient = g + vec3((d - a) / 3.0);
    let v = a + dot(g, f) - 0.5;
    let width = 0.028 + 0.45 * footprint;
    let joint = 1.0 - smoothstep(0.0, width, abs(v));
    let lip = (0.19 + joint) * clamp(v * 2.5 / width, -1.0, 1.0);
    return vec4(gradient * lip, joint) * (1.0 - smoothstep(0.022, 0.32, footprint));
}

@fragment
fn fragment(in: VertexOutput, @if(!PREPASS_PIPELINE) @location(8) rocks: vec4<f32>,
    @if(!PREPASS_PIPELINE) @location(9) exposure: vec3<f32>, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let rel = in.world_position.xyz - look.centre.xyz;
    let r = length(rel);
    let up = rel / max(r, 1.0);
    let h = r - look.centre.w;
    let n = normalize(in.world_normal);
    let slope = degrees(acos(clamp(dot(n, up), -1.0, 1.0)));

    var ground = vec3(0.5);
    var cap_share = 0.0;
    var inland = 0.0;
@if(VERTEX_COLORS) {
    ground = in.color.rgb;
    // Below 0 the alpha marks ground under a lake or river (#72; no cap there).
    cap_share = max(in.color.a, 0.0);
    inland = clamp(-in.color.a, 0.0, 1.0);
}
@if(VERTEX_COLORS && VERTEX_TANGENTS) {
    // The biome border (#235): the vertex colour is the lower id's ground, the tangent slot the
    // higher id's and its share (0.5 on the border, interpolated across the triangle). Each pixel
    // takes one of the two, the line frayed by noise on two scales, a narrow soft edge between.
    let fray = (value_noise(rel * 0.004) - 0.5) * 0.3 + (value_noise(rel * 0.03) - 0.5) * 0.15;
    let pick = smoothstep(0.45, 0.55, in.world_tangent.w + fray);
    ground = mix(in.color.rgb, in.world_tangent.rgb, pick);
}
    var rock = ground;
    var strata_share = 0.0;
@if(VERTEX_UVS_B) {
    rock = vec3(in.uv.x, in.uv.y, in.uv_b.x);
    strata_share = in.uv_b.y;
}

    // Rock on steep faces; a little noise so the line between them is not a contour.
    let wobble = (value_noise(rel * 0.08) - 0.5) * 8.0;
    let rock_t = smoothstep(look.shape.y, look.shape.z, slope + wobble);

    // Strata: bands by height, wobbling a few metres, soft at their borders. On steep faces only,
    // and the bands wander by several of their widths over a few hundred metres: horizontal
    // bands over a whole hillside read as contour lines (playtest #236). TODO(initiator): the
    // slopes (30 to 45 degrees), the wander and the strength (0.6).
    let strata_steep = smoothstep(30.0, 45.0, slope + wobble);
    let wander = (value_noise(rel * 0.003) - 0.5) * 8.0 * look.shape.w;
    let band = (h + wander + (value_noise(rel * 0.015) - 0.5) * 2.0 * look.misc.y) / max(look.shape.w, 0.1);
    // Uneven bands: the height coordinate is stretched by noise on itself (thick and thin
    // bands), bent over a few tens of metres, and the bands fade out in patches.
    var banded = band;
    var broken = 1.0;
    if look.counts.y > 0.0 {
        let bent = band + (value_noise(rel * 0.012) - 0.5) * 2.0 * look.counts.y;
        banded = bent + (value_noise(vec3(bent * 0.47, 3.1, 7.7)) - 0.5) * 1.8 * look.counts.y;
        broken = mix(1.0, smoothstep(0.35, 0.65, value_noise(rel * 0.02 + 19.0)), look.counts.y);
    }
    let k = i32(floor(banded));
    let f = fract(banded);
    let edge = smoothstep(0.0, 0.08, f) * (1.0 - smoothstep(0.92, 1.0, f));
    // Far away a band is thinner than a pixel and the bands alias into contour rings (#236): they
    // fade to their mean colour as a pixel spans more of a band.
    let mean = (look.strata0.rgb + look.strata1.rgb + look.strata2.rgb + look.strata3.rgb) * 0.25;
    let resolved = 1.0 - smoothstep(0.25, 0.75, fwidth(band));
    let layer = mix(mean, mix(strata_color(k - 1), strata_color(k), edge), resolved);
    let rock_col = mix(rock, layer * (rock / max(max(rock.r, max(rock.g, rock.b)), 0.05) * 0.35 + 0.65), strata_share * strata_steep * broken * look.counts.z);

    var col = mix(ground, rock_col, rock_t);

    if strata_share > 1.5 {
        let steep = smoothstep(16.0, 30.0, slope + wobble);
        // Flats are not one colour: sand, pale gravel and darker stony patches.
        let patchy = value_noise(rel * 0.028) * 0.65 + value_noise(rel * 0.11 + 3.0) * 0.35;
        var flat_col = ground * mix(0.86, 1.12, smoothstep(0.25, 0.75, patchy));
        // Pebbles near the camera.
        let near = 1.0 - smoothstep(30.0, 140.0, length(in.world_position.xyz - view.world_position));
        let stone = value_noise(rel * 1.3);
        flat_col *= 1.0 + near * (0.2 * smoothstep(0.68, 0.74, stone) - 0.18 * smoothstep(0.68, 0.74, value_noise(rel * 0.9 + 11.0)) + 0.18 * (value_noise(rel * 4.0) - 0.5));
        col = mix(col, mix(flat_col, badlands_rock(rel, h, slope), steep), clamp(strata_share - 2.0, 0.0, 1.0));
        // Rough rock finer than the mesh: the normal breaks into knobs and blocks.
        let dist = length(in.world_position.xyz - view.world_position);
        let rough = steep * (noise_slope(rel * 0.11) * 0.45 * (1.0 - smoothstep(250.0, 900.0, dist)) + noise_slope(rel * 0.43) * 0.3 * (1.0 - smoothstep(60.0, 220.0, dist)));
        pbr_input.N = normalize(pbr_input.N + rough - pbr_input.N * dot(rough, pbr_input.N));
    }

    // The `regions` piece: every rock type but sediment has its own face on steep ground, by
    // the surface data's weights.
    @if(!PREPASS_PIPELINE)
    if badlands.paint[0].w > 0.0 {
        let steep = smoothstep(27.0, 40.0, slope + wobble);
        var painted = 0.0;
        for (var i = 0; i < 3; i++) {
            let w = smoothstep(0.25, 0.75, rocks[i + 1]);
            if w > 0.0 {
                col = mix(col, region_rock(rel, h, f32(i + 1), badlands.paint[i * 2].rgb, badlands.paint[i * 2 + 1].rgb), steep * w);
                painted += w;
            }
        }
        let dist = length(in.world_position.xyz - view.world_position);
        // Exposed basalt replaces the generic rock normals rather than stacking both.
        let basalt = badlands.shape.y * rocks.z * clamp(exposure.x + 0.65 * exposure.y, 0.0, 1.0)
            * smoothstep(0.0, 0.25, h - look.shape.x) * (1.0 - inland);
        if basalt < 0.999 && steep * painted > 0.0 {
            let rough = steep * min(painted, 1.0) * (1.0 - basalt) * (noise_slope(rel * 0.13) * 0.45 * (1.0 - smoothstep(250.0, 900.0, dist)) + noise_slope(rel * 0.47) * 0.3 * (1.0 - smoothstep(60.0, 220.0, dist)));
            pbr_input.N = normalize(pbr_input.N + rough - pbr_input.N * dot(rough, pbr_input.N));
        }
    }

    // Cap high up, kept off the steepest faces.
    let above_sea = h - look.shape.x;
    // The snow line wanders by about its fade width over a few hundred metres, so it is no contour (#236).
    let cap_wander = (value_noise(rel * 0.004) - 0.5) * 2.0 * look.misc.x;
    let cap_t = smoothstep(look.cap.w, look.cap.w + look.misc.x, above_sea + wobble + cap_wander) * cap_share * (1.0 - look.counts.w * rock_t);
    col = mix(col, look.cap.rgb, cap_t);

    // Grain near the camera: two scales of solid noise, faded out with distance.
    let dist = length(in.world_position.xyz - view.world_position);
    let fade = 1.0 - smoothstep(look.misc.w * 0.4, look.misc.w, dist);
    let grain = value_noise(rel * 0.5) * 0.6 + value_noise(rel * 0.11) * 0.4;
    // A broad patchiness at any distance (20 m), so flats are not one colour.
    let blotch = value_noise(rel * 0.045) - 0.5;
    col = col * (1.0 + (grain - 0.5) * look.misc.z * fade + blotch * look.misc.z * 0.6);

    // Under water the ground turns into the deep colour with depth (shallow lighter, seen
    // through the surface); a wet, lighter band along the shore. Not under a lake or river
    // above the sea: the vertex colour carries its tint.
    let depth = -above_sea;
    col = mix(col, look.water.rgb, smoothstep(0.0, max(look.water.w, 0.1), depth) * (1.0 - inland));
    let shore_t = 1.0 - smoothstep(0.0, max(look.shore.w, 0.01), abs(above_sea - look.shore.w * 0.5));
    col = mix(col, look.shore.rgb, shore_t * 0.6 * (1.0 - inland));

    @if(!PREPASS_PIPELINE)
    if badlands.shape.y > 0.5 {
        // Planet space keeps the joints fixed across chunk boundaries and origin shifts.
        // Take derivatives before the varying cover branch, including at grazing angles.
        let px = max(length(dpdx(rel)), length(dpdy(rel)));
        let cover = clamp(exposure.x + 0.65 * exposure.y, 0.0, 1.0);
        let exposed = smoothstep(0.0, 0.25, above_sea) * (1.0 - inland);
        let share = rocks.z * cover * (1.0 - cap_t) * exposed * (1.0 - smoothstep(1200.0, 2300.0, dist));
        if share > 0.001 {
            // Compress the radial component to stretch the major breaks upwards.
            // Offset the smaller joints with the existing coarse mineral field.
            let column = rel - up * (0.74 * h);
            let blocks = basalt_joint(column * 0.137, px * 0.137);
            let plates = basalt_joint(column * 0.52 + vec3(2.1, -3.4, 0.7) * blotch, px * 0.52);
            let chips = basalt_joint(rel * 2.8 + 9.3, px * 2.8);
            let seams = blocks * (0.42 + 0.34 * grain) + plates * (0.65 - 0.52 * grain);
            let vertical = seams.xyz - up * (0.74 * dot(seams.xyz, up));
            let fracture = vec4(vertical, seams.w) + chips * 0.27;
            let base = pbr_input.N;
            let tilt = fracture.xyz - base * dot(base, fracture.xyz);
            pbr_input.N = normalize(base - tilt * share);

            let wetness = exposure.z;
            let mineral = smoothstep(-0.28, 0.28, blotch);
            let stone = mix(badlands.paint[3].rgb, badlands.paint[2].rgb, 0.15 + 0.85 * mineral);
            let tint = mix(vec3(0.42, 0.57, 0.78), vec3(0.75, 0.87, 1.03), mineral);
            let joint = min(fracture.w, 1.0);
            let albedo = mix(stone, col, 0.12) * tint * (1.0 - 0.48 * joint) * (1.0 - 0.35 * wetness);
            col = mix(col, albedo, share);
            let roughness = mix(0.90 - 0.14 * mineral, 0.51, wetness) + 0.09 * joint;
            pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, roughness, share);
        }
    }

    // Where the mesh is coarser than the far maps, they take over colour, normal and water edge,
    // by the pixel's distance, so there is no step between chunks.
    // The warped lookup moves 4/pi as fast as the direction at a face's centre (mip choice).
    let ddx = dpdx(up) * 1.2732395;
    let ddy = dpdy(up) * 1.2732395;
    var far_t = 0.0;
    if far.fade.y > 0.0 {
        far_t = smoothstep(far.fade.x, far.fade.y, dist);
    }
    if far_t > 0.0 {
        var far_n = up;
        var wet = 0.0;
        // Metal gets a 2D gradient for cube samples. Use the continuous direction footprint
        // across face edges instead. Each face spans two units from -1 to +1.
        let half_face = 0.5 * f32(textureDimensions(far_color, 0).x);
        let footprint_sq = max(dot(ddx, ddx), dot(ddy, ddy)) * half_face * half_face;
        let mip = 0.5 * log2(max(1.0, footprint_sq));
        let lookup = far_lookup(up);
        let far_col = far_surface(textureSampleLevel(far_color, far_sampler, lookup, mip), textureSampleLevel(far_normal, far_sampler, lookup, mip), up, &far_n, &wet);
        // Water, by the mesh or by the map, changes over in a narrow ring (as the water sheet
        // fades): the two edges differ, and blending them over the whole fade showed both.
        let mesh_wet = select(0.0, 1.0, inland > 0.0 || above_sea < 0.0);
        let t = mix(far_t, smoothstep(0.45, 0.55, far_t), max(wet, mesh_wet));
        col = mix(col, far_col, t);
        pbr_input.N = normalize(mix(pbr_input.N, far_n, t));
        pbr_input.world_normal = normalize(mix(pbr_input.world_normal, far_n, t));
        pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, mix(0.95, FAR_WATER_ROUGHNESS, wet), t);
    }

    if sky.w > 0.0 {
        // Fill light: cool from the sky, weak and warm off the ground, a little more from the
        // sun's side of the sky so two faces in shade still differ.
        let facing = clamp(dot(pbr_input.N, up) * 0.5 + 0.5, 0.0, 1.0);
        var tone = mix(vec3(0.58, 0.48, 0.44), vec3(0.98, 1.0, 1.18), facing * facing * (3.0 - 2.0 * facing));
        let towards = normalize(sky.xyz - up * dot(sky.xyz, up));
        let flank = pbr_input.N - up * dot(pbr_input.N, up);
        tone *= max(1.0 + 0.6 * dot(flank, towards) + 0.45 * dot(flank, cross(up, towards)), 0.3);
        // Deep between the badlands' walls less of the sky is to be seen.
        if strata_share > 1.5 {
            let rim = badlands.layers[max(i32(badlands.talus.w) - 2, 0)].w - 6.0;
            tone *= 1.0 - 0.22 * smoothstep(15.0, 550.0, rim - h) * clamp(strata_share - 2.0, 0.0, 1.0);
        }
        pbr_input.diffuse_occlusion *= mix(vec3(1.0), tone, sky.w);
    }
    pbr_input.material.base_color = vec4(col, 1.0);
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);

    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
}
    return out;
}
