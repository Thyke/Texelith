struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>, // low, high, breakup, AO sample spacing in source pixels
    flags: vec4<u32>,      // source mode, invert, noise scale, seed
    reserved: vec4<u32>,
    stops: array<vec4<f32>, 4>,
}
@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var component_field: texture_2d<f32>;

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
    var mask = clamp(value, 0.0, 1.0);
    if u.reserved.x == 0u { mask = smoothstep(u.parameters.x, u.parameters.y, value); }
    if u.flags.y != 0u { mask = 1.0 - mask; }
    // Subtract noise after levels and inversion, with exact identity at zero breakup.
    mask = clamp(mask - breakup * n, 0.0, 1.0);
    textureStore(output, id.xy, vec4<f32>(mask));
}

fn gradient(cell: vec2<u32>, period: u32, octave: u32) -> vec2<f32> {
    let gradients = array<vec2<f32>, 8>(
        vec2<f32>(1,0), vec2<f32>(0,1), vec2<f32>(-1,0), vec2<f32>(0,-1),
        vec2<f32>(0.7071,0.7071), vec2<f32>(-0.7071,0.7071),
        vec2<f32>(0.7071,-0.7071), vec2<f32>(-0.7071,-0.7071));
    return gradients[min(7u, u32(lattice_value(cell, period, octave) * 8.0))];
}

fn perlin(p: vec2<f32>, period: u32, octave: u32) -> f32 {
    let cell = vec2<u32>(floor(p));
    let f = fract(p);
    let w = f*f*f*(f*(f*6.0-15.0)+10.0);
    let a = dot(gradient(cell, period, octave), f);
    let b = dot(gradient(cell + vec2<u32>(1,0), period, octave), f - vec2<f32>(1,0));
    let c = dot(gradient(cell + vec2<u32>(0,1), period, octave), f - vec2<f32>(0,1));
    let d = dot(gradient(cell + vec2<u32>(1,1), period, octave), f - vec2<f32>(1,1));
    return 0.5 + 0.5 * mix(mix(a,b,w.x), mix(c,d,w.x), w.y);
}

fn worley(p: vec2<f32>, period: u32, octave: u32) -> f32 {
    let origin = vec2<i32>(floor(p));
    let size = vec2<i32>(i32(period));
    var nearest = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2<i32>(x,y);
            let cell = vec2<u32>((origin + offset + size) % size);
            let jitter = vec2<f32>(lattice_value(cell, period, octave * 2u),
                lattice_value(cell, period, octave * 2u + 1u));
            let delta = vec2<f32>(offset) + 0.15 + 0.7 * jitter - fract(p);
            nearest = min(nearest, dot(delta, delta));
        }
    }
    return sqrt(nearest);
}

fn stack_noise(uv: vec2<f32>) -> f32 {
    if u.flags.y == 0u && u.reserved.x == 3u { return tile_noise(uv); }
    var period = u.flags.z;
    var amplitude = 1.0;
    var sum = 0.0;
    var weight = 0.0;
    for (var octave = 0u; octave < u.reserved.x; octave++) {
        var n: f32;
        switch u.flags.y {
            case 1u: { n = perlin(uv * f32(period), period, octave); }
            case 2u: { n = worley(uv * f32(period), period, octave); }
            default: { n = value_noise(uv, period, octave); }
        }
        sum += amplitude * n;
        weight += amplitude;
        amplitude *= 0.5;
        period *= 2u;
    }
    return sum / weight;
}

fn filtered_noise(pixel: vec2<u32>) -> f32 {
    let extent = vec2<f32>(u.dimensions.xy);
    let center = (vec2<f32>(pixel) + 0.5) / extent;
    // Preserve K26's sampling for both its fused and expanded representations.
    if (u.flags.y == 0u && u.reserved.x == 3u) || all(u.dimensions.xy == u.dimensions.zw) {
        return stack_noise(center);
    }
    let full = vec2<f32>(u.dimensions.zw);
    let lo = vec2<f32>(pixel) * full / extent;
    let hi = min(vec2<f32>(pixel + 1u) * full / extent, full);
    var sum = 0.0;
    for (var y = u32(lo.y); y < u32(ceil(hi.y)); y++) {
        for (var x = u32(lo.x); x < u32(ceil(hi.x)); x++) {
            let p = vec2<f32>(f32(x), f32(y));
            let overlap = min(p + 1.0, hi) - max(p, lo);
            sum += stack_noise((p + 0.5) / full) * overlap.x * overlap.y;
        }
    }
    return sum / ((hi.x - lo.x) * (hi.y - lo.y));
}

fn wrapped(pixel: vec2<i32>) -> f32 {
    let size = vec2<i32>(u.dimensions.xy);
    return textureLoad(input, ((pixel % size) + size) % size, 0).r;
}

fn blur(pixel: vec2<u32>) -> f32 {
    let step = u.parameters.x * vec2<f32>(u.dimensions.xy) / 4096.0;
    let weights = array<f32, 5>(1,4,6,4,1);
    var sum = 0.0;
    for (var y = 0; y < 5; y++) {
        for (var x = 0; x < 5; x++) {
            let p = vec2<f32>(pixel) + vec2<f32>(f32(x-2),f32(y-2)) * step;
            let i = vec2<i32>(floor(p));
            let f = fract(p);
            let value = mix(mix(wrapped(i), wrapped(i + vec2<i32>(1,0)), f.x),
                mix(wrapped(i + vec2<i32>(0,1)), wrapped(i + vec2<i32>(1,1)), f.x), f.y);
            sum += weights[x] * weights[y] * value;
        }
    }
    return sum / 256.0;
}

