import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
};
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@else
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};

import bevy_render::globals::Globals;
@if(VERTEX_UVS_B && VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::{mesh_view_bindings::{view, visibility_ranges}, mesh_bindings::mesh};

// The prepass uses Bevy's compact view layout.
@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> clock: Globals;
@else
@group(0) @binding(11) var<uniform> clock: Globals;

// Both passes bend just the tips. Cell-local phase survives render-origin shifts.
fn breeze(p: vec3<f32>, t: f32, tip: f32) -> vec3<f32> {
    let wave = sin(t * 1.64 + dot(p, vec3(0.27, 0.16, 0.42)));
    let flutter = sin(t * 3.7 + dot(p, vec3(1.2, 0.9, 0.7)));
    return vec3(0.058, 0.012, 0.029) * (wave + 0.32 * flutter) * tip;
}

@vertex
fn vertex(input: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(input, input.instance_index);
    let transform = mesh_functions::get_world_from_local(v.instance_index);
    var tip = 0.0;
    @if(VERTEX_UVS_A) {
        out.uv = v.uv;
        @if(VERTEX_COLORS)
        tip = select(0.0, 1.0 - v.uv.y, v.uv.x < 0.5 && v.color.a > 0.15 && v.color.a < 0.9);
    }
    @if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
    @if(VERTEX_COLORS)
    out.color = v.color;
    var base = v.position;
    @if(VERTEX_UVS_B && VISIBILITY_RANGE_DITHER) {
        // Fade the whole crown around its own root, including the shadow pass.
        let bounds = visibility_ranges[mesh[v.instance_index].flags & 0xffffu].zw;
        let distance = length(view.lod_view_world_position.xyz - transform[3].xyz);
        if distance > bounds.x {
            let fade = smoothstep(bounds.x, bounds.y, distance);
            let x = floor(v.uv_b.x / 4096.0);
            let z = v.uv_b.x - x * 4096.0;
            base -= vec3((x - 2048.0) / 32.0, v.uv_b.y, (z - 2048.0) / 32.0) * fade;
            tip *= 1.0 - fade;
        }
    }
    var p = base;
    if tip > 0.0 { p += breeze(base, clock.time, tip); }
    out.world_position = mesh_functions::mesh_position_local_to_world(transform, vec4(p, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    @if(VERTEX_NORMALS && (!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS))
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, v.instance_index);
    @if(MOTION_VECTOR_PREPASS) {
        var prev = base;
        if tip > 0.0 { prev += breeze(base, clock.time - clock.delta_time, tip); }
        out.previous_world_position = mesh_functions::mesh_position_local_to_world(
            mesh_functions::get_previous_world_from_local(v.instance_index), vec4(prev, 1.0));
    }
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v.instance_index;
    @if(VISIBILITY_RANGE_DITHER && VERTEX_UVS_B)
    out.visibility_range_dither = 0;
    @if(VISIBILITY_RANGE_DITHER && !VERTEX_UVS_B)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(v.instance_index, transform[3]);
    return out;
}
