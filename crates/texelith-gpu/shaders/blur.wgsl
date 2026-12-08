struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>,
    flags: vec4<u32>,
    reserved: vec4<u32>,
}
@group(0) @binding(0) var input_map: texture_2d<f32>;
@group(0) @binding(1) var output_map: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var<uniform> node: NodeUniform;

struct BlurWeights { slots: array<vec4<f32>, 8>, }
@group(1) @binding(0) var<uniform> weights: BlurWeights;
@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= node.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    let radius = i32(node.flags.y);
    let limit = vec2<i32>(node.dimensions.xy) - vec2<i32>(1);
    var total = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var tap = -radius; tap <= radius; tap += 1) {
        let delta = select(vec2<i32>(tap, 0), vec2<i32>(0, tap), node.flags.x == 1u);
        let index = u32(tap + radius);
        var weight: f32;
        if radius <= 15 {
            weight = weights.slots[index / 4u][index % 4u];
        } else {
            let distance = f32(tap) / node.parameters.x;
            weight = exp(-0.5 * distance * distance);
            weight_sum += weight;
        }
        var q = clamp(p + delta, vec2<i32>(0), limit);
        if node.flags.z != 0u {
            let size = vec2<i32>(node.dimensions.xy);
            q = ((p + delta) % size + size) % size;
        }
        total += textureLoad(input_map, q, 0).rgb * weight;
    }
    if radius > 15 { total /= weight_sum; }
    textureStore(output_map, p, vec4<f32>(total, 1.0));
}
