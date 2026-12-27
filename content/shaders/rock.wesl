import package::shaders::weather::cloud_light;
import package::shaders::relief::cliff_surface;
import package::shaders::landscape::{sky_fill, low_air};
// Loose rocks and formations beside the terrain (#404): the same baked relief as the cliffs
// (terrain.wesl), projected in planet space so a block continues the wall it leans on, and the
// same low air. Leaves are lit as a crown: dark inside, with the low sun shining through.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    mesh_view_bindings::{lights, view},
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
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct RockLook {
    // xyz planet centre in render space, w base radius
    centre: vec4<f32>,
    // xyz towards the sun
    sky: vec4<f32>,
    // x switch, y 1 = the whole mesh is rock (else vertex alpha tells: 0 rock, 0.3 to 0.8 leaf
    // by how far out in the crown, 1 wood and the rest), z sea height (m), w atmosphere height (m)
    params: vec4<f32>,
    clouds: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> look: RockLook;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var rock_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var rock_sampler: sampler;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    // Vertex alpha describes the surface. Only texture alpha cuts the silhouette,
    // as in the standard shadow pass.
    var surface = in;
@if(VERTEX_COLORS)
    surface.color.a = 1.0;
    var pbr_input = pbr_input_from_standard_material(surface, is_front);
    let rel = in.world_position.xyz - look.centre.xyz;
    let up = normalize(rel);
    let dist = length(in.world_position.xyz - view.world_position);
    // Before any branch: derivatives need uniform control flow.
    let dx = dpdx(rel);
    let dy = dpdy(rel);

    var share = look.params.y;
@if(VERTEX_COLORS)
    share = max(share, 1.0 - step(0.15, in.color.a));
    share *= look.params.x * (1.0 - smoothstep(1700.0, 3300.0, dist));
    if share > 0.001 {
        let n = pbr_input.N;
        let slab = cliff_surface(rock_map, rock_sampler, 0.0, rel, n, dx, dy, dist);
        let gradient = slab.gradient - n * dot(n, slab.gradient);
        pbr_input.N = normalize(n - 2.12 * gradient * share);
        let cavity = clamp(slab.cavity, 0.0, 1.0);
        let tone = clamp(0.1 + slab.tone, 0.0, 1.0);
        // Iron staining collects in joints, leaving pale exposed lips.
        let joint = (1.0 - smoothstep(0.14, 0.48, cavity)) * (1.0 - smoothstep(35.0, 140.0, dist));
        let mineral = mix(vec3(1.04, 1.02, 1.0), vec3(0.61, 0.48, 0.39), joint);
        let stone = pbr_input.material.base_color.rgb * mineral * mix(0.49, 1.57, tone) * (0.56 + 0.64 * cavity);
        pbr_input.material.base_color = vec4(mix(pbr_input.material.base_color.rgb, stone, share), 1.0);
        pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.95 - 0.25 * tone, share);
        let sky_view = 0.7 + 0.3 * max(0.0, dot(pbr_input.N, up));
        pbr_input.diffuse_occlusion *= mix(1.0, sky_view * (0.32 + 0.68 * cavity), share);
    }
    pbr_input.material.diffuse_transmission = 0.0;
@if(VERTEX_COLORS)
    if look.params.y < 0.5 && in.color.a > 0.15 && in.color.a < 0.9 {
        let open = saturate((in.color.a - 0.3) * 2.0);
        // Neighbouring blades hide light from the inside of a crown, sun and sky alike.
        let depth = mix(0.85, 1.78, open);
        let base = pbr_input.material.base_color.rgb;
        // Light that passed a leaf is yellower than light off its face.
        let sun = look.sky.xyz;
        let through = pow(saturate(dot(-pbr_input.V, sun)), 3.0) * step(0.5, dot(sun, sun));
        pbr_input.material.base_color = vec4(base * depth * mix(vec3(1.0), vec3(1.35, 1.15, 0.6), 0.6 * through * open), pbr_input.material.base_color.a);
        pbr_input.material.diffuse_transmission = mix(0.12, 0.55, open) * (0.55 + 0.45 * through);
        pbr_input.material.perceptual_roughness = 0.78;
        pbr_input.material.reflectance = vec3(0.3);
        pbr_input.diffuse_occlusion *= mix(0.74, 1.0, open);
    }
    pbr_input.diffuse_occlusion *= mix(vec3(1.0), sky_fill(pbr_input.N, up, look.sky.xyz), look.sky.w);
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);

    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    out.color = apply_pbr_lighting(pbr_input);
    if lights.n_directional_lights > 0u {
        out.color = vec4(out.color.rgb * cloud_light(rel, look.sky.xyz, look.clouds), out.color.a);
    }
    let eye = view.world_position - look.centre.xyz;
    let sea = look.centre.w + look.params.z;
    out.color = vec4(low_air(out.color.rgb, eye, rel, sea, look.params.w, look.sky, look.clouds.x), out.color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
}
    return out;
}
