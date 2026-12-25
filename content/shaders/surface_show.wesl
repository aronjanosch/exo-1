// `--show-surface=<channel>` (spike 15 Q): one channel of the surface data drawn flat, to check
// it by eye. Near from the chunk's vertex data, far from the far surface maps, changed over at
// the far maps' own distances. Not part of the look. Channels and packing: planet_core
// surface.rs. No morphing.
import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Show {
    // xyz the planet's centre (render space), w its radius
    centre: vec4<f32>,
    // x, y: camera distance where the far maps start and are all (m; y 0 = no maps)
    fade: vec4<f32>,
    // x the channel, in the order of surface_show.rs
    mode: vec4<u32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> show: Show;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var far_surface: texture_cube_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var far_sampler: sampler;

struct SurfaceVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @if(NEAR)
    @location(1) surface: vec4<u32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) near_colour: vec3<f32>,
    // The bed offset (m): banded per pixel, as a renderer would.
    @location(2) near_bed: f32,
}

fn biome_colour(id: u32) -> vec3<f32> {
    let t = f32(id) * 0.618034;
    return clamp(abs(fract(vec3(t) + vec3(0.0, 0.6667, 0.3333)) * 6.0 - 3.0) - 1.0, vec3(0.0), vec3(1.0)) * 0.7 + 0.05;
}

fn ramp(v: f32) -> vec3<f32> {
    let low = mix(vec3(0.02, 0.02, 0.18), vec3(0.0, 0.45, 0.45), clamp(v * 2.0, 0.0, 1.0));
    return mix(low, vec3(1.0, 0.9, 0.15), clamp(v * 2.0 - 1.0, 0.0, 1.0));
}

fn bed_offset(rest: vec4<f32>) -> f32 {
    return (rest.w * 255.0 - 128.0) * 2.0;
}

// Beds 30 m thick, as they lie.
fn beds(z: f32) -> vec3<f32> {
    return mix(vec3(0.12), vec3(0.75, 0.55, 0.3), step(0.5, fract(z / 60.0)));
}

// The four words as bytes over 255; `h` the drawn height above the base radius.
fn colour(rock: vec4<f32>, cover: vec4<f32>, climate: vec4<f32>, rest: vec4<f32>, h: f32) -> vec3<f32> {
    let snow = clamp(1.0 - dot(cover, vec4(1.0)), 0.0, 1.0);
    let pair = u32(round(rest.x * 255.0));
    switch show.mode.x {
        case 0u: {
            // sediment orange, granite pink, basalt black, slate blue
            return rock.x * vec3(0.8, 0.4, 0.08) + rock.y * vec3(0.65, 0.35, 0.4) + rock.z * vec3(0.02, 0.02, 0.025) + rock.w * vec3(0.05, 0.15, 0.5);
        }
        case 1u: { return mix(biome_colour(pair & 15u), biome_colour(pair >> 4u), rest.y); }
        case 2u: { return ramp(climate.x); }
        case 3u: { return ramp(climate.y); }
        case 4u: { return ramp(climate.z); }
        case 5u: { return ramp(climate.w); }
        case 6u: { return ramp(rest.z); }
        case 7u: { return beds(h + bed_offset(rest)); }
        case 8u: {
            // rock grey, scree brown, sand yellow, soil green, snow white
            return cover.x * vec3(0.18) + cover.y * vec3(0.28, 0.14, 0.05) + cover.z * vec3(0.8, 0.6, 0.15) + cover.w * vec3(0.05, 0.3, 0.05) + vec3(snow);
        }
        case 9u: { return ramp(cover.x); }
        case 10u: { return ramp(cover.y); }
        case 11u: { return ramp(cover.z); }
        case 12u: { return ramp(cover.w); }
        default: { return ramp(snow); }
    }
}

@vertex
fn vertex(v: SurfaceVertex) -> Varyings {
    var out: Varyings;
    let world = mesh_functions::mesh_position_local_to_world(mesh_functions::get_world_from_local(v.instance_index), vec4<f32>(v.position, 1.0));
    out.world = world.xyz;
    out.position = position_world_to_clip(world.xyz);
    out.near_colour = vec3(0.0);
    out.near_bed = 0.0;
    @if(NEAR) {
        let h = length(world.xyz - show.centre.xyz) - show.centre.w;
        out.near_bed = bed_offset(unpack4x8unorm(v.surface.w));
        out.near_colour = colour(unpack4x8unorm(v.surface.x), unpack4x8unorm(v.surface.y), unpack4x8unorm(v.surface.z), unpack4x8unorm(v.surface.w), h);
    }
    return out;
}

// Equal-angle cube map, as planet_core::farmap::cube_dir bakes it.
fn far_lookup(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    return atan(d / max(a.x, max(a.y, a.z))) * 1.2732395;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let rel = in.world - show.centre.xyz;
    let at = far_lookup(normalize(rel));
    var far_t = 0.0;
    if show.fade.y > 0.0 {
        far_t = smoothstep(show.fade.x, show.fade.y, distance(in.world, view.world_position));
        // A mesh without the data (the impostor) has only the maps.
        @if(!NEAR) {
            far_t = 1.0;
        }
    }
    let rock = textureSampleLevel(far_surface, far_sampler, at, 0, 0.0);
    let cover = textureSampleLevel(far_surface, far_sampler, at, 1, 0.0);
    let climate = textureSampleLevel(far_surface, far_sampler, at, 2, 0.0);
    // Ids must not be filtered: one texel of the four.
    let rest = vec4(textureGather(0, far_surface, far_sampler, at, 3).w, textureGather(1, far_surface, far_sampler, at, 3).w,
        textureGather(2, far_surface, far_sampler, at, 3).w, textureGather(3, far_surface, far_sampler, at, 3).w);
    let h = length(rel) - show.centre.w;
    if show.mode.x == 7u {
        return vec4(beds(h + mix(in.near_bed, bed_offset(rest), far_t)), 1.0);
    }
    return vec4(mix(in.near_colour, colour(rock, cover, climate, rest, h), far_t), 1.0);
}
