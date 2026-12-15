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
//
// Blend modes (B-2): the main pass reads an operation tag from dimensions.w
// (the shared tags of layer_blend_ops.wgsl; 0 is Normal and keeps the code
// paths above bit for bit). Every mode keeps the coverage weight:
//     out = mix(below, op(below, layer), w)
// Colour, roughness and metallic clamp op() to [0, 1]. Height Add/Subtract
// use the layer height relative to its scaled mid level (0.5 * height scale),
// Max/Min compare the covering height with the stack height. Normal Combine
// (tag 9) bends the layer normal by the stack normal before the usual
// normalized mix. Groups (mode 4) recover their own colour from the
// children's coverage c before blending: own = (result - below (1 - c)) / c.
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

@group(1) @binding(6) var<uniform> adjustment: NodeUniform;
@group(1) @binding(7) var<uniform> source: NodeUniform;
// Underlying radius at evaluation extent, source radius in UV, and band gains.
@group(1) @binding(11) var<uniform> height_filter: vec4<f32>;

const GAUSSIAN_TAPS: array<f32, 5> = array<f32, 5>(1.0, 4.0, 6.0, 4.0, 1.0);

fn blurred_below(p: vec2<i32>, center: f32, size: vec2<u32>) -> f32 {
    let n = vec2<f32>(size);
    let uv = (vec2<f32>(p) + 0.5) / n;
    let stride = (height_filter.x * 0.5) / n;
    var difference = 0.0;
    for (var y = 0; y < 5; y++) {
        for (var x = 0; x < 5; x++) {
            let tap = uv + vec2<f32>(f32(x - 2), f32(y - 2)) * stride;
            let h = sample_uv(base_height, tap, true).r;
            difference += GAUSSIAN_TAPS[x] * GAUSSIAN_TAPS[y] * (h - center);
        }
    }
    return center + difference / 256.0;
}

fn flag(bits: u32) -> bool { return (u.flags.z & bits) != 0u; }

// Rotate hue in HSV while preserving the input chroma and minimum.
fn shift_hue(rgb: vec3<f32>, turns: f32) -> vec3<f32> {
    let high = max(rgb.r, max(rgb.g, rgb.b));
    let low = min(rgb.r, min(rgb.g, rgb.b));
    let chroma = high - low;
    if chroma == 0.0 || turns == 0.0 { return rgb; }
    var sector = (rgb.g - rgb.b) / chroma;
    if high != rgb.r {
        sector = select(4.0 + (rgb.r - rgb.g) / chroma, 2.0 + (rgb.b - rgb.r) / chroma, high == rgb.g);
    }
    let phase = fract(vec3<f32>(sector / 6.0 + turns) + vec3<f32>(0.0, 2.0/3.0, 1.0/3.0));
    return low + chroma * clamp(abs(phase * 6.0 - 3.0) - 1.0, vec3<f32>(0), vec3<f32>(1));
}

fn adjusted(rgb: vec3<f32>) -> vec3<f32> {
    let a = adjustment.parameters;
    switch adjustment.flags.x {
        case 1u: {
            let tinted = rgb * bitcast<vec3<f32>>(adjustment.reserved.xyz);
            let value = (tinted - 0.5) * a.y + 0.5 + a.x;
            let luma = dot(value, vec3<f32>(0.2126, 0.7152, 0.0722));
            return clamp(shift_hue(mix(vec3<f32>(luma), value, a.z), a.w), vec3<f32>(0), vec3<f32>(1));
        }
        case 2u: {
            let value = select(rgb.r, 1.0 - rgb.r, adjustment.flags.y != 0u);
            return vec3<f32>(mix(a.x, a.y, clamp(value, 0.0, 1.0)));
        }
        case 3u: {
            let normal = vec3<f32>(rgb.xy * a.x, rgb.z);
            return select(vec3<f32>(0, 0, 1), normalize(normal), dot(normal, normal) > 1e-12);
        }
        case 4u: { return vec3<f32>(mix(1.0, rgb.r, a.x)); }
        default: { return rgb; }
    }
}

fn channel_height(h: f32, settings: NodeUniform) -> f32 {
    let contrast = bitcast<f32>(settings.dimensions.z);
    return select(clamp((h - 0.5) * contrast + 0.5, 0.0, 1.0), h, contrast == 1.0);
}

