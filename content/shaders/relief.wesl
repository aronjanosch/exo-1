struct Cliff {
    gradient: vec3<f32>,
    cavity: f32,
    tone: f32,
}

// Rotate the 2D height derivatives back onto each projection plane. Unlike
// blending full tangent normals, a flat tile adds no tilt even on diagonals.
// A plane that adds next to nothing is not sampled: most faces need one or two of the three.
fn cliff_layer(tile: texture_2d<f32>, smp: sampler, p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, share: vec3<f32>) -> Cliff {
    let kept = max(share - 0.04, vec3(0.0));
    let w = kept / (kept.x + kept.y + kept.z);
    var a = vec4(0.0);
    var b = vec4(0.0);
    var c = vec4(0.0);
    if w.x > 0.0 { a = textureSampleGrad(tile, smp, p.yz, dx.yz, dy.yz); }
    if w.y > 0.0 { b = textureSampleGrad(tile, smp, p.zx, dx.zx, dy.zx); }
    if w.z > 0.0 { c = textureSampleGrad(tile, smp, p.xy, dx.xy, dy.xy); }
    let gx = vec3(0.0, a.rg - 0.5);
    let gy = vec3(b.g - 0.5, 0.0, b.r - 0.5);
    let gz = vec3(c.rg - 0.5, 0.0);
    let material = a.ba * w.x + b.ba * w.y + c.ba * w.z;
    return Cliff(gx * w.x + gy * w.y + gz * w.z, material.x, material.y);
}

fn cliff_surface(tile: texture_2d<f32>, smp: sampler, astra: f32, rel: vec3<f32>, n: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, dist: f32) -> Cliff {
    let s = n * n;
    let w = s * s / dot(s, s);
    // Seen from the air over kilometres: the same relief once more, as gullies and spurs.
    // Incommensurate periods break repetition on long cliffs. The largest scale
    // still has relief from the air. Nearer layers drop out before they alias.
    var cliff = cliff_layer(tile, smp, rel / 179.0, dx / 179.0, dy / 179.0, w);
    if astra > 0.0 {
        let spurs = cliff_layer(tile, smp, rel.yzx / 1130.0 + 0.17, dx.yzx / 1130.0, dy.yzx / 1130.0, w.yzx);
        cliff.gradient += spurs.gradient.zxy * 0.85 * astra;
        cliff.cavity += (spurs.cavity - 0.53) * 0.6 * astra;
        cliff.tone += (spurs.tone - 0.34) * 0.6 * astra;
    }
    if dist < 1400.0 {
        let plates = cliff_layer(tile, smp, rel.zxy / 28.7 + 0.31, dx.zxy / 28.7, dy.zxy / 28.7, w.zxy);
        let k = 1.0 - smoothstep(480.0, 1400.0, dist);
        cliff.gradient += plates.gradient.yzx * k * 0.93;
        cliff.cavity += (plates.cavity - 0.53) * k * 0.68;
        cliff.tone += (plates.tone - 0.34) * k * 0.59;
    }
    if dist < 230.0 {
        let chips = cliff_layer(tile, smp, rel.yzx / 4.13 + 0.72, dx.yzx / 4.13, dy.yzx / 4.13, w.yzx);
        let k = 1.0 - smoothstep(58.0, 230.0, dist);
        cliff.gradient += chips.gradient.zxy * k * 0.55;
        cliff.cavity += (chips.cavity - 0.53) * k * 0.42;
        cliff.tone += (chips.tone - 0.34) * k * 0.27;
    }
    // Close grit fades before individual grains become subpixel.
    if dist < 44.0 {
        let grit = cliff_layer(tile, smp, rel / 0.87 + 0.43, dx / 0.87, dy / 0.87, w);
        let k = 1.0 - smoothstep(8.0, 44.0, dist);
        cliff.gradient += grit.gradient * k * 0.62;
        cliff.cavity += (grit.cavity - 0.53) * k * 0.44;
        cliff.tone += (grit.tone - 0.34) * k * 0.38;
    }
    return cliff;
}
