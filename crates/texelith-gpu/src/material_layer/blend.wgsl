struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>, // opacity, offset, transition half-width, height scale
    flags: vec4<u32>,      // height blend enabled, cover from above, mask present, height output
    reserved: vec4<u32>,
}
@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<OUTPUT_FORMAT, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var layer: texture_2d<f32>;
@group(1) @binding(1) var base_height: texture_2d<f32>;
@group(1) @binding(2) var layer_height: texture_2d<f32>;
@group(1) @binding(3) var mask: texture_2d<f32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    var weight = u.parameters.x;
    var effective_layer_h = 0.0;
    if u.flags.x != 0u || u.flags.w != 0u {
        let scaled_layer_h = textureLoad(layer_height, p, 0).r * u.parameters.w;
        effective_layer_h = scaled_layer_h;
        if u.flags.x != 0u {
            // Recompute this same weight in every channel pass, including height.
            let base_h = textureLoad(base_height, p, 0).r;
            let offset = u.parameters.y;
            effective_layer_h = select(
                scaled_layer_h + offset,
                scaled_layer_h - offset,
                u.flags.y != 0u,
            );
            let d = select(
                effective_layer_h - base_h,
                base_h - effective_layer_h,
                u.flags.y != 0u,
            );
            let s = u.parameters.z;
            weight *= smoothstep(-s, s, d);
        }
    }
    if u.flags.z != 0u {
        weight *= textureLoad(mask, p, 0).r;
    }
    if u.flags.w != 0u {
        let base_h = textureLoad(base_height, p, 0).r;
        let h = mix(base_h, effective_layer_h, weight);
        textureStore(output, p, vec4<f32>(h, 0.0, 0.0, 1.0));
    } else {
        let rgb = mix(textureLoad(base, p, 0).rgb, textureLoad(layer, p, 0).rgb, weight);
        textureStore(output, p, vec4<f32>(rgb, 1.0));
    }
}
