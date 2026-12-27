// Terrain vertex stage (#220, geomorphing): each vertex moves towards the position (and normal)
// it has in the parent chunk's mesh by the chunk's morph factor, so a LOD step does not pop: a
// chunk is fully morphed (the parent's shape) when it appears or disappears, and at its own
// detail near the camera. The factor comes from the camera distance here, with the chunk's edge
// and bound from its mesh tag (set once when it spawns, terrain.rs); the per-vertex data are
// the delta to the parent position and the parent's
// normal. The fragment stage is terrain.wesl. Forward and prepass (depth, shadow) share this.
@if(!PREPASS_PIPELINE)
import package::shaders::weather::cloud_light;
@if(!PREPASS_PIPELINE)
import package::shaders::terrain::{look, sky, badlands};
import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::VertexOutput;

// What goes to the fragment stage. Forward: bevy's `forward_io::VertexOutput`, field for field,
// and the surface data's rock weights behind it (terrain.wesl).
@if(PREPASS_PIPELINE)
alias Out = VertexOutput;
@if(!PREPASS_PIPELINE)
struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @if(VERTEX_UVS_A)
    @location(2) uv: vec2<f32>,
    @if(VERTEX_UVS_B)
    @location(3) uv_b: vec2<f32>,
    @if(VERTEX_TANGENTS)
    @location(4) world_tangent: vec4<f32>,
    @if(VERTEX_COLORS)
    @location(5) color: vec4<f32>,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    @location(6) @interpolate(flat) instance_index: u32,
    @if(VISIBILITY_RANGE_DITHER)
    @location(7) @interpolate(flat) visibility_range_dither: i32,
    // sediment, granite, basalt, slate
    @location(8) rocks: vec4<f32>,
    // Bare rock, scree, wetness, convexity. Unpack before interpolation (Surface::pack).
    @location(9) exposure: vec4<f32>,
    // Sunlight left under the clouds. Their shadows span hundreds of metres, a triangle far less.
    @location(10) sunlit: vec3<f32>,
    // How far the rock's beds are moved (m).
    @location(11) bed: f32,
}

struct MorphParams {
    // x 1 when morphing is on (F4 toggles it); y, z the morph range in chunk edges (near, far)
    on: vec4<f32>,
    // xyz the camera, w 1 to measure from it (the shadow passes draw from the light)
    eye: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> morph_params: MorphParams;

struct TerrainVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @if(PREPASS_PIPELINE && VERTEX_UVS_A)
    @location(1) uv: vec2<f32>,
    @if(PREPASS_PIPELINE && VERTEX_UVS_B)
    @location(2) uv_b: vec2<f32>,
    @if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    @location(3) normal: vec3<f32>,
    @if(PREPASS_PIPELINE && VERTEX_COLORS)
    @location(7) color: vec4<f32>,
    @if(!PREPASS_PIPELINE && VERTEX_NORMALS)
    @location(1) normal: vec3<f32>,
    @if(!PREPASS_PIPELINE && VERTEX_UVS_A)
    @location(2) uv: vec2<f32>,
    @if(!PREPASS_PIPELINE && VERTEX_UVS_B)
    @location(3) uv_b: vec2<f32>,
    // Not a tangent: the other biome's ground and share at a border (#235, terrain.rs).
    @if(!PREPASS_PIPELINE && VERTEX_TANGENTS)
    @location(4) ground_b: vec4<f32>,
    @if(!PREPASS_PIPELINE && VERTEX_COLORS)
    @location(5) color: vec4<f32>,
    @location(10) morph_delta: vec3<f32>,
    @location(11) morph_normal: vec4<f32>,
    @if(!PREPASS_PIPELINE)
    @location(12) surface: vec4<u32>,
}

@vertex
fn vertex(v: TerrainVertex) -> Out {
    var out: Out;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    // The tag holds the chunk's edge and bounding radius (log2(m) x 4096, 16 bits each; 0 for a
    // root). The factor: 0 nearer than `near` edges from the bound, 1 from `far` edges on.
    let tag = mesh_functions::get_tag(v.instance_index);
    var m = 0.0;
    if tag != 0u {
        let edge = exp2(f32(tag & 0xffffu) / 4096.0);
        let bound = exp2(f32(tag >> 16u) / 4096.0);
        let eye = select(view.world_position, morph_params.eye.xyz, morph_params.eye.w > 0.5);
        let d = max(length(eye - world_from_local[3].xyz) - bound, 0.0);
        m = clamp((d / edge - morph_params.on.y) / (morph_params.on.z - morph_params.on.y), 0.0, 1.0) * morph_params.on.x;
    }
    let local = v.position + v.morph_delta * m;
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(local, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.unclipped_depth = out.position.z;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.position.z = min(out.position.z, 1.0);
    @if(VERTEX_UVS_A)
    out.uv = v.uv;
    @if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
    @if(VERTEX_COLORS)
    out.color = v.color;
    @if(!PREPASS_PIPELINE && VERTEX_TANGENTS)
    out.world_tangent = v.ground_b;
    @if(!PREPASS_PIPELINE)
    out.rocks = unpack4x8unorm(v.surface.x);
    @if(!PREPASS_PIPELINE)
    out.exposure = vec4(unpack4x8unorm(v.surface.y).xy, unpack4x8unorm(v.surface.z).zw);
    @if(!PREPASS_PIPELINE)
    out.sunlit = cloud_light(out.world_position.xyz - look.centre.xyz, sky.xyz, badlands.clouds);
    @if(!PREPASS_PIPELINE)
    out.bed = (f32(v.surface.w >> 24u) - 128.0) * 2.0;
    @if(VERTEX_NORMALS && PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(normalize(mix(v.normal, v.morph_normal.xyz, m)), v.instance_index);
    @if(VERTEX_NORMALS && !PREPASS_PIPELINE)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(normalize(mix(v.normal, v.morph_normal.xyz, m)), v.instance_index);
    @if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = mesh_functions::mesh_position_local_to_world(
        mesh_functions::get_previous_world_from_local(v.instance_index), vec4<f32>(local, 1.0));
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v.instance_index;
    @if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(v.instance_index, world_from_local[3]);
    return out;
}
