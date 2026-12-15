// Display curves shared by the PBR display pass and the environment sky. The
// CPU reference is pbr::ToneMapping::apply. Mode 0 (Standard) is the original
// rational fit and must stay bit-identical to earlier frames.
fn tone_standard(x: vec3<f32>) -> vec3<f32> {
    return clamp(x*(2.51*x+0.03)/(x*(2.43*x+0.59)+0.14),vec3(0.0),vec3(1.0));
}

// The common fitted ACES curve: linear sRGB to the ACES working space (with
// the reference saturation step), a rational fit of the reference tone scale,
// and back. The x2 gain is pbr::ACES_EXPOSURE_GAIN: it puts mid grey where
// Standard puts it.
fn tone_aces(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3(0.0), vec3(65504.0)) * 2.0;
    let v = vec3(dot(vec3(0.59719, 0.35458, 0.04823), x),
                 dot(vec3(0.07600, 0.90834, 0.01566), x),
                 dot(vec3(0.02840, 0.13383, 0.83777), x));
    let t = (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.432951) + 0.238081);
    let o = vec3(dot(vec3(1.60475, -0.53108, -0.07367), t),
                 dot(vec3(-0.10208, 1.10813, -0.00605), t),
                 dot(vec3(-0.00327, -0.07276, 1.07602), t));
    return clamp(o, vec3(0.0), vec3(1.0));
}

// x (x + b) / (x^2 + c x + d), written in 1/x form above 1 so huge values stay finite.
fn neutral_curve(x: f32) -> f32 {
    if x > 1.0 {
        return (1.0 + 0.0192 / x) / (1.0 + 0.21 / x + 0.0641 / (x * x));
    }
    return x * (x + 0.0192) / (x * (x + 0.21) + 0.0641);
}

// The brightest channel goes through the curve and all channels scale by the
// same ratio, so hue survives. Near white the colour eases towards grey of
// the same value, which also keeps the hue.
fn tone_neutral(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3(0.0), vec3(65504.0));
    let peak = max(x.r, max(x.g, x.b));
    if peak <= 0.0 { return vec3(0.0); }
    let mapped = neutral_curve(peak);
    let scaled = x * (mapped / peak);
    let t = clamp((mapped - 0.8) / 0.2, 0.0, 1.0);
    return clamp(scaled + (vec3(mapped) - scaled) * (t * t * 0.5), vec3(0.0), vec3(1.0));
}

fn display_tone(x: vec3<f32>, mode: f32) -> vec3<f32> {
    if mode > 1.5 { return tone_neutral(x); }
    if mode > 0.5 { return tone_aces(x); }
    return tone_standard(x);
}

// Display exposure in stops, applied to linear radiance before the curve.
// Zero leaves the value untouched, so Standard frames stay bit-identical.
fn display_exposed(x: vec3<f32>, stops: f32) -> vec3<f32> {
    if stops == 0.0 { return x; }
    return min(x * exp2(stops), vec3(65504.0));
}
