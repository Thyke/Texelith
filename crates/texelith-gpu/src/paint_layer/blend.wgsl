struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>,
    flags: vec4<u32>,
    reserved: vec4<u32>,
}
@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<OUTPUT_FORMAT, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var<storage, read> stroke: array<vec2<f32>>;
@group(1) @binding(1) var accumulation: texture_2d<f32>;
@group(1) @binding(2) var layer_input: texture_2d<f32>;
@group(1) @binding(3) var low_input: texture_2d<f32>;
@group(1) @binding(4) var clipping_base: texture_2d<f32>;

fn wrapped_load(tex: texture_2d<f32>, p: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(tex));
    return textureLoad(tex, (p % size + size) % size, 0).rgb;
}

fn shifted(tex: texture_2d<f32>, pos: vec2<u32>) -> vec3<f32> {
    let p = vec2<f32>(pos) + u.parameters.xy * vec2<f32>(u.dimensions.xy);
    let first = vec2<i32>(floor(p));
    let f = fract(p);
    return mix(
        mix(wrapped_load(tex, first), wrapped_load(tex, first + vec2<i32>(1, 0)), f.x),
        mix(wrapped_load(tex, first + vec2<i32>(0, 1)), wrapped_load(tex, first + vec2<i32>(1, 1)), f.x),
        f.y);
}

@compute @workgroup_size(8, 8)
fn accumulate(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    var previous = vec4<f32>(0.0);
    if u.flags.x != 0u { previous = textureLoad(input, id.xy, 0); }
    let a = stroke[id.y * u.dimensions.x + id.x].x;
    if u.flags.y == 1u {
        let reduced = previous * (1.0 - a);
        textureStore(output, id.xy, select(quantizeToF16(reduced), reduced, u.flags.w != 0u));
        return;
    }
    // Height's green lane is a signed offset over the absolute paint in red.
    if u.flags.y == 4u {
        previous.g += u.parameters.x * a;
        textureStore(output, id.xy, previous);
        return;
    }
    var value = u.parameters.rgb;
    if u.flags.y >= 2u {
        value = shifted(layer_input, id.xy);
        if u.flags.y == 3u {
            value = textureLoad(low_input, id.xy, 0).rgb + (value - shifted(low_input, id.xy));
        }
        if u.flags.z != 0u { value = clamp(value, vec3<f32>(0.0), vec3<f32>(1.0)); }
    }
    var p = previous.rgb * (1.0 - a) + value * a;
    if u.reserved.x != 0u { p.g = previous.g * (1.0 - a); }
    let alpha = previous.a + a * (1.0 - previous.a);
    let result = vec4<f32>(p, alpha);
    textureStore(output, id.xy, select(quantizeToF16(result), result, u.flags.w != 0u));
}

// A ColorSource can supply its canonical full texture during proxy evaluation.
// Integrate its linear texels over this output pixel's footprint.
fn base_at(pos: vec2<u32>) -> vec3<f32> {
    let src = textureDimensions(input);
    if all(src == u.dimensions.xy) { return textureLoad(input, pos, 0).rgb; }
    let ratio = vec2<f32>(src) / vec2<f32>(u.dimensions.xy);
    let lo = vec2<f32>(pos) * ratio;
    let hi = vec2<f32>(pos + vec2<u32>(1u)) * ratio;
    let first = min(vec2<u32>(lo), src - vec2<u32>(1u));
    let end = min(vec2<u32>(ceil(hi)), src);
    let anchor = textureLoad(input, first, 0).rgb;
    var delta = vec3<f32>(0.0);
    var area = 0.0;
    for (var y = first.y; y < end.y; y++) {
        for (var x = first.x; x < end.x; x++) {
            let cell = vec2<f32>(f32(x), f32(y));
            let overlap = min(hi, cell + vec2<f32>(1.0)) - max(lo, cell);
            let weight = overlap.x * overlap.y;
            delta += (textureLoad(input, vec2<u32>(x, y), 0).rgb - anchor) * weight;
            area += weight;
        }
    }
    return anchor + delta / area;
}

@compute @workgroup_size(8, 8)
fn resample(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    textureStore(output, id.xy, vec4<f32>(base_at(id.xy), 1.0));
}

fn blend(base: vec3<f32>, paint: vec3<f32>, mode: u32) -> vec3<f32> {
    switch mode {
        case 1u: { return base * paint; }
        case 2u: { return 1.0 - (1.0 - base) * (1.0 - paint); }
        case 3u: {
            let low = 2.0 * base * paint;
            let high = 1.0 - 2.0 * (1.0 - base) * (1.0 - paint);
            return select(high, low, base < vec3<f32>(0.5));
        }
        case 4u: { return base + paint; }
        default: { return paint; }
    }
}

@compute @workgroup_size(8, 8)
fn composite(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let base = base_at(id.xy);
    let paint = textureLoad(accumulation, id.xy, 0);
    var opacity = u.parameters.x;
    if u.flags.z != 0u { opacity *= textureLoad(clipping_base, id.xy, 0).r; }
    if paint.a == 0.0 {
        var result = base;
        if u.reserved.x != 0u { result += vec3<f32>(opacity * paint.g); }
        textureStore(output, id.xy, vec4<f32>(result, 1.0));
        return;
    }
    let weight = opacity * paint.a;
    var result: vec3<f32>;
    if u.flags.x == 0u {
        // Normal can use premultiplied paint directly, preserving the original arithmetic.
        result = base * (1.0 - weight) + opacity * paint.rgb;
    } else {
        result = mix(base, blend(base, paint.rgb / paint.a, u.flags.x), weight);
    }
    if u.flags.y != 0u { result = clamp(result, vec3<f32>(0.0), vec3<f32>(1.0)); }
    if u.reserved.x != 0u { result += vec3<f32>(opacity * paint.g); }
    textureStore(output, id.xy, vec4<f32>(result, 1.0));
}
