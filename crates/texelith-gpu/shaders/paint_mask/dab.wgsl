struct Segment { a: vec4<f32>, b: vec4<f32> }

fn dab_weight(
    point: vec2<f32>, stamp: Segment, shape: u32, hardness: f32, curve: vec2<f32>,
) -> f32 {
    if stamp.a.w <= 0.0 { return 0.0; }
    let delta = (point - stamp.a.xy) / stamp.a.w;
    if dot(delta, delta) >= 1.0 { return 0.0; }
    let rotation = stamp.b.xy;
    let p = vec2(dot(delta, rotation), dot(delta, vec2(-rotation.y, rotation.x)));
    var d = length(p);
    var texture_weight = 1.0;
    switch shape {
        case 1u: { d = max(abs(p.x), abs(p.y)) * sqrt(2.0); }
        case 2u: {
            d = 2.0 * max(p.y, 0.8660254 * abs(p.x) - 0.5 * p.y);
        }
        case 3u: {
            d = max(abs(p.x), 0.5 * abs(p.x) + 0.8660254 * abs(p.y)) / 0.8660254;
        }
        case 4u, 5u, 6u: { texture_weight = stamp_texture(p, shape); }
        default: {}
    }
    if d >= 1.0 { return 0.0; }
    var falloff = 1.0;
    if d > hardness {
        let t = (d - hardness) / (1.0 - hardness);
        let s = 1.0 - t;
        falloff = s * s * (1.0 + 2.0 * t) - 3.0 * s * t * (s * curve.x - t * curve.y);
    }
    return clamp(stamp.a.z * stamp.b.z * falloff * texture_weight, 0.0, 1.0);
}

fn stamp_texture(p: vec2<f32>, shape: u32) -> f32 {
    let density = select(15.0, 9.0, shape == 5u);
    let grid = (p + 2.0) * density;
    let cell = vec2<u32>(grid);
    var bits = (cell.x * 1664525u + cell.y * 1013904223u) ^ (shape * 3266489917u);
    bits = (bits ^ (bits >> 16u)) * 2246822519u;
    bits = (bits ^ (bits >> 13u)) * 3266489917u;
    let noise = f32(bits & 255u) / 255.0;
    if shape == 4u { return 0.22 + 0.78 * noise; }
    let center = vec2(f32((bits >> 8u) & 255u), f32((bits >> 16u) & 255u)) / 255.0;
    let offset = fract(grid) - (0.3 + 0.4 * center);
    let dot_weight = 1.0 - smoothstep(0.06, 0.28, length(offset));
    if shape == 5u { return dot_weight * noise; }
    return (0.16 + 0.84 * dot_weight) * noise;
}
