@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<uniform> pixel: vec2<u32>;
@group(0) @binding(2) var<storage, read_write> sample: f32;

@compute @workgroup_size(1)
fn main() {
    sample = textureLoad(depth, vec2<i32>(pixel), 0);
}