fn stop_at(index: u32) -> vec2<f32> {
    let pair = u.stops[index / 2u];
    return select(pair.xy, pair.zw, index % 2u == 1u);
}

fn gradient_remap(value: f32) -> f32 {
    var a = stop_at(0u);
    var result = a.y;
    for (var i = 1u; i < u.flags.y; i++) {
        let b = stop_at(i);
        if value >= a.x {
            let width = b.x - a.x;
            let t = select(1.0, clamp((value - a.x) / select(1.0, width, width > 0.0), 0.0, 1.0), width > 0.0);
            result = mix(a.y, b.y, t);
        }
        a = b;
    }
    return result;
}

// Plane UVs for now. P-6 will supply a world/object-space position in 3D.
fn position_gradient(uv: vec2<f32>) -> f32 {
    let direction = u.parameters.xy;
    let axis = dot(uv * 2.0 - 1.0, direction) / (abs(direction.x) + abs(direction.y));
    let mirrored = u.flags.y != 0u;
    let distance = select(axis, abs(axis), mirrored) - u.parameters.z;
    let softness = u.parameters.w;
    if softness == 0.0 { return step(0.0, distance); }
    return select(0.5 + distance / (2.0 * softness), distance / softness, mirrored);
}

fn normal_direction(uv: vec2<f32>) -> f32 {
    let threshold = u.parameters.z;
    if u.flags.y == 0u { return select(0.0, 1.0, threshold == 0.0); }
    let n = sample_uv(input, uv, false).xyz;
    let tangent = vec2<f32>(n.x, select(n.y, -n.y, u.flags.z != 0u));
    if all(tangent == vec2<f32>(0.0)) {
        return select(0.0, 1.0, threshold == 0.0);
    }
    let facing = dot(tangent, u.parameters.xy);
    let tilt = atan2(facing, max(n.z, 1e-8));
    let end = min(1.57079632679, threshold + u.parameters.w);
    if end <= threshold { return step(threshold, tilt); }
    return smoothstep(threshold, end, tilt);
}

@compute @workgroup_size(8, 8)
fn stack_main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(u.dimensions.xy);
    var result: f32;
    switch u.flags.x {
        case 1u: { result = occlusion(vec2<i32>(id.xy)); }
        case 2u: { result = filtered_noise(id.xy); }
        case 3u: { result = u.parameters.x; }
        case 4u: {
            let a = textureLoad(input, id.xy, 0).r;
            let b = textureLoad(component_field, id.xy, 0).r;
            let opacity = u.parameters.x;
            switch u.flags.y {
                case 1u: { result = a + opacity * b; }
                case 2u: { result = a - opacity * b; }
                case 3u: { result = mix(a, a*b, opacity); }
                case 4u: { result = mix(a, max(a,b), opacity); }
                case 5u: { result = mix(a, min(a,b), opacity); }
                default: { result = mix(a, b, opacity); }
            }
        }
        case 5u: { result = smoothstep(u.parameters.x, u.parameters.y, textureLoad(input, id.xy, 0).r); }
        case 6u: { result = 1.0 - textureLoad(input, id.xy, 0).r; }
        case 7u: { result = blur(id.xy); }
        case 8u: { result = clamp(textureLoad(input, id.xy, 0).r, u.parameters.x, u.parameters.y); }
        case 9u: { result = dot(textureLoad(input, id.xy, 0).rgb, vec3<f32>(0.2126, 0.7152, 0.0722)); }
        case 11u: { result = sample_uv(input, placed_uv(id.xy), true).r; }
        case 12u: { result = gradient_remap(textureLoad(input, id.xy, 0).r); }
        case 13u: {
            let strength = u.parameters.x;
            if strength == 0.0 {
                result = textureLoad(input, id.xy, 0).r;
            } else {
                var offset: vec2<f32>;
                if u.flags.y == 1u {
                    let p = uv * f32(u.flags.z);
                    offset = vec2<f32>(perlin(p, u.flags.z, 0u), perlin(p, u.flags.z, 1u));
                } else {
                    offset = vec2<f32>(value_noise(uv, u.flags.z, 0u), value_noise(uv, u.flags.z, 1u));
                }
                result = sample_uv(input, uv + strength * (offset - 0.5) * 2.0, true).r;
            }
        }
        case 14u: { result = position_gradient(uv); }
        case 15u: { result = normal_direction(uv); }
        case 10u: {
            let tiled = fract(uv * f32(u.flags.z) + u.parameters.xy);
            let size = textureDimensions(input);
            let pixel = min(vec2<u32>(tiled * vec2<f32>(size)), size - vec2<u32>(1u));
            let sample = textureLoad(input, pixel, 0);
            var rgb = select(sample.rgb, vec3<f32>(sample.r), u.reserved.x != 0u);
            if u.flags.w != 0u {
                rgb = select(rgb / 12.92, pow((rgb + 0.055) / 1.055, vec3<f32>(2.4)), rgb > vec3<f32>(0.04045));
            }
            switch u.flags.y {
                case 1u: { result = rgb.r; }
                case 2u: { result = rgb.g; }
                case 3u: { result = rgb.b; }
                case 4u: { result = sample.a; }
                default: { result = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)); }
            }
        }
        default: { result = textureLoad(input, id.xy, 0).r; }
    }
    textureStore(output, id.xy, vec4<f32>(clamp(result, 0.0, 1.0)));
}
