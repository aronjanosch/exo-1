import package::shaders::weather::twilight;
import bevy_pbr::render::mesh_view_bindings::{lights, view};

// The sky remains visible to a slope facing away from the sun. A broad side
// light separates adjacent shaded faces without changing direct shadows.
fn sky_fill(n: vec3<f32>, up: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    let tangent = sun - up * dot(sun, up);
    let toward = tangent * inverseSqrt(dot(tangent, tangent) + 0.08);
    let open = smoothstep(-0.6, 0.95, dot(n, up));
    let tint = mix(vec3(0.68, 0.57, 0.51), vec3(1.08, 1.16, 1.32), open);
    return tint * (1.12 + dot(n, 0.26 * toward + 0.39 * cross(up, toward)));
}

// Approximate the density along the sightline at both ends and halfway.
// A low ridge seen from above still has air in front of it. The atmosphere
// renderer handles the distant horizon and the view from orbit.
fn low_air(rgb: vec3<f32>, eye: vec3<f32>, point: vec3<f32>, sea: f32, air: f32, sky: vec4<f32>, shell: f32) -> vec3<f32> {
    if air <= 0.0 || sky.w <= 0.0 { return rgb; }
    let height = vec3(length(eye), length((eye + point) * 0.5), length(point)) - sea;
    let scale = min(air * 0.14, 680.0);
    let density = exp(-max(height, vec3(0.0)) / scale);
    let mean = dot(density, vec3(1.0, 4.0, 1.0) / 6.0);
    let delta = point - eye;
    let d = length(delta);
    let sun = dot(normalize(point), sky.xyz);
    let daylight = smoothstep(-0.12, 0.18, sun);
    let forward = saturate(dot(delta / max(d, 0.01), sky.xyz));
    let warm = pow(forward, 4.0) * (1.0 - smoothstep(0.10, 0.65, sun));
    let tint = mix(vec3(0.52, 0.70, 1.0), vec3(1.85, 1.04, 0.54), warm);
    let radiance = lights.ambient_color.rgb * view.exposure * tint * 0.35;
    // A shallow layer settles in valleys and leaves high ridges clear.
    let valley = dot(density * density * density, vec3(1.0, 4.0, 1.0) / 6.0);
    let path = 1.0 - exp(-(mean + 1.65 * valley) * d / 1550.0);
    let local = (1.0 - smoothstep(0.22, 0.7, height.x / air)) * (1.0 - smoothstep(4000.0, 10000.0, d));
    let base = mix(rgb, radiance, 0.59 * path * local * daylight * sky.w);
    if shell <= 0.0 { return base; }
    // Low sunlight catches airborne dust between ridges. Keep nearby
    // silhouettes crisp and blend the distant end into aerial perspective.
    let evening = twilight(dot(normalize(eye), sky.xyz));
    let scatter = mix(vec3(0.058, 0.078, 0.15), vec3(0.57, 0.185, 0.084), pow(forward, 6.0));
    let depth = path * smoothstep(35.0, 600.0, d) * local;
    let sunset = mix(base, scatter, evening * sky.w * depth * 0.27);
    let night = 1.0 - smoothstep(-0.24, -0.045, dot(normalize(eye), sky.xyz));
    // Keep distant silhouettes separated using the planet's night palette.
    let fill = lights.ambient_color.rgb;
    let tint_night = fill / max(max(fill.r, fill.g), max(fill.b, 0.0001));
    return mix(sunset, tint_night * vec3(0.038, 0.045, 0.078), night * sky.w * depth * 0.48);
}
