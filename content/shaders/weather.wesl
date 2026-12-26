import bevy_pbr::render::mesh_view_bindings::globals;

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.1031);
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

// The eight corners' hashes at once: `hash3` of a corner depends on the fractions per axis, which
// neighbours share. Same values as calling it eight times, at about a third of the work.
fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = fract(i * 0.1031);
    let b = fract((i + 1.0) * 0.1031);
    let x = vec4(a.x, b.x, a.x, b.x);
    let y = vec4(a.yy, b.yy);
    let sum = x + y;
    let base = x * y + sum * 33.33;
    let d0 = base + (sum + 33.33) * a.z;
    let d1 = base + (sum + 33.33) * b.z;
    let h = mix(fract((sum + 2.0 * d0) * (a.z + d0)), fract((sum + 2.0 * d1) * (b.z + d1)), u.z);
    let row = mix(h.xy, h.zw, u.y);
    return mix(row.x, row.y, u.x);
}

// Bend broad fronts around pressure centres. Coordinates are planet-fixed
// and drift with the same wind for the sky, ground shadows and reflections.
fn turn_front(p: vec3<f32>, centre: vec3<f32>, spin: f32) -> vec3<f32> {
    let offset = p - centre;
    // Half-angle rotation tapers to the surrounding flow without a seam.
    let a = spin * exp(-dot(offset, offset) * 0.58);
    let axis = normalize(centre);
    let across = offset - axis * dot(offset, axis);
    return p + (cross(axis, across) - a * across) * (2.0 * a / (1.0 + a * a));
}

fn bank(p: vec3<f32>) -> f32 {
    let q = p * 0.32;
    let bend = turn_front(turn_front(q, vec3(2.8, 2.4, 3.9), 1.8), vec3(-2.6, -2.8, -3.7), -1.65);
    let wave = value_noise(bend * 0.62 + 8.1) - 0.5;
    let lat = bend.y + wave * 2.25 + 0.22 * bend.z;
    let bands = value_noise(vec3(bend.x * 0.42, lat * 1.48, bend.z * 0.53));
    let streak = value_noise(vec3(bend.z, lat * 3.6, bend.x) + 7.1);
    let threads = value_noise(vec3(bend.x * 2.2, lat * 9.0, bend.z * 1.7));
    return 0.40 * bands + 0.20 * streak + 0.18 * threads + 0.22 * value_noise(p * 1.12) + wave * 0.12;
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
