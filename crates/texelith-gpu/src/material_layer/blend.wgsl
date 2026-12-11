// Material layer blend. Every channel pass recomputes the same blend weight
//
//     w = opacity * [height_blend ? smoothstep(-s, s, d) : 1] * [mask ? mask : 1]
//
// where d compares the layer's effective height with the stack height below.
// The height pass (mode 1) then reshapes the layer's height with two optional
// controls, both zero by default (the output is then exactly the plain mix):
//
//   Wrap (0..1): how much the layer conforms to the surface below.
//       covered = mix(h_eff, base_h, wrap)
//       wrap = 0 keeps the layer's own relief, wrap = 1 takes the underlying
//       relief, so the covering material lies on it instead of forming a slab.
//       The weight w does not depend on wrap.
//   Preserve details (0..1): keeps the underlying fine relief visible through
//       the covering layer, scaled by the coverage and by (1 - wrap), since a
//       fully wrapped layer already takes the underlying relief:
//       h = mix(base_h, covered, w)
//           + w * (1 - wrap) * preserve * (base_h - lowpass(base_h))
//       lowpass is a 9x9 binomial blur over the stack height entering the layer,
//       taps spaced so the kernel reaches 1% of the larger tile side (the
//       smart mask blur kernel, sampled periodically and bilinearly). It is
//       evaluated only when preserve is non-zero.
//
// Mode 3 writes the blend weight w itself as a greyscale diagnostic map.
struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>, // opacity, offset, transition half-width, height scale
    flags: vec4<u32>,      // height blend, cover from above, input flags, output mode
    // Linear channel RGB and surface height as float bits. In the height pass
    // the RGB lanes carry wrap, preserve details and one spare lane instead.
    reserved: vec4<u32>,
}
@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<OUTPUT_FORMAT, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var layer: texture_2d<f32>;
@group(1) @binding(1) var base_height: texture_2d<f32>;
@group(1) @binding(2) var layer_height: texture_2d<f32>;
@group(1) @binding(3) var mask: texture_2d<f32>;
@group(1) @binding(4) var clipping_base: texture_2d<f32>;
@group(1) @binding(5) var<uniform> blend: NodeUniform; // placement pass only

fn flag(bits: u32) -> bool { return (u.flags.z & bits) != 0u; }

// Return the effective layer height and its blend weight before opacity and masks.
fn height_weight(p: vec2<i32>, h: f32, settings: NodeUniform) -> vec2<f32> {
    let scaled = h * settings.parameters.w;
    if settings.flags.x == 0u { return vec2<f32>(scaled, 1.0); }
    let cover = settings.flags.y != 0u;
    let offset = settings.parameters.y;
    let effective = select(scaled + offset, scaled - offset, cover);
    let below = textureLoad(base_height, p, 0).r;
    let d = select(effective - below, below - effective, cover);
    let s = settings.parameters.z;
    return vec2<f32>(effective, smoothstep(-s, s, d));
}

// Alpha carries the footprint and height comparison. Masking and clipping
// still operate on the canvas in the subsequent blend.
@compute @workgroup_size(8, 8)
fn place(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let uv = placed_uv(id.xy);
    let repeat = u.flags.y == 0u;
    if !repeat && (any(uv < vec2<f32>(0)) || any(uv >= vec2<f32>(1))) {
        textureStore(output, id.xy, vec4<f32>(0));
        return;
    }
    var rgb = vec3<f32>(0);
    var hw = vec2<f32>(0.0, 1.0);
    if blend.flags.x != 0u || blend.flags.w == 1u {
        var h = bitcast<f32>(blend.reserved.w);
        if (blend.flags.z & 4u) != 0u { h = sample_uv(layer_height, uv, repeat).r; }
        hw = height_weight(vec2<i32>(id.xy), h, blend);
    }
    if blend.flags.w == 1u {
        rgb.r = hw.x;
    } else if (blend.flags.z & 2u) != 0u {
        rgb = sample_uv(layer, uv, repeat).rgb;
    }
    if blend.flags.w == 2u {
        var cs = bitcast<vec2<f32>>(u.reserved.xy);
        if (blend.flags.z & 32u) != 0u { cs.y = -cs.y; }
        rgb = vec3<f32>(rotate_xy(rgb.xy, cs), rgb.z);
    }
    textureStore(output, id.xy, vec4<f32>(rgb, hw.y));
}

