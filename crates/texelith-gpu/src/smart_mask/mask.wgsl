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
        n = tile_noise(uv, u.flags.z, u.flags.w);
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

fn filtered_noise(pixel: vec2<u32>) -> f32 {
    let extent = vec2<f32>(u.dimensions.xy);
    var center = (vec2<f32>(pixel) + 0.5) / extent;
    // World-space noise on a model (A-1, reserved.y = 1): the input is the
    // baked object-space position. The noise samples a long-period lattice on
    // an oblique plane through it, so it depends on position alone and has no
    // UV seams. It shares the one noise call below; FXC rejects another.
    let mesh = u.reserved.y == 1u;
    if mesh {
        let size = vec2<f32>(textureDimensions(input));
        let position = textureLoad(input, vec2<i32>(center * size), 0);
        if position.w <= 0. { return 0.0; }
        let q = position.xyz * u.parameters.x;
        center = (vec2<f32>(q.x + 0.618034 * q.z, q.y + 0.381966 * q.z) + vec2<f32>(37.0, 59.0)) / 1024.0;
    }
    // Preserve K26's sampling for both its fused and expanded representations.
    if mesh || (u.flags.y == 0u && u.reserved.x == 3u) || all(u.dimensions.xy == u.dimensions.zw) {
        return stack_noise(center, u.flags.y, u.flags.z, u.reserved.x, u.flags.w);
    }
    let full = vec2<f32>(u.dimensions.zw);
    let lo = vec2<f32>(pixel) * full / extent;
    let hi = min(vec2<f32>(pixel + 1u) * full / extent, full);
    var sum = 0.0;
    for (var y = u32(lo.y); y < u32(ceil(hi.y)); y++) {
        for (var x = u32(lo.x); x < u32(ceil(hi.x)); x++) {
            let p = vec2<f32>(f32(x), f32(y));
            let overlap = min(p + 1.0, hi) - max(p, lo);
            sum += stack_noise((p + 0.5) / full, u.flags.y, u.flags.z, u.reserved.x, u.flags.w) * overlap.x * overlap.y;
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

fn pattern_edge(distance: f32, width: f32) -> f32 {
    let softness = u.parameters.w;
    if softness == 0.0 { return step(width, distance); }
    return smoothstep(width - softness * 0.5, width + softness * 0.5, distance);
}

fn pattern(uv: vec2<f32>) -> f32 {
    let phase = vec2<f32>(f32(u.flags.w & 65535u), f32(u.flags.w >> 16u)) / 65536.0;
    let p = (rotate_xy(uv - 0.5, u.parameters.xy) + 0.5) * f32(u.flags.z)
          + bitcast<vec2<f32>>(u.reserved.xy) + phase;
    let width = u.parameters.z;
    switch u.flags.y {
        case 0u: { return 1.0 - pattern_edge(abs(fract(p.x) - 0.5), width * 0.5); }
        case 1u: {
            let index = vec2<i32>(floor(p));
            let inside = 1.0 - max(abs(fract(p.x) * 2.0 - 1.0), abs(fract(p.y) * 2.0 - 1.0));
            let light = f32((index.x + index.y) & 1);
            return mix(0.5, light, pattern_edge(inside, width * 0.5));
        }
        case 2u: {
            let row = floor(p.y);
            let cell = fract(vec2<f32>(p.x * 0.5 + f32(i32(row) & 1) * 0.5, p.y));
            let mortar = min(min(cell.x, 1.0 - cell.x), min(cell.y, 1.0 - cell.y));
            return pattern_edge(mortar, width * 0.25);
        }
        case 3u: { return 1.0 - pattern_edge(length(fract(p) - 0.5), width * 0.5); }
        default: {
            let lattice = vec2<f32>(1.0, 1.7320508);
            let a = (fract(p / lattice + 0.5) - 0.5) * lattice;
            let b = (fract((p - lattice * 0.5) / lattice + 0.5) - 0.5) * lattice;
            let q = abs(select(b, a, dot(a, a) < dot(b, b)));
            let radius = max(q.x, dot(q, vec2<f32>(0.5, 0.8660254)));
            return 1.0 - pattern_edge(radius, 0.5 - width * 0.25);
        }
    }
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
                    offset = vec2<f32>(perlin(p, u.flags.z, 0u, u.flags.w), perlin(p, u.flags.z, 1u, u.flags.w));
                } else {
                    offset = vec2<f32>(value_noise(uv, u.flags.z, 0u, u.flags.w), value_noise(uv, u.flags.z, 1u, u.flags.w));
                }
                result = sample_uv(input, uv + strength * (offset - 0.5) * 2.0, true).r;
            }
        }
        case 14u: { result = position_gradient(uv); }
        case 15u: { result = normal_direction(uv); }
        case 21u: { result = pattern(uv); }
        case 16u, 17u, 18u, 19u, 20u: {
            let size = vec2<f32>(textureDimensions(input));
            let value = textureLoad(input, vec2<i32>(uv * size), 0);
            if value.w > 0. {
                switch u.flags.x {
                    case 16u: { result = value[u.flags.y]; }
                    case 17u: { result = 1. - value.r; }
                    case 18u: {
                        let alignment = dot(normalize(value.xyz), normalize(u.parameters.xyz));
                        let softness = bitcast<f32>(u.reserved.x);
                        result = select(step(u.parameters.w, alignment),
                            smoothstep(u.parameters.w - softness, u.parameters.w + softness, alignment), softness > 0.);
                    }
                    case 19u: {
                        let edge = u.parameters.x;
                        let softness = u.parameters.y;
                        result = select(step(edge, value[u.flags.y]),
                            smoothstep(edge - softness, edge + softness, value[u.flags.y]), softness > 0.);
                    }
                    default: {
                        // One 8-bit quantization step remains selectable after a half-float bake.
                        result = select(0., 1., distance(value.rgb, u.parameters.rgb) <= max(0.002, u.parameters.w));
                    }
                }
            }
        }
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
