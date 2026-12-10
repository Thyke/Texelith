struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>, // center.xy, size.xy
    flags: vec4<u32>,       // wrap, use image RGB, scalar value bits, mask present
    reserved: vec4<u32>,   // cos and sin of rotation as float bits
}
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var upload: texture_2d<f32>;
@group(1) @binding(1) var mask: texture_2d<f32>;

fn texel(p: vec2<i32>) -> vec4<f32> {
    let a = textureLoad(upload, p, 0).a;
    var value = vec3<f32>(bitcast<f32>(u.flags.z));
    if u.flags.y != 0u {
        value = textureLoad(image, p, 0).rgb;
    }
    // Filter premultiplied samples so transparent texels contribute no color.
    return vec4<f32>(value * a, a);
}

fn bilinear(local: vec2<f32>, extent: vec2<f32>) -> vec4<f32> {
    let p = clamp(local * extent - 0.5, vec2<f32>(0.0), extent - 1.0);
    let first = vec2<i32>(floor(p));
    let next = min(first + 1, vec2<i32>(extent) - 1);
    let weight = fract(p);
    return mix(
        mix(texel(first), texel(vec2<i32>(next.x, first.y)), weight.x),
        mix(texel(vec2<i32>(first.x, next.y)), texel(next), weight.x),
        weight.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let tile = vec2<f32>(u.dimensions.xy);
    var d = (vec2<f32>(id.xy) + 0.5) / tile - u.parameters.xy;
    if u.flags.x != 0u { d -= floor(d + 0.5); }

    let cosine = bitcast<f32>(u.reserved.x);
    let sine = bitcast<f32>(u.reserved.y);
    let inverse = mat2x2<f32>(vec2<f32>(cosine, -sine), vec2<f32>(sine, cosine));
    let rotated = inverse * d;
    let size = u.parameters.zw;
    if any(abs(rotated) > size * 0.5) {
        textureStore(output, id.xy, vec4<f32>(0.0));
        return;
    }

    // Avoid division by zero on backends that flush subnormal sizes.
    let scale = max(size, vec2<f32>(1.17549435e-38));
    let local = rotated / scale + 0.5;
    let extent = vec2<f32>(u.dimensions.zw);
    let step_x = (inverse[0] / tile.x) / scale;
    let step_y = (inverse[1] / tile.y) / scale;
    let footprint = vec2<f32>(length(step_x * extent), length(step_y * extent));
    let taps = vec2<u32>(clamp(ceil(footprint), vec2<f32>(1.0), vec2<f32>(8.0)));
    // Average the transformed tile pixel's footprint with a bounded midpoint grid.
    // A one-tap axis samples its center, giving ordinary bilinear magnification.
    var sum = vec4<f32>(0.0);
    for (var y = 0u; y < taps.y; y++) {
        let dy = (f32(y) + 0.5) / f32(taps.y) - 0.5;
        for (var x = 0u; x < taps.x; x++) {
            let dx = (f32(x) + 0.5) / f32(taps.x) - 0.5;
            sum += bilinear(local + dx * step_x + dy * step_y, extent);
        }
    }
    var coverage = sum / f32(taps.x * taps.y);
    if u.flags.w != 0u {
        // Scale alpha and premultiplied RGB together in tile coordinates.
        coverage *= textureLoad(mask, id.xy, 0).r;
    }
    textureStore(output, id.xy, quantizeToF16(coverage));
}
