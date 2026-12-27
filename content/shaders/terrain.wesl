import package::shaders::relief::cliff_surface;
import package::shaders::relief::cliff_layer;
import package::shaders::landscape::{sky_fill, low_air};
// Terrain material (#66): StandardMaterial lighting with our own base colour.
// Ground on flats, rock on steep faces (radial up per fragment), strata bands on rock keyed by
// height above the base radius, a cap high up, a grain near the camera. Patterns are solid 3D
// noise in planet space: no projection, so no seams at chunk or cube-face edges and no
// stretching on cliffs. The optional basalt tile is projected in the same space.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    mesh_view_bindings::{globals, lights, view},
};
// (The floating islands change to their far meshes; chunks have no such range.)
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;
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
    // x badlands radius or Cinder datum (m), y enables surface relief, z the astra look, w atmosphere height (m)
    shape: vec4<f32>,
    // per painted rock (granite, basalt, slate): rgb light, w 1 to paint; rgb dark
    paint: array<vec4<f32>, 6>,
    clouds: vec4<f32>,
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
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var basalt_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(109) var basalt_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(110) var earth_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(111) var sand_map: texture_2d<f32>;

// The badlands' rock at height `h`: its layer, thin darker seams, dark varnish streaked down the
// cliffs and lighter scree on the slopes under them. Far away the layers fade to their mean.
fn badlands_rock(rel: vec3<f32>, h: f32, slope: f32, px: f32) -> vec3<f32> {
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
    if px < 3.0 {
        let seam = value_noise(vec3(floor(z / 2.6) * 0.7 + 0.5, 5.3, 1.7));
        c *= mix(1.0, 0.82 + 0.36 * seam, 1.0 - smoothstep(0.8, 3.0, px));
    }
    // A border a pixel wide to the layer below.
    if k > 0 {
        c = mix(badlands.layers[k - 1].rgb, c, smoothstep(0.0, max(px, 0.15), z - below));
    }
    var mean = vec3(0.0);
    for (var i = 0; i < n; i++) {
        mean += badlands.layers[i].rgb;
    }
    c = mix(c, mean / f32(max(n, 1)), smoothstep(8.0, 30.0, px));
    // Joints: the face breaks into blocks some metres across, and into grain.
    if px < 4.0 {
        let block = value_noise(vec3(rel.x * 0.16, rel.y * 0.16, rel.z * 0.16) + vec3(floor(z / 5.5) * 7.3));
        c *= mix(1.0, 0.84 + 0.32 * block, 1.0 - smoothstep(1.0, 4.0, px));
    }
    if px < 1.2 {
        c *= mix(1.0, 0.9 + 0.2 * value_noise(rel * 0.55), 1.0 - smoothstep(0.3, 1.2, px));
    }
    let cliff = smoothstep(48.0, 66.0, slope);
    // Streaks run down: the noise hardly changes with height.
    let across = rel - normalize(rel) * h;
    if cliff > 0.0 {
        let streak = smoothstep(0.45, 0.75, value_noise(across * 0.11 + vec3(h * 0.004)) * 0.6 + value_noise(across * 0.031 + 7.0 + vec3(h * 0.006)) * 0.4);
        c *= 1.0 - 0.42 * cliff * streak;
    }
    let scree = smoothstep(20.0, 30.0, slope) * (1.0 - cliff);
    // Close by, upright cracks in the rock faces.
    if cliff > 0.0 && px < 0.6 {
        let crack = smoothstep(0.03, 0.0, abs(value_noise(across * 0.3 + vec3(h * 0.012)) - 0.5));
        c *= 1.0 - 0.25 * crack * cliff * (1.0 - smoothstep(0.1, 0.6, px));
    }
    return mix(c, badlands.talus.rgb, scree * 0.6);
}

