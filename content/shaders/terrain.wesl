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

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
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
        let far_col = far_surface(textureSampleGrad(far_color, far_sampler, far_lookup(up), ddx, ddy), textureSampleGrad(far_normal, far_sampler, far_lookup(up), ddx, ddy), up, &far_n, &wet);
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
        let facing = dot(pbr_input.N, up) * 0.5 + 0.5;
        let tone = mix(vec3(1.0, 0.68, 0.5), vec3(0.85, 1.05, 1.35), facing);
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