// Return the effective layer height and its blend weight before opacity and masks.
fn height_weight(p: vec2<i32>, h: f32, settings: NodeUniform) -> vec2<f32> {
    let scaled = channel_height(h, settings) * settings.parameters.w;
    if settings.flags.x == 0u { return vec2<f32>(scaled, 1.0); }
    let cover = settings.flags.y != 0u;
    let offset = settings.parameters.y;
    let effective = select(scaled + offset, scaled - offset, cover);
    var below = textureLoad(base_height, p, 0).r;
    if height_filter.x > 0.0 {
        below = blurred_below(p, below, settings.dimensions.xy);
    }
    let d = select(effective - below, below - effective, cover);
    let s = settings.parameters.z;
    return vec2<f32>(effective, smoothstep(-s, s, d));
}

fn sheet_texel(tex: texture_2d<f32>, p: vec2<i32>, kind: u32) -> vec4<f32> {
    let value = textureLoad(tex, p, 0);
    if kind == 1u {
        return vec4<f32>(select(pow((value.rgb + 0.055) / 1.055, vec3<f32>(2.4)), value.rgb / 12.92, value.rgb <= vec3<f32>(0.04045)), value.a);
    }
    if kind == 2u { return vec4<f32>(normalize(value.rgb * 2.0 - 1.0), 1.0); }
    return value;
}

// Clamp inside the selected rectangle so bilinear taps cannot pull in a neighbour.
fn sample_sheet(tex: texture_2d<f32>, uv: vec2<f32>, repeat: bool, kind: u32) -> vec4<f32> {
    let strip = u.flags.y == 2u;
    let local = select(select(uv, fract(uv), repeat), vec2<f32>(fract(uv.x), clamp(uv.y, 0.0, 1.0)), strip);
    if u.flags.w != 3u {
        if strip { return sample_strip_uv(tex, local); }
        return sample_uv(tex, uv, repeat);
    }
    let region = source.parameters;
    let n = vec2<f32>(textureDimensions(tex));
    let first = clamp(ceil(region.xy * n - 0.5), vec2<f32>(0), n - 1.0);
    let last = clamp(ceil(region.zw * n - 0.5) - 1.0, first, n - 1.0);
    let p = clamp(mix(region.xy, region.zw, local) * n - 0.5, first, last);
    let i = vec2<i32>(floor(p));
    let j = min(i + 1, vec2<i32>(last));
    let f = fract(p);
    return mix(mix(sheet_texel(tex, i, kind), sheet_texel(tex, vec2<i32>(j.x,i.y), kind), f.x),
               mix(sheet_texel(tex, vec2<i32>(i.x,j.y), kind), sheet_texel(tex, j, kind), f.x), f.y);
}

fn sample_strip_uv(tex: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let n = vec2<i32>(textureDimensions(tex));
    let p = uv * vec2<f32>(n) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let x = (i.x + n.x) % n.x;
    let next_x = (x + 1) % n.x;
    let y = clamp(i.y, 0, n.y - 1);
    let next_y = clamp(i.y + 1, 0, n.y - 1);
    return mix(mix(textureLoad(tex, vec2(x,y), 0), textureLoad(tex, vec2(next_x,y), 0), f.x),
               mix(textureLoad(tex, vec2(x,next_y), 0), textureLoad(tex, vec2(next_x,next_y), 0), f.x), f.y);
}

fn strip_edge_delta(distance: f32, edge: u32, depth: f32) -> f32 {
    let profile = edge >> 16u;
    let width = edge & 65535u;
    if profile == 0u || width == 0u { return 0.0; }
    let t = clamp(distance / f32(width), 0.0, 1.0);
    if profile == 2u { return -depth * (1.0 - t); }
    let shoulder = select(t, max(0.0, t * 2.0 - 1.0), profile == 3u);
    return -depth * (1.0 - shoulder * shoulder * (3.0 - 2.0 * shoulder));
}

fn frequency_active() -> bool {
    return height_filter.z != 1.0 || (height_filter.y > 0.0 && height_filter.w != 1.0);
}

