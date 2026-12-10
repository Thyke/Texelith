struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>, // low, high, breakup, AO sample spacing in source pixels
    flags: vec4<u32>,      // source mode, invert, noise scale, seed
    reserved: vec4<u32>,
}
@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;

fn lattice_value(cell: vec2<u32>, period: u32, octave: u32) -> f32 {
    let wrapped = cell % vec2<u32>(period);
    var hash = u.flags.w ^ (wrapped.x * 0x9e3779b9u) ^ (wrapped.y * 0x85ebca6bu)
        ^ (octave * 0xc2b2ae35u);
    hash = (hash ^ (hash >> 16u)) * 0x7feb352du;
    hash = (hash ^ (hash >> 15u)) * 0x846ca68bu;
    hash ^= hash >> 16u;
    return f32(hash >> 8u) / 16777215.0;
}

fn value_noise(uv: vec2<f32>, period: u32, octave: u32) -> f32 {
    let p = uv * f32(period);
    let cell = vec2<u32>(floor(p));
    let f = fract(p);
    let fade = f * f * (3.0 - 2.0 * f);
    let top = mix(lattice_value(cell, period, octave),
        lattice_value(cell + vec2<u32>(1u, 0u), period, octave), fade.x);
    let bottom = mix(lattice_value(cell + vec2<u32>(0u, 1u), period, octave),
        lattice_value(cell + vec2<u32>(1u, 1u), period, octave), fade.x);
    return mix(top, bottom, fade.y);
}

fn tile_noise(uv: vec2<f32>) -> f32 {
    var period = u.flags.z;
    var amplitude = 1.0;
    var value = 0.0;
    for (var octave = 0u; octave < 3u; octave++) {
        value += amplitude * value_noise(uv, period, octave);
        period *= 2u;
        amplitude *= 0.5;
    }
    return value / 1.75;
}

fn occlusion(pixel: vec2<i32>) -> f32 {
    let center = textureLoad(input, pixel, 0).r;
    if u.parameters.w == 0.0 { return 1.0 - center; }

    // A wider horizon does not filter the center height that anchors every ray.
    // Average the resulting visibility before levels to suppress that fine noise.
    let size = vec2<i32>(u.dimensions.xy);
    let spacing = u.parameters.w * vec2<f32>(u.dimensions.xy) / vec2<f32>(u.dimensions.zw);
    let stride = max(vec2<i32>(1), vec2<i32>(round(spacing)));
    let weights = array<f32, 5>(1.0, 4.0, 6.0, 4.0, 1.0);
    var sum = 0.0;
    for (var y = 0; y < 5; y++) {
        for (var x = 0; x < 5; x++) {
            let tap = pixel + vec2<i32>(x - 2, y - 2) * stride;
            let wrapped = ((tap % size) + size) % size;
            sum += textureLoad(input, wrapped, 0).r * weights[x] * weights[y];
        }
    }
    let amount = min(1.0, max(spacing.x, spacing.y));
    return 1.0 - mix(center, sum / 256.0, amount);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let noise_source = u.flags.x == 2u;
    let breakup = u.parameters.z;
    var n = 0.0;
    if noise_source || breakup > 0.0 {
        let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(u.dimensions.xy);
        n = tile_noise(uv);
    }

    // White selects convex edges, concave cavities, occluded areas, or high ground.
    // Curvature already separates convex and concave values. Horizon AO stores visibility.
    var value = n;
    if u.flags.x == 1u {
        value = occlusion(vec2<i32>(id.xy));
    } else if !noise_source {
        value = textureLoad(input, id.xy, 0).r;
    }
    var mask = smoothstep(u.parameters.x, u.parameters.y, value);
    if u.flags.y != 0u { mask = 1.0 - mask; }
    // Subtract noise after levels and inversion, with exact identity at zero breakup.
    mask = clamp(mask - breakup * n, 0.0, 1.0);
    textureStore(output, id.xy, vec4<f32>(mask));
}