fn stack_height(pixel: vec2<i32>) -> f32 {
    let size = vec2<i32>(u.dimensions.xy);
    return textureLoad(base_height, ((pixel % size) + size) % size, 0).r;
}

// Periodic 9x9 binomial blur of the stack height with a bounded tap count.
fn lowpass(p: vec2<i32>) -> f32 {
    let step = 0.01 * f32(max(u.dimensions.x, u.dimensions.y)) * 0.25;
    let weights = array<f32, 9>(1.0, 8.0, 28.0, 56.0, 70.0, 56.0, 28.0, 8.0, 1.0);
    var sum = 0.0;
    for (var y = 0; y < 9; y++) {
        for (var x = 0; x < 9; x++) {
            let q = vec2<f32>(p) + vec2<f32>(f32(x - 4), f32(y - 4)) * step;
            let i = vec2<i32>(floor(q));
            let f = fract(q);
            let value = mix(
                mix(stack_height(i), stack_height(i + vec2<i32>(1, 0)), f.x),
                mix(stack_height(i + vec2<i32>(0, 1)), stack_height(i + vec2<i32>(1, 1)), f.x),
                f.y,
            );
            sum += weights[x] * weights[y] * value;
        }
    }
    return sum / 65536.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    var weight = u.parameters.x;
    var effective_layer_h = 0.0;
    if flag(256u) {
        let placed = textureLoad(layer, p, 0);
        weight *= placed.a;
        effective_layer_h = placed.r;
    } else if u.flags.x != 0u || u.flags.w == 1u || u.flags.w == 3u {
        var h = bitcast<f32>(u.reserved.w);
        if flag(4u) { h = textureLoad(layer_height, p, 0).r; }
        let hw = height_weight(p, h, u);
        effective_layer_h = hw.x;
        weight *= hw.y;
    }
    if flag(1u) {
        weight *= textureLoad(mask, p, 0).r;
    }
    if flag(64u) { weight *= textureLoad(clipping_base, p, 0).r; }
    if u.flags.w == 4u {
        // Mix group channels in a common tangent frame for normal maps.
        var below = bitcast<vec3<f32>>(u.reserved.xyz);
        if flag(8u) { below = textureLoad(base, p, 0).rgb; }
        var above = textureLoad(layer, p, 0).rgb;
        if flag(16u) { below.y = -below.y; }
        if flag(32u) { above.y = -above.y; }
        textureStore(output, p, vec4<f32>(mix(below, above, weight), 1.0));
    } else if u.flags.w == 5u {
        var value = 0.0;
        if flag(8u) { value = textureLoad(base, p, 0).r; }
        if flag(2u) {
            let sample = textureLoad(layer, p, 0);
            value = max(value, select(sample.r, sample.a, flag(128u)));
        }
        textureStore(output, p, vec4<f32>(value * weight));
    } else if u.flags.w == 3u {
        textureStore(output, p, vec4<f32>(weight, 0.0, 0.0, 1.0));
    } else if u.flags.w == 1u {
        let base_h = textureLoad(base_height, p, 0).r;
        let wrap = bitcast<f32>(u.reserved.x);
        let preserve = bitcast<f32>(u.reserved.y);
        var covered = effective_layer_h;
        if wrap != 0.0 { covered = mix(effective_layer_h, base_h, wrap); }
        var h = mix(base_h, covered, weight);
        if preserve != 0.0 && wrap != 1.0 {
            h += weight * (1.0 - wrap) * preserve * (base_h - lowpass(p));
        }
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
