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
    // by how far out in the crown, 1 wood and the rest), z sea height (m)
    params: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> look: RockLook;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var rock_map: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var rock_sampler: sampler;

struct Layer {
    gradient: vec3<f32>,
    // x cavity, y tone
    material: vec2<f32>,
}

fn layer(p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, w: vec3<f32>) -> Layer {
    let a = textureSampleGrad(rock_map, rock_sampler, p.yz, dx.yz, dy.yz);
    let b = textureSampleGrad(rock_map, rock_sampler, p.zx, dx.zx, dy.zx);
    let c = textureSampleGrad(rock_map, rock_sampler, p.xy, dx.xy, dy.xy);
    let g = vec3(0.0, a.rg - 0.5) * w.x + vec3(b.g - 0.5, 0.0, b.r - 0.5) * w.y + vec3(c.rg - 0.5, 0.0) * w.z;
    return Layer(g, a.ba * w.x + b.ba * w.y + c.ba * w.z);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var pbr_input = pbr_input_from_standard_material(in, is_front);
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
        let s = n * n;
        let w = s * s / dot(s, s);
        // The cliff's two nearer scales, at the same places in space.
        let plates = layer(rel.zxy / 28.7 + 0.31, dx.zxy / 28.7, dy.zxy / 28.7, w.zxy);
        let chips = layer(rel.yzx / 4.13 + 0.72, dx.yzx / 4.13, dy.yzx / 4.13, w.yzx);
        let near = 1.0 - smoothstep(58.0, 230.0, dist);
        var gradient = plates.gradient.yzx * 0.93 + chips.gradient.zxy * 0.7 * near;
        gradient -= n * dot(n, gradient);
        pbr_input.N = normalize(n - 1.55 * gradient * share);
        let cavity = clamp(plates.material.x + (chips.material.x - 0.53) * 0.55 * near, 0.0, 1.0);
        let tone = clamp(0.1 + plates.material.y + (chips.material.y - 0.34) * 0.4 * near, 0.0, 1.0);
        let stone = pbr_input.material.base_color.rgb * mix(0.62, 1.38, tone) * (0.56 + 0.64 * cavity);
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
        let depth = mix(0.7, 1.6, open);
        let base = pbr_input.material.base_color.rgb;
        // Light that passed a leaf is yellower than light off its face.
        let sun = look.sky.xyz;
        let through = pow(saturate(dot(-pbr_input.V, sun)), 3.0) * step(0.5, dot(sun, sun));
        pbr_input.material.base_color = vec4(base * depth * mix(vec3(1.0), vec3(1.35, 1.15, 0.6), 0.6 * through * open), 1.0);
        pbr_input.material.diffuse_transmission = mix(0.12, 0.55, open) * (0.55 + 0.45 * through);
        pbr_input.material.perceptual_roughness = 0.78;
        pbr_input.material.reflectance = vec3(0.3);
        pbr_input.diffuse_occlusion *= mix(0.6, 1.0, open);
    }
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);

    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    out.color = apply_pbr_lighting(pbr_input);
    if look.params.x > 0.5 {
        // The terrain's low air (terrain.wesl), or far props would stand out dark against it.
        let sea = look.centre.w + look.params.z;
        let height = max(length(rel), length(view.world_position - look.centre.xyz)) - sea;
        let path = (1.0 - exp(-dist / 1700.0)) * (1.0 - smoothstep(60.0, 850.0, height)) * (1.0 - smoothstep(3500.0, 9500.0, dist));
        let forward = max(0.0, dot(-pbr_input.V, look.sky.xyz));
        let sunset = 1.0 - smoothstep(0.12, 0.68, dot(up, look.sky.xyz));
        let haze = mix(vec3(0.43, 0.66, 0.92), vec3(1.5, 0.79, 0.36), forward * forward * sunset);
        out.color = vec4(mix(out.color.rgb, haze * lights.ambient_color.rgb * view.exposure * 0.26, path * 0.48), out.color.a);
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
}
    return out;
}
