import bevy_pbr::render::mesh_view_bindings::globals;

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

// Keep several weather systems visible on small worlds. Sample the same
// field upwind of the sun for broad shadows and break only the edges into wisps.
fn bank(p: vec3<f32>) -> f32 {
    return value_noise(p) * 0.52 + value_noise(p.yzx * 2.13 + 7.1) * 0.30
        + value_noise(p.zxy * 4.61 + 13.7) * 0.18;
}

// A short interval of indirect light while the star passes below the horizon.
// Radiance is in exposed units, shared by sky and water.
fn twilight(elevation: f32) -> f32 {
    return smoothstep(-0.19, -0.035, elevation) * (1.0 - smoothstep(0.04, 0.32, elevation));
}

fn afterglow(altitude: f32, alignment: f32, warmth: f32) -> vec3<f32> {
    let forward = saturate(alignment);
    let band = exp(-abs(altitude) * 5.2);
    let high = mix(vec3(0.074, 0.115, 0.265), vec3(0.23, 0.092, 0.11), warmth);
    let low = mix(vec3(0.52, 0.19, 0.18), vec3(0.68, 0.21, 0.085), warmth);
    return mix(high, low, band) + vec3(1.6, 0.51, 0.13) * band * pow(forward, 9.0);
}

fn wind(speed: f32) -> vec3<f32> {
    return vec3(1.0, 0.0, 0.6) * (globals.time * speed);
}

// Shadows and reflections meet the same spherical cloud field.
fn shell_hit(point: vec3<f32>, ray: vec3<f32>, radius: f32) -> vec3<f32> {
    let along = dot(point, ray);
    let gap = max(0.0, radius * radius - dot(point, point));
    let t = gap / max(sqrt(along * along + gap) + along, 0.001);
    return (point + ray * t) / radius;
}

// Intersect the sun ray with the same spherical layer seen in the sky.
// Thin wisps transmit sunlight. Keep diffuse skylight in the shadow.
fn cloud_light(point: vec3<f32>, sun: vec3<f32>, clouds: vec4<f32>) -> vec3<f32> {
    let gap = clouds.x * clouds.x - dot(point, point);
    let along = dot(point, sun);
    if gap <= 0.0 || along <= 0.0 || clouds.w <= 0.0 { return vec3(1.0); }
    let dir = shell_hit(point, sun, clouds.x);
    let t = length(dir * clouds.x - point);
    let density = bank((dir * clouds.y + wind(clouds.z)) * 6.7);
    let threshold = 0.61 - 0.32 * clouds.w;
    let cover = smoothstep(threshold - 0.04, threshold + 0.17, density);
    let day = smoothstep(0.0, 0.23, along / clouds.x);
    let weight = cover * day * smoothstep(0.0, 0.3, clouds.w) * smoothstep(0.0, 120.0, t);
    return mix(vec3(1.0), vec3(0.49, 0.57, 0.70), weight);
}
