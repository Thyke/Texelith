struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>, // opacity, offset, transition half-width, height scale
    flags: vec4<u32>,      // height blend, cover from above, input flags, output mode
    reserved: vec4<u32>,   // linear channel RGB and surface height as float bits
}
@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<OUTPUT_FORMAT, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var layer: texture_2d<f32>;
@group(1) @binding(1) var base_height: texture_2d<f32>;
@group(1) @binding(2) var layer_height: texture_2d<f32>;
@group(1) @binding(3) var mask: texture_2d<f32>;

fn flag(bits: u32) -> bool { return (u.flags.z & bits) != 0u; }

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    var weight = u.parameters.x;
    var effective_layer_h = 0.0;
    if u.flags.x != 0u || u.flags.w == 1u {
        var h = bitcast<f32>(u.reserved.w);
        if flag(4u) { h = textureLoad(layer_height, p, 0).r; }
        let scaled_layer_h = h * u.parameters.w;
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
    if flag(1u) {
        weight *= textureLoad(mask, p, 0).r;
    }
    if u.flags.w == 1u {
        let base_h = textureLoad(base_height, p, 0).r;
        let h = mix(base_h, effective_layer_h, weight);
        textureStore(output, p, vec4<f32>(h, 0.0, 0.0, 1.0));
    } else {
        var below = vec3<f32>(1.0); // neutral AO
        if u.flags.w == 2u { below = vec3<f32>(0.0, 0.0, 1.0); }
        if flag(8u) { below = textureLoad(base, p, 0).rgb; }
        var above = bitcast<vec3<f32>>(u.reserved.xyz);
        if flag(2u) { above = textureLoad(layer, p, 0).rgb; }
        if flag(16u) { below.y = -below.y; }
        if flag(32u) { above.y = -above.y; }
        var rgb = mix(below, above, weight);
        if u.flags.w == 2u {
            // Normalized lerp in the OpenGL tangent frame. Opposing normals
            // at exactly half weight have no direction, so retain the lower one.
            rgb = select(below, normalize(rgb), dot(rgb,rgb) > 1e-12);
        }
        textureStore(output, p, vec4<f32>(rgb, 1.0));
    }
}
