@group(0) @binding(0) var<uniform> material: Material;
@group(0) @binding(1) var height_map: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> seams: array<vec2<u32>>;

@compute @workgroup_size(64)
fn weld(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if index >= seams[0].x { return; }
    let offset = seams[1u + index].y;
    let count = seams[offset].x;
    // Average signed heights so a constant at the midlevel gives exact zero.
    var height = 0.0;
    let level = displacement_mip();
    for (var i = 0u; i < count; i++) {
        height += vertex_height(bitcast<vec2<f32>>(seams[offset + 3u + i]), level) - material.metal_normal.w;
    }
    seams[offset].y = bitcast<u32>(height / f32(count));
}
