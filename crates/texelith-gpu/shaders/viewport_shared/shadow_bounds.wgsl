@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var bounds: texture_storage_2d<rgba32float, write>;

var<workgroup> ranges: array<vec2<f32>, 64>;

fn reduce_range(pixel: vec2<u32>, tile: vec2<u32>, lane: u32, first: bool) {
    let p = min(pixel, textureDimensions(source) - 1u);
    let sample = textureLoad(source, vec2<i32>(p), 0);
    ranges[lane] = vec2(sample.x, select(sample.y, sample.x, first));
    for (var step = 32u; step > 0u; step >>= 1u) {
        workgroupBarrier();
        if lane < step {
            let a = ranges[lane];
            let b = ranges[lane + step];
            ranges[lane] = vec2(min(a.x, b.x), max(a.y, b.y));
        }
    }
    if lane == 0u {
        textureStore(bounds, vec2<i32>(tile), vec4(ranges[0], 0.0, 0.0));
    }
}

@compute @workgroup_size(8, 8)
fn from_height(@builtin(global_invocation_id) id: vec3<u32>,
               @builtin(workgroup_id) tile: vec3<u32>,
               @builtin(local_invocation_index) lane: u32) {
    reduce_range(id.xy, tile.xy, lane, true);
}

@compute @workgroup_size(8, 8)
fn from_range(@builtin(global_invocation_id) id: vec3<u32>,
              @builtin(workgroup_id) tile: vec3<u32>,
              @builtin(local_invocation_index) lane: u32) {
    reduce_range(id.xy, tile.xy, lane, false);
}
