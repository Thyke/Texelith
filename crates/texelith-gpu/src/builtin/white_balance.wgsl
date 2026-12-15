// White balance of a decoded photo: a per-channel gain on linear colour.
// Alpha passes through; the gain sits in node.parameters.xyz.
struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>,
    flags: vec4<u32>,
    reserved: vec4<u32>,
}
@group(0) @binding(0) var input_map: texture_2d<f32>;
@group(0) @binding(1) var output_map: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> node: NodeUniform;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= node.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    let color = textureLoad(input_map, p, 0);
    textureStore(output_map, p, vec4<f32>(color.rgb * node.parameters.xyz, color.a));
}
