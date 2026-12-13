// Layer blend operations shared by the paint/decal and material layer
// composites. `a` is the stack value below, `b` the layer value, both linear.
// Tags follow `LayerBlend::tag` in texelith-core; 0 (Normal) returns `b`.
// Callers clamp the result to the channel's valid range and then apply the
// coverage weight: out = mix(a, blend_op(a, b, tag), w).
fn blend_op(a: vec3<f32>, b: vec3<f32>, tag: u32) -> vec3<f32> {
    switch tag {
        case 1u: { return a * b; }
        case 2u: { return 1.0 - (1.0 - a) * (1.0 - b); }
        case 3u: {
            let low = 2.0 * a * b;
            let high = 1.0 - 2.0 * (1.0 - a) * (1.0 - b);
            return select(high, low, a < vec3<f32>(0.5));
        }
        case 4u: { return a + b; }
        // Soft light: a smooth curve that darkens below a 0.5 layer value and
        // lightens above it, without Overlay's crease at a = 0.5.
        case 5u: { return a * a * (1.0 - 2.0 * b) + 2.0 * a * b; }
        case 6u: { return a - b; }
        case 7u: { return min(a, b); }
        case 8u: { return max(a, b); }
        default: { return b; }
    }
}
