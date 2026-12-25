import package::shaders::weather::{bank, value_noise, wind, twilight, afterglow};
// Cloud shell (#224): a sphere around the planet, seen from inside and outside. Cheap on purpose:
// 3 octaves of value noise on the direction from the planet centre, drifting slowly, one more
// sample towards the sun for the shading of the thick parts, alpha blended. No volumetrics.
import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::view};

struct CloudLook {
    // rgb cloud colour, w coverage 0..1
    color: vec4<f32>,
    // xyz towards the sun, w noise cells over a radian (shell radius / feature size)
    sun: vec4<f32>,
    // x drift in cells per second, y fade-out distance near the camera (m), z fade-in range (m), w cinematic
    misc: vec4<f32>,
    shell: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> look: CloudLook;

// Cloud thickness 0..1 at a point of the unit sphere.
fn thickness(p: vec3<f32>) -> f32 {
    let n = value_noise(p) * 0.56 + value_noise(p * 2.17 + 7.1) * 0.30 + value_noise(p * 4.63 + 13.7) * 0.14;
    let cov = look.color.w;
    let t = 0.74 - 0.42 * cov;
    return smoothstep(t, t + 0.16, n);
}

fn cloud_bank(dir: vec3<f32>, p: vec3<f32>, delta: vec3<f32>) -> vec4<f32> {
    let dist = length(delta);
    let ray = delta / max(dist, 0.001);
    let sun = look.sun.xyz;
    let height = dot(dir, sun);
    let day = smoothstep(-0.14, 0.27, height);
    let toward = sun - dir * height;
    let back = pow(saturate(dot(ray, sun)), 5.0);
    let q = p * 6.7;
    let footprint = max(length(dpdx(q)), length(dpdy(q)));
    // The orbital footprint covers many small wisps. Preserve the front,
    // with less contrast in fine edges and self-shadowing at a distance.
    let orbit = smoothstep(0.18, 0.95, dist / look.shell.x);
    let body = bank(q);
    let edge = (value_noise(q * 10.7) - 0.5) * 0.17 * (1.0 - smoothstep(0.035, 0.1, footprint))
        + (value_noise(q.zxy * 26.3) - 0.5) * 0.085 * (1.0 - smoothstep(0.012, 0.046, footprint));
    let threshold = 0.61 - 0.32 * look.color.w;
    let d = smoothstep(threshold - 0.07, threshold + 0.16, body + edge * (1.0 - orbit * 0.55));
    // Use the observer's horizon for the sky gradient. Cloud tops still
    // see sunlight after the ground falls into shadow.
    let eye = dir * look.shell.x - delta;
    let up = eye / max(length(eye), 1.0);
    let elevation = dot(up, sun);
    let evening = twilight(elevation) * smoothstep(0.0, look.misc.y, look.shell.x - length(eye));
    if d < 0.004 && evening < 0.001 { discard; }
    let shadow = bank(q + toward * 0.23);
    let lit = mix(smoothstep(-0.13, 0.16, body + edge - shadow), 0.64 + 0.22 * d, orbit);
    let rim = (1.0 - d) * (0.35 + back);
    let dusk = 1.0 - smoothstep(0.0, 0.38, height);
    let light = mix(vec3(1.0, 0.97, 0.93), vec3(1.0, 0.56, 0.32), dusk);
    let shade = vec3(0.15, 0.21, 0.33) * (1.0 - 0.46 * d);
    // Scattered night light reaches the upper edges of a bank.
    let night = mix(vec3(0.013, 0.023, 0.052), vec3(0.052, 0.021, 0.037), look.shell.y);
    let fill = mix(night * (1.2 - 0.72 * d), vec3(0.009), day);
    let base = look.color.rgb * (fill + day * (shade + light * (0.78 * lit + rim)));
    let last_light = smoothstep(-0.12, 0.18, height) * smoothstep(-0.15, 0.12, elevation);
    let silver = pow(1.0 - d, 2.0) * (0.32 + back);
    let ember = vec3(1.0, 0.33, 0.105) * (0.34 * lit + silver) * last_light;
    let underside = mix(vec3(0.054, 0.045, 0.092), vec3(0.22, 0.094, 0.085), last_light);
    let col = mix(base, look.color.rgb * (underside + ember), evening);
    let facing = smoothstep(0.02, 0.55, abs(dot(ray, dir)));
    let near = smoothstep(look.misc.y, look.misc.y + look.misc.z, dist);
    let cover = near * d * mix(0.16, 0.84, facing) * (1.0 - 0.14 * orbit) * smoothstep(0.0, 0.3, look.color.w);
    let veil = evening * mix(0.78, 0.17, smoothstep(-0.035, 0.12, elevation)) * (1.0 - cover);
    let sky = afterglow(dot(ray, up), dot(ray, sun), look.shell.y);
    let alpha = cover + veil;
    return vec4((col * cover + sky * veil) / max(alpha, 0.0001), alpha);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.world_normal);
    let drift = wind(look.misc.x);
    let p = dir * look.sun.w + drift;
    if look.misc.w == 1.0 {
        return cloud_bank(dir, p, in.world_position.xyz - view.world_position);
    }
    let d = thickness(p);
    if d < 0.01 { discard; }

    // Shading: thicker towards the sun means in shadow, the sunlit side of a puff is bright.
    let sun = look.sun.xyz;
    let towards = normalize(sun - dir * dot(sun, dir) + vec3(1e-4));
    let d_sun = thickness(p + towards * 0.09 * look.sun.w * 0.15);
    let lit = clamp(1.0 - (d_sun - d) * 2.2 - d * 0.25, 0.0, 1.0);
    let ndl = dot(dir, sun);
    let day = smoothstep(-0.12, 0.3, ndl);
    let shade = 0.10 + day * (0.35 + 0.75 * lit);
    var col = look.color.rgb * shade;

    // Near the camera (inside or next to the layer) the cloud thins out, no wall of white.
    let dist = distance(in.world_position.xyz, view.world_position);
    let near = smoothstep(look.misc.y, look.misc.y + look.misc.z, dist);
    var alpha = d * 0.9 * near;
    if look.misc.w > 0.5 {
        // At grazing angles the shell compresses whole cloud banks into one bright stripe.
        let ray = (in.world_position.xyz - view.world_position) / max(dist, 0.001);
        let facing = smoothstep(0.15, 0.72, abs(dot(ray, dir)));
        alpha *= mix(0.24, 0.92, facing) * smoothstep(0.0, 0.85, d);
        let rim = lit * max(dot(ray, sun), 0.0);
        col *= mix(vec3(0.42, 0.52, 0.68), vec3(1.0, 0.84, 0.65), rim * rim * day);
    }
    if look.misc.w > 1.5 {
        // Dust high up: dark against the stars, its edge glowing where the light is behind it.
        let ray = (in.world_position.xyz - view.world_position) / max(dist, 0.001);
        let behind = pow(max(dot(ray, sun), 0.0), 6.0);
        col = mix(vec3(0.010, 0.010, 0.014), vec3(1.1, 0.42, 0.13), behind * (1.0 - 0.75 * d)) * (0.35 + day);
        alpha *= 0.75;
    }
    return vec4(col, alpha);
}
