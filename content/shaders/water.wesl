import package::shaders::weather::{cloud_light, afterglow, twilight, shell_hit, bank, wind};
// Water surface (#67): the planet's surface colour, more opaque at grazing angles, and a
// gentle moving ripple in the normal (two layers of solid noise in planet space). No
// fluid simulation. The basalt comparison adds a directional sky and shorter waves.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    mesh_view_bindings::{globals, view, lights},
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

struct WaterLook {
    // xyz planet centre in render space
    centre: vec4<f32>,
    // rgb surface colour, w opacity
    surface: vec4<f32>,
    // x ripple size (m), y speed (m/s), z directional reflection, w the astra look
    ripple: vec4<f32>,
    clouds: vec4<f32>,
    evening: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> water: WaterLook;

struct Far {
    // x, y: camera distance where the far maps start and are all (m; y 0 = none), z normal
    // exaggeration, w occlusion strength
    fade: vec4<f32>,
    surface: vec4<f32>,
    deep: vec4<f32>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> far: Far;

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

fn waves(p: vec3<f32>, t: f32) -> f32 {
    return value_noise(p + vec3(t, 0.0, t * 0.7)) + 0.5 * value_noise(p * 2.3 - vec3(t * 0.8, t * 0.3, 0.0));
}

// Short waves over the noise swell: seven directions spread over the sphere, so several cross
// at any place on the planet, each bent by slow noise. Straight wave trains read as a comb.
// Filter the projected wavelengths before they flicker at grazing angles.
fn wave_slope(p: vec3<f32>, t: f32, px: f32) -> vec3<f32> {
    // Turned against each other, or the grid of the noise shows as a lattice in the glitter.
    let q = vec3(0.80 * p.x - 0.60 * p.z, p.y, 0.60 * p.x + 0.80 * p.z);
    let r = vec3(q.x, 0.60 * q.y - 0.80 * q.z, 0.80 * q.y + 0.60 * q.z);
    let bend = vec3(value_noise(q * 0.17), value_noise(r * 0.23 + 17.0), value_noise(r.zxy * 0.61 + 5.0)) * vec3(11.0, 10.0, 5.0);
    var slope = vec3(0.0);
    var k = 1.3;
    for (var i = 0; i < 7; i++) {
        // A golden-angle walk from pole to pole.
        let z = 1.0 - (2.0 * f32(i) + 1.0) / 7.0;
        let a = 2.39996 * f32(i) + 0.7;
        let d = vec3(sqrt(1.0 - z * z) * vec2(cos(a), sin(a)), z);
        let phase = dot(d, p) * k + dot(bend, cos(vec3(2.1, 3.7, 5.3) * f32(i) + vec3(0.3, 1.1, 2.0))) + t * 2.6 * sqrt(k);
        slope += d * sin(phase) * 0.036 * (1.0 - smoothstep(0.5, 2.6, px * k));
        k *= 1.39;
    }
    // Patches of calmer water, metres to tens of metres across.
    return slope * (0.45 + 1.1 * value_noise(p * 0.061 + 3.0));
}

// Diffuse sky reflected into the eye. The specular sun disk is left to
// Bevy's direct BRDF so the cliff shadow also cuts its path over the water.
fn reflected_sky(ray: vec3<f32>, up: vec3<f32>) -> vec3<f32> {
    let height = max(0.0, dot(ray, up));
    let horizon = exp(-height * 4.4);
    var sky = lights.ambient_color.rgb * mix(vec3(0.085, 0.14, 0.22), vec3(0.36, 0.39, 0.43), horizon);
    for (var i = 0u; i < lights.n_directional_lights; i++) {
        let sun = lights.directional_lights[i].direction_to_light;
        let elevation = dot(sun, up);
        let day = smoothstep(-0.04, 0.12, elevation);
        let low = 1.0 - smoothstep(0.12, 0.64, elevation);
        let glow = pow(max(0.0, dot(ray, sun)), 7.0);
        let tint = mix(vec3(0.45, 0.70, 1.0), vec3(1.0, 0.62, 0.29), low * horizon);
        sky += lights.directional_lights[i].color.rgb * tint * day * (0.009 * horizon + 0.07 * glow);
    }
    if water.ripple.w > 0.5 {
        // The disc's ring (deep_sky.wesl) by its angle from the hole, brighter to one side.
        let hole = lights.directional_lights[0].direction_to_light;
        let side = normalize(cross(up, hole));
        let away = acos(clamp(dot(ray, hole), -1.0, 1.0));
        let ring = smoothstep(0.12, 0.17, away) * exp(-max(away - 0.17, 0.0) * 5.5);
        let glow = exp(-away * 2.3);
        let gold = vec3(1.0, 0.50, 0.17) * (ring * (1.5 + 5.0 * dot(ray, side)) + 0.16 * glow);
        return sky * view.exposure * 0.045 + max(gold, vec3(0.0));
    }
    return sky * view.exposure;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let rel = in.world_position.xyz - water.centre.xyz;
    var up = normalize(rel);
    // Seen from below, by where the camera is: a sheet that dips into its bank has triangles
    // facing away from a camera above it, and by winding they shaded as dark teeth.
    if dot(view.world_position - in.world_position.xyz, up) < 0.0 {
        up = -up;
    }
    let size = max(water.ripple.x, 0.1);
    let t = globals.time * water.ripple.y / size;
    let p = rel / size;
    var tx = normalize(cross(up, vec3(0.0, 1.0, 0.0001)));
    let ty = cross(up, tx);
    let e = 0.2;
    let h0 = waves(p, t);
    let dx = (waves(p + tx * e, t) - h0) / e;
    let dy = (waves(p + ty * e, t) - h0) / e;
    let directional = water.ripple.z > 0.5;
    let px = max(length(dpdx(rel)), length(dpdy(rel)));
    let swell = tx * dx + ty * dy;
    var n = normalize(up - swell * 0.12);
    if directional {
        let detail = wave_slope(rel, globals.time * water.ripple.y, px);
        let slope = swell * (mix(0.085, 0.030, water.ripple.w) * (1.0 - smoothstep(0.1, 1.5, px / size))) + detail;
        n = normalize(up - slope + up * dot(up, slope));
    }
    pbr_input.N = n;
    pbr_input.world_normal = n;
    let facing = clamp(dot(n, pbr_input.V), 0.0, 1.0);
    var alpha = mix(water.surface.a, 1.0, pow(1.0 - facing, 4.0));
    if directional {
        // Keep the bottom visible through the shallows. The terrain shader
        // handles water depth at the bed, even where a coastline bends.
        alpha = mix(0.42, 0.91, pow(1.0 - facing, 2.7));
    }
    if far.fade.y > 0.0 {
        alpha *= 1.0 - smoothstep(0.45, 0.55, smoothstep(far.fade.x, far.fade.y, length(in.world_position.xyz - view.world_position)));
    }
    pbr_input.material.base_color = vec4(water.surface.rgb, alpha);
    if directional {
        let deep = mix(vec3(0.29, 0.19, 0.15), vec3(0.10, 0.05, 0.04), water.ripple.w);
        pbr_input.material.base_color = vec4(water.surface.rgb * deep, alpha);
        pbr_input.material.perceptual_roughness = mix(0.19, 0.39, smoothstep(0.015, 0.6, px));
        pbr_input.material.reflectance = vec3(0.36);
        pbr_input.world_normal = up;
    }
    var out: FragmentOutput;
@if(PREPASS_PIPELINE) {
    out = deferred_output(in, pbr_input);
} @else {
    out.color = apply_pbr_lighting(pbr_input);
    if lights.n_directional_lights > 0u {
        out.color = vec4(out.color.rgb * cloud_light(rel, lights.directional_lights[0].direction_to_light, water.clouds), out.color.a);
    }
    if directional && dot(rel, up) > 0.0 {
        let ray = reflect(-pbr_input.V, n);
        let fresnel = 0.021 + 0.979 * pow(1.0 - facing, 5.0);
        var sky = reflected_sky(ray, up);
        let star = water.evening.xyz;
        let evening = twilight(dot(star, up));
        if evening > 0.0 && dot(star, star) > 0.5 {
            let glow = afterglow(dot(ray, up), dot(ray, star), water.evening.w);
            sky = mix(sky, glow * 0.56, evening * 0.72);
        }
        if dot(star, star) > 0.5 {
            let night = 1.0 - smoothstep(-0.24, -0.045, dot(star, up));
            let airglow = mix(vec3(0.016, 0.052, 0.115), vec3(0.105, 0.028, 0.045), water.evening.w);
            sky = mix(sky, airglow * exp(-abs(dot(ray, up)) * 5.0), 0.58 * night);
        }
        // Waves smear the fine edges. Reflect only the broad cloud banks,
        // leaving the direct glint to the shadowed specular lobe.
        if water.clouds.x > length(rel) && dot(ray, up) > 0.0 {
            let hit = shell_hit(rel, ray, water.clouds.x);
            let body = bank((hit * water.clouds.y + wind(water.clouds.z)) * 6.7);
            let threshold = 0.61 - 0.32 * water.clouds.w;
            let cover = smoothstep(threshold - 0.06, threshold + 0.17, body);
            let day = smoothstep(-0.13, 0.26, dot(star, up));
            let lit = mix(vec3(0.32, 0.37, 0.46), vec3(0.65, 0.24, 0.095), evening);
            let cloud = mix(vec3(0.028, 0.022, 0.045), lit, day) * (1.0 - 0.45 * cover);
            sky = mix(sky, cloud, cover * 0.60 * smoothstep(0.0, 0.3, water.clouds.w));
        }
        out.color = vec4(out.color.rgb + sky * fresnel, out.color.a);
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
}
    return out;
}