fn bands(center: f32, low: f32) -> f32 {
    return 0.5 + (low - 0.5) * height_filter.z + (center - low) * height_filter.w;
}

fn frequency_stride(size: vec2<u32>) -> vec2<f32> {
    return (height_filter.y * 0.5 * f32(max(size.x, size.y))) / vec2<f32>(size);
}

fn noise_height(p: ProjectionCoords) -> f32 {
    let value = projected_noise(p);
    let contrast = bitcast<f32>(source.dimensions.w);
    return 0.5 + (clamp((value - 0.5) * contrast + 0.5, 0.0, 1.0) - 0.5) * source.parameters.w;
}

fn placed_frequency(p: ProjectionCoords, center: f32, repeat: bool, noise: bool) -> f32 {
    if !frequency_active() { return center; }
    if height_filter.y == 0.0 { return bands(center, center); }
    let stride = frequency_stride(u.dimensions.xy);
    var difference = 0.0;
    for (var y = 0; y < 5; y++) {
        for (var x = 0; x < 5; x++) {
            let tap = offset_projection(p, vec2<f32>(f32(x - 2), f32(y - 2)) * stride);
            var h: f32;
            if noise { h = noise_height(tap); }
            else { h = sample_projected(layer_height, tap, repeat, 0u, false).r; }
            difference += GAUSSIAN_TAPS[x] * GAUSSIAN_TAPS[y] * (h - center);
        }
    }
    return bands(center, center + difference / 256.0);
}

fn unplaced_frequency(p: vec2<i32>, center: f32, textured: bool) -> f32 {
    if !frequency_active() { return center; }
    if height_filter.y == 0.0 || !textured { return bands(center, center); }
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(u.dimensions.xy);
    let stride = frequency_stride(u.dimensions.xy);
    var difference = 0.0;
    for (var y = 0; y < 5; y++) {
        for (var x = 0; x < 5; x++) {
            let tap = uv + vec2<f32>(f32(x - 2), f32(y - 2)) * stride;
            let h = sample_uv(layer_height, tap, true).r;
            difference += GAUSSIAN_TAPS[x] * GAUSSIAN_TAPS[y] * (h - center);
        }
    }
    return bands(center, center + difference / 256.0);
}

