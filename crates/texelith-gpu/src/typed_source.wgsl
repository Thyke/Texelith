struct NodeUniform { dimensions: vec4<u32>, parameters: vec4<f32>, flags: vec4<u32>, reserved: vec4<u32> }
@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
fn linear(v: vec3<f32>) -> vec3<f32> {
    return select(pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v / 12.92, v <= vec3<f32>(0.04045));
}
@compute @workgroup_size(8,8)
fn color(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let rgb = linear(textureLoad(input, vec2<i32>(id.xy), 0).rgb);
    // Storage conversion can truncate on DX12. Round explicitly to binary16
    // spacing first so the stored value is exact on every backend.
    let spacing = exp2(max(floor(log2(max(rgb, vec3<f32>(1e-30)))) - 10.0, vec3<f32>(-24.0)));
    let rounded = floor(rgb / spacing + 0.5) * spacing;
    textureStore(output, id.xy, vec4<f32>(rounded, 1.0));
}
@compute @workgroup_size(8,8)
fn normal(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    var n = textureLoad(input, vec2<i32>(id.xy), 0).rgb * 2.0 - 1.0;
    // Preserve the source convention carried by the graph edge. Its consumer
    // canonicalizes to GL once; import must not silently flip that metadata.
    n = normalize(n);
    textureStore(output, id.xy, vec4<f32>(n, 1.0));
}

fn photo_texel(p: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(u.dimensions.zw);
    let wrapped = (p % size + size) % size;
    let rgb = textureLoad(input, wrapped, 0).rgb;
    if u.flags.x == 1u { return normalize(rgb * 2.0 - 1.0); }
    if u.flags.x == 2u { return vec3<f32>(rgb.r); }
    return linear(rgb);
}

fn photo_bilinear(p: vec2<f32>) -> vec3<f32> {
    let first = vec2<i32>(floor(p));
    let f = fract(p);
    return mix(
        mix(photo_texel(first), photo_texel(first + vec2<i32>(1, 0)), f.x),
        mix(photo_texel(first + vec2<i32>(0, 1)), photo_texel(first + 1), f.x),
        f.y);
}

@compute @workgroup_size(8, 8)
fn layer_color(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let footprint = vec2<f32>(u.dimensions.zw) / vec2<f32>(u.dimensions.xy);
    let center = (vec2<f32>(id.xy) + 0.5) * footprint - 0.5;
    // Use the decal's bounded midpoint grid. An enlarged axis has one tap at its center.
    let taps = vec2<u32>(clamp(ceil(footprint), vec2<f32>(1.0), vec2<f32>(8.0)));
    var sum = vec3<f32>(0.0);
    for (var y = 0u; y < taps.y; y++) {
        for (var x = 0u; x < taps.x; x++) {
            let offset = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(taps) - 0.5;
            sum += photo_bilinear(center + offset * footprint);
        }
    }
    let rgb = sum / f32(taps.x * taps.y);
    if u.flags.x == 1u {
        let n = select(vec3<f32>(0.0, 0.0, 1.0), normalize(rgb), dot(rgb, rgb) > 1e-12);
        textureStore(output, id.xy, vec4<f32>(n, 1.0));
        return;
    }
    if u.flags.x == 2u {
        textureStore(output, id.xy, vec4<f32>(rgb.r, 0.0, 0.0, 1.0));
        return;
    }
    textureStore(output, id.xy, quantizeToF16(vec4<f32>(rgb, 1.0)));
}