// Cinder's wall: dark rock, nearly uniform, a few beds of unequal thickness where they show
// (`badlands.layers`, two entries a bed: colour, bottom then top; `talus.w` of them).
fn cinder_rock(rel: vec3<f32>, above: f32, offset: f32, show: f32, rock: vec3<f32>) -> vec3<f32> {
    let px = fwidth(above);
    let across = rel - normalize(rel) * above;
    let z = above + offset + (value_noise(rel * 0.008) - 0.5) * 22.0;
    var c = rock;
    for (var i = 0; i < i32(badlands.talus.w); i++) {
        let lo = badlands.layers[i * 2];
        let hi = badlands.layers[i * 2 + 1];
        let soft = max(px, 1.5);
        let inside = smoothstep(lo.w - soft, lo.w + soft, z) * (1.0 - smoothstep(hi.w - soft, hi.w + soft, z));
        c = mix(c, lo.rgb, inside * show);
    }
    // Broad faces of their own shade, dark streaks running down, and grain close by.
    c *= 0.88 + 0.24 * value_noise(across * 0.012 + vec3(above * 0.002));
    c *= 1.0 - 0.25 * smoothstep(0.55, 0.8, value_noise(across * 0.06)) * (1.0 - smoothstep(3.0, 14.0, px));
    c *= mix(1.0, 0.86 + 0.28 * value_noise(rel * 0.21), 1.0 - smoothstep(0.8, 3.5, px));
    return c;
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
// A rock face at `rel` (height `h`): 1 granite, 2 basalt, 3 slate, 4 slate cut by gullies.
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
    } else if kind > 3.5 {
        // Gullies run down, wide ones far apart and narrow ones between, none of one width.
        c = mix(dark, light, 0.6) * (0.8 + 0.4 * value_noise(across * 0.022 + vec3(h * 0.003)));
        let bend = vec3(value_noise(rel * 0.012), value_noise(rel * 0.012 + 3.0), value_noise(rel * 0.012 + 7.0)) * 2.2;
        let wide = value_noise(across * 0.028 + bend + vec3(h * 0.002));
        let narrow = value_noise(across * 0.09 + bend * 1.7 + vec3(h * 0.004));
        c = mix(c, dark, 0.6 * smoothstep(0.56, 0.76, wide));
        c = mix(c, dark, 0.45 * smoothstep(0.62, 0.78, narrow) * (1.0 - smoothstep(1.5, 6.0, px)));
        // Ledges: few broad shelves at uneven heights, lit on top and shaded under, each broken
        // off, so that no line runs over the face, and gone with distance before they read as
        // wrinkles.
        let lift = h + 30.0 * value_noise(across * 0.008) + 3.0 * value_noise(rel * 0.05);
        for (var j = 0; j < 2; j++) {
            let size = select(24.0, 55.0, j == 1);
            let z = lift / size + f32(j) * 0.37;
            let cell = floor(z);
            let here = smoothstep(0.66, 0.78, value_noise(across * (1.2 / size) + vec3(cell * 7.7)));
            let at = fract(z);
            let top = smoothstep(0.70, 0.78, at) * (1.0 - smoothstep(0.86, 0.9, at));
            let shade = smoothstep(0.52, 0.66, at) * (1.0 - smoothstep(0.68, 0.72, at));
            let seen = here * (1.0 - smoothstep(0.012 * size, 0.05 * size, px));
            c = mix(c, light * 1.25, 0.35 * top * seen);
            c = mix(c, dark * 0.7, 0.45 * shade * seen);
        }
        c *= mix(1.0, 0.86 + 0.28 * value_noise(rel * 0.5), near);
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

// The eight corners' hashes at once: `hash3` of a corner depends on the fractions per axis, which
// neighbours share. Same values as calling it eight times, at about a third of the work.
fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = fract(i * 0.1031);
    let b = fract((i + 1.0) * 0.1031);
    let x = vec4(a.x, b.x, a.x, b.x);
    let y = vec4(a.yy, b.yy);
    let sum = x + y;
    let base = x * y + sum * 33.33;
    let d0 = base + (sum + 33.33) * a.z;
    let d1 = base + (sum + 33.33) * b.z;
    let h = mix(fract((sum + 2.0 * d0) * (a.z + d0)), fract((sum + 2.0 * d1) * (b.z + d1)), u.z);
    let row = mix(h.xy, h.zw, u.y);
    return mix(row.x, row.y, u.x);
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

fn rock_slope(rel: vec3<f32>, dist: f32, coarse: f32, fine: f32) -> vec3<f32> {
    var slope = noise_slope(rel * coarse) * 0.45 * (1.0 - smoothstep(250.0, 900.0, dist));
    if dist < 220.0 {
        slope += noise_slope(rel * fine) * 0.3 * (1.0 - smoothstep(60.0, 220.0, dist));
    }
    return slope;
}

// Lava in cracks of the ash plains (the astra look): x how much of it is molten, y its heat,
// z the scorched rim. The crack is a contour of bent noise; a dark crust drifts on top.
fn lava(rel: vec3<f32>, px: f32) -> vec3<f32> {
    let field = smoothstep(0.50, 0.66, value_noise(rel / 2100.0 + 41.0));
    if field <= 0.0 {
        return vec3(0.0);
    }
    let q = rel + 90.0 * vec3(value_noise(rel / 130.0), value_noise(rel / 130.0 + 9.0), value_noise(rel / 130.0 + 23.0))
        + 14.0 * vec3(value_noise(rel / 21.0 + 3.0), value_noise(rel / 21.0 + 13.0), value_noise(rel / 21.0 + 29.0));
    let river = abs(value_noise(q / 520.0 + 7.0) - 0.5);
    let crack = abs(value_noise(q / 150.0 + 31.0) - 0.5);
    // Half widths in noise units, never thinner than the pixel.
    let wide = 0.030 * field;
    let thin = 0.022 * field * field;
    let body = max(1.0 - smoothstep(wide * 0.6, wide + px / 700.0, river), 0.8 * (1.0 - smoothstep(thin * 0.4, thin + px / 220.0, crack)));
    let rim = max(1.0 - smoothstep(wide, wide * 3.5 + 0.01, river), 1.0 - smoothstep(thin, thin * 4.0 + 0.01, crack));
    let drift = globals.time * 0.05;
    let crust = value_noise(q / 5.0 + drift) * 0.6 + value_noise(q / 1.7 - drift) * 0.4;
    let open = mix(smoothstep(0.62, 0.36, crust), 0.45, smoothstep(0.8, 4.0, px));
    return vec3(body, body * (0.10 + 0.90 * open), rim * field);
}

@fragment
fn fragment(in: VertexOutput, @if(!PREPASS_PIPELINE) @location(8) rocks: vec4<f32>,
    @if(!PREPASS_PIPELINE) @location(9) exposure: vec4<f32>,
    @if(!PREPASS_PIPELINE) @location(10) sunlit: vec3<f32>,
    @if(!PREPASS_PIPELINE) @location(11) bed: f32, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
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
    // The noise moves the line by 0.225 at most: further off the choice is made.
    var fray = 0.0;
    if abs(in.world_tangent.w - 0.5) < 0.28 {
        fray = (value_noise(rel * 0.004) - 0.5) * 0.3 + (value_noise(rel * 0.03) - 0.5) * 0.15;
    }
    let pick = smoothstep(0.45, 0.55, in.world_tangent.w + fray);
    ground = mix(in.color.rgb, in.world_tangent.rgb, pick);
}
    var rock = ground;
    var strata_share = 0.0;
@if(VERTEX_UVS_B) {
    rock = vec3(in.uv.x, in.uv.y, in.uv_b.x);
    strata_share = in.uv_b.y;
}

    // Cinder marks its ground with 4 + how much the beds show: its own rock, no strata bands
    // and no water.
    let cinder = strata_share > 3.5;
    var bed_show = 0.0;
    if cinder {
        bed_show = clamp(strata_share - 4.0, 0.0, 1.0);
        strata_share = 0.0;
        inland = 1.0;
    }

    // Rock on steep faces; a little noise so the line between them is not a contour.
    let wobble = (value_noise(rel * 0.08) - 0.5) * 8.0;
    let rock_t = smoothstep(look.shape.y, look.shape.z, slope + wobble);

    // Strata: bands by height, wobbling a few metres, soft at their borders. On steep faces only,
    // and the bands wander by several of their widths over a few hundred metres: horizontal
    // bands over a whole hillside read as contour lines (playtest #236). TODO(initiator): the
    // slopes (30 to 45 degrees), the wander and the strength (0.6).
    let strata_steep = smoothstep(30.0, 45.0, slope + wobble);
    var bedded = 1.0;
    @if(!PREPASS_PIPELINE)
    if badlands.paint[1].w > 0.5 && strata_share <= 1.5 {
        bedded = smoothstep(0.25, 0.75, rocks.x);
    }
    var rock_col = rock;
    if strata_share * strata_steep * rock_t * look.counts.z > 0.0 {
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
        let resolved = 1.0 - smoothstep(0.25, 0.75, fwidth(h) / max(look.shape.w, 0.1));
        let layer = mix(mean, mix(strata_color(k - 1), strata_color(k), edge), resolved);
        rock_col = mix(rock, layer * (rock / max(max(rock.r, max(rock.g, rock.b)), 0.05) * 0.35 + 0.65), strata_share * strata_steep * broken * bedded * look.counts.z);
    }

    var col = mix(ground, rock_col, rock_t);
    @if(!PREPASS_PIPELINE)
    if cinder {
        col = mix(ground, cinder_rock(rel, h - badlands.shape.x, bed, bed_show, rock), rock_t);
    }
    let above_sea = h - look.shape.x;
    var basalt = 0.0;
    @if(!PREPASS_PIPELINE)
    if badlands.shape.y > 0.5 && badlands.paint[2].w > 0.0 {
        let cover = clamp(exposure.x + 0.84 * exposure.y, 0.0, 1.0);
        basalt = rocks.z * cover * smoothstep(0.0, 0.18, above_sea) * (1.0 - inland);
        // A volcanic world: ash over all of it, the biome only a hint in the colour.
        let ash = dot(col, vec3(0.30, 0.50, 0.20));
        col = mix(col, mix(vec3(ash), col, 0.25) * vec3(0.42, 0.40, 0.39), badlands.shape.z);
        basalt = max(basalt, 0.88 * badlands.shape.z * smoothstep(0.0, 0.18, above_sea) * (1.0 - inland));
    }

    let height_px = fwidth(h);
    if strata_share > 1.5 {
        let steep = smoothstep(16.0, 30.0, slope + wobble);
        let dist = length(in.world_position.xyz - view.world_position);
        if strata_share > 2.0 {
            var layer = ground;
            if steep < 1.0 {
                let patchy = value_noise(rel * 0.028) * 0.65 + value_noise(rel * 0.11 + 3.0) * 0.35;
                layer *= mix(0.86, 1.12, smoothstep(0.25, 0.75, patchy));
                if dist < 140.0 {
                    let near = 1.0 - smoothstep(30.0, 140.0, dist);
                    let stone = value_noise(rel * 1.3);
                    layer *= 1.0 + near * (0.2 * smoothstep(0.68, 0.74, stone) - 0.18 * smoothstep(0.68, 0.74, value_noise(rel * 0.9 + 11.0)) + 0.18 * (value_noise(rel * 4.0) - 0.5));
                }
            }
            if steep > 0.0 {
                layer = mix(layer, badlands_rock(rel, h, slope, height_px), steep);
            }
            col = mix(col, layer, min(strata_share - 2.0, 1.0));
        }
        if steep > 0.0 && dist < 900.0 {
            let rough = steep * rock_slope(rel, dist, 0.11, 0.43);
            pbr_input.N = normalize(pbr_input.N + rough - pbr_input.N * dot(rough, pbr_input.N));
        }
    }

    // The `regions` piece: every rock type but sediment has its own face on steep ground, by
    // the surface data's weights.
    @if(!PREPASS_PIPELINE)
    if badlands.paint[0].w > 0.0 {
        let steep = smoothstep(27.0, 40.0, slope + wobble);
        var painted = 0.0;
        for (var i = 0; i < 3; i++) {
            let w = smoothstep(0.25, 0.75, rocks[i + 1]);
            if steep * w > 0.0 && !(i == 1 && basalt > 0.999) {
                // (4: slate with `borders`.)
                let face = f32(i + 1) + select(0.0, 1.0, i == 2 && badlands.paint[1].w > 0.5);
                col = mix(col, region_rock(rel, h, face, badlands.paint[i * 2].rgb, badlands.paint[i * 2 + 1].rgb), steep * w);
                painted += w;
            }
        }
        let dist = length(in.world_position.xyz - view.world_position);
        // Baked relief replaces the generic rock normals rather than stacking both.
        if badlands.shape.y < 0.5 && steep * painted > 0.0 && basalt < 1.0 && dist < 900.0 {
            let rough = steep * min(painted, 1.0) * (1.0 - basalt) * rock_slope(rel, dist, 0.13, 0.47);
            pbr_input.N = normalize(pbr_input.N + rough - pbr_input.N * dot(rough, pbr_input.N));
        }
    }

    // Cap high up, kept off the steepest faces.
    // The snow line wanders by about its fade width over a few hundred metres, so it is no contour (#236).
    var cap_wander = 0.0;
    if cap_share > 0.0 && above_sea + wobble > look.cap.w - look.misc.x {
        cap_wander = (value_noise(rel * 0.004) - 0.5) * 2.0 * look.misc.x;
    }
    let cap_t = smoothstep(look.cap.w, look.cap.w + look.misc.x, above_sea + wobble + cap_wander) * cap_share * (1.0 - look.counts.w * rock_t);
    col = mix(col, look.cap.rgb, cap_t);

    // Grain near the camera: two scales of solid noise, faded out with distance.
    let dist = length(in.world_position.xyz - view.world_position);
    let fade = 1.0 - smoothstep(look.misc.w * 0.4, look.misc.w, dist);
    let grain = value_noise(rel * 0.5) * 0.6 + value_noise(rel * 0.11) * 0.4;
    // A broad patchiness at any distance (20 m), so flats are not one colour.
    let blotch = value_noise(rel * 0.045) - 0.5;
    col = col * (1.0 + (grain - 0.5) * look.misc.z * fade + blotch * look.misc.z * 0.6);

    // Follow green ground cover across biome blends. Dry flats, bare rock,
    // snow and submerged soil keep their own palette.
    let green = (ground.g - max(ground.r, ground.b)) / max(ground.g, 0.001);
    let turf = smoothstep(0.06, 0.32, green) * (1.0 - rock_t) * (1.0 - cap_t)
        * (1.0 - inland) * smoothstep(0.0, 0.8, above_sea) * (1.0 - badlands.shape.z);
    if turf > 0.001 {
        let field = value_noise(rel * 0.012) - 0.5;
        var clump = 0.0;
        if dist < 240.0 {
            clump = value_noise(rel * 0.83) - 0.5;
        }
        let close = 1.0 - smoothstep(14.0, 65.0, dist);
        var detail = 0.0;
        if close > 0.0 {
            detail = (value_noise(rel * 8.0) - 0.5) * close;
        }
        let cover = field * 0.60 + blotch * 0.55 + (grain - 0.5) * 0.36
            + clump * 0.32 * (1.0 - smoothstep(90.0, 240.0, dist)) + detail * 0.22;
        // Break the edge of the turf into soil pockets and exposed ribs.
        let edge = cover + slope * 0.006 + close * (clump * 0.19 + detail * 0.31);
        let open = smoothstep(0.02 + close * 0.05, 0.26 - close * 0.05, edge);
        let ribs = smoothstep(0.18, 0.38, edge + detail * 0.26) * smoothstep(3.0, 19.0, slope);
        let moss = col * mix(vec3(0.52, 0.70, 0.65), vec3(1.64, 1.29, 0.81), smoothstep(-0.30, 0.12, cover));
        let soil = mix(ground * vec3(1.13, 0.52, 0.61), rock * vec3(0.80, 0.66, 0.50), 0.44);
        col = mix(col, mix(moss, mix(soil, rock, ribs), open) * (1.0 + detail * 0.74), turf);
        if close > 0.0 && badlands.shape.y < 0.5 {
            let grit = noise_slope(rel * 6.5) * (0.68 * close * turf);
            pbr_input.N = normalize(pbr_input.N + grit - pbr_input.N * dot(grit, pbr_input.N));
        }
    }

    let depth = -above_sea;
    col = mix(col, look.water.rgb, smoothstep(0.0, max(look.water.w, 0.1), depth) * (1.0 - inland));
    if badlands.shape.y < 0.5 || badlands.paint[2].w <= 0.0 {
        let shore_t = 1.0 - smoothstep(0.0, max(look.shore.w, 0.01), abs(above_sea - look.shore.w * 0.5));
        col = mix(col, look.shore.rgb, shore_t * 0.6 * (1.0 - inland));
    } else if abs(above_sea) < 6.0 && inland == 0.0 {
        // The water plane is fixed. Only the splash and mineral deposits above
        // it vary, with no bright continuous stripe on a vertical wall.
        let splash = max(look.shore.w, 0.25) * (0.45 + grain * 2.2);
        let damp = 1.0 - smoothstep(0.0, splash + 0.5, abs(above_sea));
        let wash = smoothstep(0.53, 0.76, grain + 0.32 * blotch) * (1.0 - rock_t);
        col *= mix(vec3(1.0), vec3(0.42, 0.57, 0.65), damp);
        col = mix(col, look.shore.rgb, 0.085 * wash * damp);
    }

    var molten = vec3(0.0);
    @if(!PREPASS_PIPELINE)
    if badlands.shape.z > 0.5 {
        let px = max(length(dpdx(rel)), length(dpdy(rel)));
        molten = lava(rel, px) * smoothstep(1.0, 6.0, above_sea) * (1.0 - smoothstep(16.0, 30.0, slope)) * (1.0 - inland);
    }
    @if(!PREPASS_PIPELINE)
    if badlands.shape.y > 0.5 {
        let dx = dpdx(rel);
        let dy = dpdy(rel);
        let dry = smoothstep(0.0, 0.8, above_sea) * (1.0 - inland);
        let fade_out = 1.0 - smoothstep(1700.0, 3300.0, dist);
        let share = basalt * (1.0 - cap_t) * mix(fade_out, 1.0, badlands.shape.z);
        // Exposed stone holds relief at flight altitude. Soil fills the
        // hollows and grass softens the smaller ridges.
        let exposure_mix = max(rock_t, smoothstep(0.04, 0.34, blotch + (grain - 0.5) * fade * 0.4) * 0.6);
        // Fine sediment buries the ridges on warm, level ground.
        let sand = smoothstep(0.02, 0.28, (ground.r - ground.b) / max(ground.r, 0.001))
            * (1.0 - smoothstep(4.0, 18.0, slope)) * (1.0 - turf) * (1.0 - badlands.shape.z);
        let soil = dry * (1.0 - cap_t) * fade_out * (1.0 - share)
            * mix(0.46, 0.95, exposure_mix) * (1.0 - 0.48 * turf);
        if share + soil > 0.001 {
            let slab = cliff_surface(basalt_map, basalt_sampler, badlands.shape.z, rel, n, dx, dy, dist);
            let base = pbr_input.N;
            let gradient = slab.gradient - base * dot(base, slab.gradient);
            pbr_input.N = normalize(base - 1.55 * gradient * (share + soil * (1.0 - 0.72 * sand)));
            // Ground cover survives in sheltered cracks between bare ridges.
            let crest = smoothstep(0.54, 0.86, slab.cavity + (grain - 0.5) * 0.42);
            let exposed = turf * exposure_mix * crest * (1.0 - smoothstep(24.0, 105.0, dist));
            col = mix(col, rock * (0.66 + slab.tone), exposed * 0.72);
            let weather = clamp((slab.tone - 0.34) * 1.1 + (slab.cavity - 0.53) * 0.68, -0.62, 0.75);
            let sediment = (grain - 0.5) * 0.42 + blotch * 0.35;
            col *= 1.0 + soil * mix(weather, sediment, 0.78 * sand);
            pbr_input.diffuse_occlusion *= 1.0 - soil * 0.38 * (1.0 - smoothstep(0.04, 0.58, slab.cavity));
            let wet = exposure.z;
            let tone = clamp(0.06 + 0.94 * slab.tone + 0.41 * blotch, 0.0, 1.0);
            let cavity = clamp(slab.cavity, 0.0, 1.0);
            let coal = badlands.paint[3].rgb * vec3(0.53, 0.69, 0.82);
            let crystal = badlands.paint[2].rgb * vec3(1.30, 1.36, 1.39);
            let pigment = mix(coal, crystal, tone) * (0.56 + 0.64 * cavity) * (1.0 - wet * 0.38);
            // Ash lies on the flats, bare rock shows where it is steep.
            let warm = mix(vec3(1.0), vec3(1.02, 0.96, 0.90) * mix(1.35, 0.85, smoothstep(12.0, 38.0, slope)), badlands.shape.z);
            col = mix(col, pigment * warm, share);
            let roughness = mix(0.95 - 0.25 * tone, 0.44, wet) + 0.04 * (1.0 - cavity);
            pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, roughness, share);
            // Restrict cavity occlusion to indirect light, retaining the sun's actual shadows.
            let shelter = smoothstep(0.16, 0.65, exposure.w);
            let sky_view = 0.50 + 0.25 * shelter + 0.25 * max(0.0, dot(pbr_input.N, up));
            pbr_input.diffuse_occlusion *= mix(1.0, sky_view * (0.32 + 0.68 * cavity), share);
        }
        // Keep grains larger than a pixel at grazing angles. Sample in planet space
        // so the texture stays fixed when the floating origin moves.
        let footprint = max(length(dx), length(dy));
        let near_detail = (1.0 - smoothstep(0.025, 0.16, footprint)) * dry;
        if near_detail > 0.001 && badlands.shape.z < 0.5 {
            let ice = cap_t * smoothstep(0.48, 0.78, min(look.cap.r, look.cap.b));
            let loose = (1.0 - share) * (1.0 - cap_t);
            // Project both tiles in metres. Sediment packs roughness in the
            // channel occupied by cavity in the basalt tile.
            let square = n * n;
            let weights = square * square / dot(square, square);
            var bump = vec3(0.0);
            if loose > 0.001 {
                let sandy = smoothstep(0.34, 0.88, sand * (0.92 + 0.35 * blotch));
                var tone = 0.0;
                var rough = 0.0;
                if near_detail * loose * (1.0 - sandy) > 0.001 {
                    let soil_patch = cliff_layer(earth_map, basalt_sampler, rel / 2.37, dx / 2.37, dy / 2.37, weights);
                    tone += (1.0 - sandy) * (soil_patch.tone - 0.47);
                    rough += (1.0 - sandy) * soil_patch.cavity;
                    bump -= (1.0 - sandy) * soil_patch.gradient * 1.85;
                }
                if near_detail * loose * sandy > 0.001 {
                    let dune = cliff_layer(sand_map, basalt_sampler, rel / 3.71, dx / 3.71, dy / 3.71, weights);
                    tone += sandy * (dune.tone - 0.49);
                    rough += sandy * dune.cavity;
                    bump -= sandy * dune.gradient * 2.1;
                }
                col *= 1.0 + near_detail * loose * tone * 1.42;
                pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, rough, near_detail * loose);
                bump *= loose;
            }
            if ice + share > 0.001 {
                let fine = value_noise(rel * 9.0) - 0.5;
                let crust = smoothstep(0.38, 0.74, grain + fine * 0.3);
                col *= (1.0 + near_detail * share * fine * 0.32) * mix(vec3(1.0), vec3(0.61, 0.79, 0.93), ice * crust * near_detail);
                pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.32, ice * crust * near_detail);
                bump += noise_slope(rel * 5.7) * (0.28 * share + 0.19 * ice);
            }
            let surface = pbr_input.N;
            pbr_input.N = normalize(surface + near_detail * (bump - surface * dot(surface, bump)));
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
        var tone = sky_fill(pbr_input.N, up, sky.xyz);
        // Deep between the badlands' walls less of the sky is to be seen.
        if strata_share > 1.5 {
            let rim = badlands.layers[max(i32(badlands.talus.w) - 2, 0)].w - 6.0;
            tone *= 1.0 - 0.22 * smoothstep(15.0, 550.0, rim - h) * clamp(strata_share - 2.0, 0.0, 1.0);
        }
        pbr_input.diffuse_occlusion *= mix(vec3(1.0), tone, sky.w);
    }
    col *= 1.0 - 0.75 * molten.z;
    pbr_input.material.base_color = vec4(col, 1.0);
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);

    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    out.color = apply_pbr_lighting(pbr_input);
    if lights.n_directional_lights > 0u {
        out.color = vec4(out.color.rgb * sunlit, out.color.a);
    }
    // Already exposed, as the disc is: red crust, yellow where it lies open. The rim takes its glow.
    out.color = vec4(out.color.rgb + mix(vec3(0.55, 0.035, 0.003), vec3(5.5, 1.35, 0.14), molten.y * molten.y) * molten.x
        + vec3(0.10, 0.014, 0.002) * molten.z, out.color.a);
    let eye = view.world_position - look.centre.xyz;
    let sea = look.centre.w + look.shape.x;
    out.color = vec4(low_air(out.color.rgb, eye, rel, sea, badlands.shape.w, sky, badlands.clouds.x), out.color.a);
    if badlands.shape.z > 0.5 && badlands.shape.w > 0.0 && lights.n_directional_lights > 0u {
        let eye_height = length(eye) - sea;
        let forward = saturate(dot(-pbr_input.V, sky.xyz));
        // Dust in the valleys: dark away from the light, glowing gold towards it.
        let low = 1.0 - smoothstep(40.0, 1500.0, above_sea);
        let thick = (1.0 - exp(-dist / mix(8000.0, 1700.0, low))) * (1.0 - smoothstep(400.0, 4000.0, eye_height));
        let lit = 0.05 + 0.80 * pow(forward, 6.0) + 0.14 * forward * forward;
        let gold = lights.directional_lights[0].color.rgb * view.exposure * 0.16 * lit + lights.ambient_color.rgb * vec3(1.35, 0.92, 0.62) * view.exposure * 0.20;
        out.color = vec4(mix(out.color.rgb, gold, thick * 0.64), out.color.a);
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
}
    return out;
}