// Alpha carries the footprint and height comparison. Masking and clipping
// still operate on the canvas in the subsequent blend.
@compute @workgroup_size(8, 8)
fn place(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let strip = u.flags.y == 2u;
    var uv = placed_uv(id.xy);
    var row = 0.0;
    if strip {
        let canvas = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(u.dimensions.xy);
        row = canvas.y * u.parameters.y - f32(u.reserved.x);
        if row < 0.0 || row >= u.parameters.w {
            textureStore(output, id.xy, vec4<f32>(0));
            return;
        }
        uv = vec2<f32>(canvas.x * u.parameters.x + u.parameters.z, row / u.parameters.w);
    }
    let repeat = u.flags.y == 0u;
    let placed = (u.flags.x & 1u) != 0u;
    let coords = projection_coords(id.xy, uv);
    let full_coverage = (blend.flags.z & 512u) != 0u;
    if !coords.valid || (!full_coverage && placed && !BOX_PROJECTION && !repeat && !strip && (any(uv < vec2<f32>(0)) || any(uv >= vec2<f32>(1)))) {
        textureStore(output, id.xy, vec4<f32>(0));
        return;
    }
    var rgb = bitcast<vec3<f32>>(blend.reserved.xyz);
    var coverage = 1.0;
    if u.flags.w == 1u {
        let n = projected_noise(coords);
        let shaped = clamp((n - 0.5) * bitcast<f32>(source.dimensions.w) + 0.5, 0.0, 1.0);
        let h = 0.5 + (shaped - 0.5) * source.parameters.w;
        let hw = height_weight(vec2<i32>(id.xy), placed_frequency(coords, h, true, true), blend);
        coverage = hw.y;
        rgb = mix(source.parameters.xyz, bitcast<vec3<f32>>(source.reserved.xyz), shaped);
        if blend.flags.w == 1u { rgb = vec3<f32>(hw.x); }
    } else if u.flags.w == 2u {
        let level = channel_height(source.parameters.x, blend);
        let depth = select(level - textureLoad(base_height, id.xy, 0).r, 0.0, full_coverage);
        coverage = select(0.0, 1.0, depth > 0.0);
        if source.parameters.y > 0.0 { coverage = smoothstep(0.0, source.parameters.y, depth); }
        rgb = vec3<f32>(0.0);
        if source.flags.y != 0u {
            let tint = bitcast<vec3<f32>>(source.reserved.xyz);
            let attenuation = clamp(1.0 - depth * source.parameters.z, 0.0, 1.0);
            rgb = select(textureLoad(base, id.xy, 0).rgb * tint * attenuation, tint, full_coverage);
        } else if source.flags.z != 0u {
            rgb = vec3<f32>(source.parameters.w);
        } else if blend.flags.w == 1u {
            rgb = vec3<f32>(level);
        }
    } else {
        // Adjust layers (flag 1024) read the stack below in place of their surface.
        let from_below = (blend.flags.z & 1024u) != 0u;
        if blend.flags.x != 0u || blend.flags.w == 1u {
            var h = bitcast<f32>(blend.reserved.w);
            if from_below && blend.flags.w == 1u {
                h = textureLoad(base_height, id.xy, 0).r;
            } else if (blend.flags.z & 4u) != 0u {
                if placed || u.flags.w == 3u { h = sample_projected(layer_height, coords, repeat, 0u, false).r; }
                else { h = textureLoad(layer_height, id.xy, 0).r; }
                h = placed_frequency(coords, h, repeat, false);
            } else if frequency_active() {
                h = bands(h, h);
            }
            let hw = height_weight(vec2<i32>(id.xy), h, blend);
            coverage = hw.y;
            if blend.flags.w == 1u { rgb.r = hw.x; }
        }
        if blend.flags.w != 1u && (blend.flags.z & 2u) != 0u {
            if placed || u.flags.w == 3u { rgb = sample_projected(layer, coords, repeat, source.flags.z, blend.flags.w == 2u).rgb; }
            else { rgb = textureLoad(layer, id.xy, 0).rgb; }
        }
        if from_below && blend.flags.w != 1u { rgb = textureLoad(base, id.xy, 0).rgb; }
    }
    if u.flags.w == 3u && source.flags.w != 0u {
        let opacity = sample_projected(mask, coords, repeat, 0u, false);
        coverage *= clamp(select(opacity.r, opacity.a, source.flags.y != 0u), 0.0, 1.0);
    }
    if strip && blend.flags.w == 1u {
        let top = strip_edge_delta(row, u.reserved.z, bitcast<f32>(u.dimensions.z));
        let bottom = strip_edge_delta(u.parameters.w - row, u.reserved.w, bitcast<f32>(u.dimensions.w));
        var wear = 1.0;
        if (u.flags.x & 2u) != 0u {
            wear += 0.35 * clamp(textureLoad(mask, id.xy, 0).r, 0.0, 1.0);
        }
        rgb.r = clamp(rgb.r + min(top, bottom) * wear, 0.0, 1.0);
    }
    if placed && !strip && !BOX_PROJECTION && blend.flags.w == 2u {
        var cs = bitcast<vec2<f32>>(u.reserved.xy);
        if (blend.flags.z & 32u) != 0u { cs.y = -cs.y; }
        rgb = vec3<f32>(rotate_xy(rgb.xy, cs), rgb.z);
    }
    if u.flags.z != 0u { rgb = adjusted(rgb); }
    textureStore(output, id.xy, vec4<f32>(rgb, coverage));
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

// Height of a non-Normal height mode before the coverage mix.
fn height_op(below: f32, covered: f32, effective: f32, op: u32) -> f32 {
    // Undo the height-blend offset, then measure from the scaled mid level, so
    // a flat layer at 0.5 adds nothing.
    var shift = 0.0;
    if u.flags.x != 0u { shift = select(u.parameters.y, -u.parameters.y, u.flags.y != 0u); }
    let relative = effective - shift - 0.5 * u.parameters.w;
    switch op {
        case 4u: { return below + relative; }
        case 6u: { return below - relative; }
        case 7u: { return min(below, covered); }
        case 8u: { return max(below, covered); }
        default: { return covered; }
    }
}

// Rotate the layer normal d by the rotation that takes +Z onto the stack
// normal n. With k = z x n (|k| = sin, n.z = cos) the rotation is
//     r = d n.z + k x d + k (k . d) / (1 + n.z)
// so a flat layer normal (0, 0, 1) returns n unchanged.
fn combine_normal(n: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    if 1.0 + n.z <= 1e-4 { return n; }
    let k = vec3<f32>(-n.y, n.x, 0.0);
    return d * n.z + cross(k, d) + k * (dot(k, d) / (1.0 + n.z));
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
        if u.flags.x != 0u || u.flags.w == 1u { h = unplaced_frequency(p, h, flag(4u)); }
        let hw = height_weight(p, h, u);
        effective_layer_h = hw.x;
        weight *= hw.y;
    }
    if flag(1u) {
        weight *= textureLoad(mask, p, 0).r;
    }
    if flag(64u) { weight *= textureLoad(clipping_base, p, 0).r; }
    if flag(512u) { weight = u.parameters.x; }
    if u.flags.w == 4u {
        // Mix group channels in a common tangent frame for normal maps.
        var below = bitcast<vec3<f32>>(u.reserved.xyz);
        if flag(8u) { below = textureLoad(base, p, 0).rgb; }
        var above = textureLoad(layer, p, 0).rgb;
        if flag(16u) { below.y = -below.y; }
        if flag(32u) { above.y = -above.y; }
        if u.dimensions.w != 0u {
            let c = clamp(textureLoad(layer_height, p, 0).r, 0.0, 1.0);
            var own = below;
            if c > 1e-4 {
                let alone = clamp((above - below * (1.0 - c)) / c, vec3<f32>(0.0), vec3<f32>(1.0));
                own = clamp(blend_op(below, alone, u.dimensions.w), vec3<f32>(0.0), vec3<f32>(1.0));
            }
            above = mix(below, own, c);
        }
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
        if flag(2u) { weight *= textureLoad(layer, p, 0).r; }
        textureStore(output, p, vec4<f32>(weight, 0.0, 0.0, 1.0));
    } else if u.flags.w == 1u {
        let base_h = textureLoad(base_height, p, 0).r;
        let wrap = bitcast<f32>(u.reserved.x);
        let preserve = bitcast<f32>(u.reserved.y);
        var covered = effective_layer_h;
        if wrap != 0.0 { covered = mix(effective_layer_h, base_h, wrap); }
        let op = u.dimensions.w;
        var shaped = covered;
        if op != 0u { shaped = height_op(base_h, covered, effective_layer_h, op); }
        var h = mix(base_h, shaped, weight);
        // Add and Subtract already keep the underlying relief.
        if preserve != 0.0 && wrap != 1.0 && op != 4u && op != 6u {
            h += weight * (1.0 - wrap) * preserve * (base_h - lowpass(p));
        }
        textureStore(output, p, vec4<f32>(h, 0.0, 0.0, 1.0));
    } else {
        var below = vec3<f32>(1.0); // neutral AO
        if u.flags.w == 2u { below = vec3<f32>(0.0, 0.0, 1.0); }
        if flag(8u) { below = textureLoad(base, p, 0).rgb; }
        var above = bitcast<vec3<f32>>(u.reserved.xyz);
        if flag(2u) || flag(256u) { above = textureLoad(layer, p, 0).rgb; }
        if flag(16u) { below.y = -below.y; }
        if flag(32u) { above.y = -above.y; }
        let op = u.dimensions.w;
        var rgb: vec3<f32>;
        if op == 0u {
            rgb = mix(below, above, weight);
        } else if u.flags.w == 2u {
            rgb = mix(below, combine_normal(below, above), weight);
        } else {
            rgb = mix(below, clamp(blend_op(below, above, op), vec3<f32>(0.0), vec3<f32>(1.0)), weight);
        }
        if u.flags.w == 2u {
            // Normalized lerp in the OpenGL tangent frame. Opposing normals
            // at exactly half weight have no direction, so retain the lower one.
            rgb = select(below, normalize(rgb), dot(rgb,rgb) > 1e-12);
        }
        textureStore(output, p, vec4<f32>(rgb, 1.0));
    }
}
