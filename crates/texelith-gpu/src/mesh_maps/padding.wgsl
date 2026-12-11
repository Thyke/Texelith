@group(0) @binding(0) var position: texture_2d<f32>;
@group(0) @binding(1) var seeds: texture_2d<u32>;
@group(0) @binding(2) var output: texture_storage_2d<r32uint, write>;
@group(0) @binding(3) var<uniform> step: vec4<u32>;

fn encode(p: vec2<i32>) -> u32 {
    return 1u + (u32(p.x) | (u32(p.y) << 16u));
}

fn decode(seed: u32) -> vec2<i32> {
    let value = seed - 1u;
    return vec2<i32>(vec2<u32>(value & 65535u, value >> 16u));
}

@compute @workgroup_size(8, 8)
fn seed(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(output)) { return; }
    let p = vec2<i32>(id.xy);
    textureStore(output, p, vec4(select(0u, encode(p), textureLoad(position, p, 0).w > 0.), 0u, 0u, 0u));
}

@compute @workgroup_size(8, 8)
fn propagate(@builtin(global_invocation_id) id: vec3<u32>) {
    let extent = vec2<i32>(textureDimensions(output));
    let p = vec2<i32>(id.xy);
    if any(p >= extent) { return; }
    var best = 0u;
    var limit = i32(step.y * step.y) + 1;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = p + vec2(x, y) * i32(step.x);
            if any(q < vec2(0)) || any(q >= extent) { continue; }
            let candidate = textureLoad(seeds, q, 0).x;
            if candidate == 0u { continue; }
            let d = decode(candidate) - p;
            let distance = d.x * d.x + d.y * d.y;
            if distance < limit || (distance == limit && candidate < best) {
                limit = distance;
                best = candidate;
            }
        }
    }
    textureStore(output, p, vec4(best, 0u, 0u, 0u));
}
