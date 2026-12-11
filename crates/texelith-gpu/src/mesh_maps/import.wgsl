@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var seeds: texture_2d<u32>;
@group(0) @binding(2) var output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> options: vec4<u32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(output)) { return; }
    let p = vec2<i32>(id.xy);
    let seed = textureLoad(seeds, p, 0).x;
    if seed == 0u { return; }
    let q = vec2<i32>(vec2<u32>((seed - 1u) & 65535u, (seed - 1u) >> 16u));
    var value = textureLoad(source, q, 0).xyz;
    if options.x == 1u {
        value = value * 2. - 1.;
        value = value / max(length(value), 1e-6);
    }
    textureStore(output, p, vec4(value, 1.));
}
