@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var display: texture_storage_2d<rgba8unorm, write>;
struct Scene {
    camera: vec4<f32>, focus: vec4<f32>, light: vec4<f32>, environment: vec4<f32>,
    options: vec4<f32>, background: vec4<f32>,
    // x: tone mapping mode, y: display exposure (stops), z: validation overlay.
    display: vec4<f32>,
}
@group(0) @binding(2) var<uniform> scene: Scene;
// The curves live in viewport_shared/tone.wgsl, prepended to this source.
// x is bounded by finite Rgba16Float storage.
fn tone_map(x: vec3<f32>) -> vec3<f32> {
    return display_tone(display_exposed(x, scene.display.y), scene.display.x);
}
fn encode_srgb(linear: vec3<f32>) -> vec3<f32> {
    let v=clamp(linear,vec3(0.0),vec3(1.0));
    return select(1.055*pow(v,vec3(1.0/2.4))-0.055,12.92*v,v<=vec3(0.0031308));
}
fn color_at(pixel: vec2<i32>, size: vec2<i32>) -> vec3<f32> {
    let p = clamp(pixel, vec2<i32>(0), size - 1);
    let value = textureLoad(hdr, p, 0);
    if value.a > 0.9 { return encode_srgb(tone_map(value.rgb)); }
    if value.a > 0.5 { return encode_srgb(value.rgb); }
    let ground_visibility = 1.0 + min(value.a, 0.0);
    if scene.environment.z > 0.5 { return encode_srgb(value.rgb * ground_visibility); }
    let t = f32(p.y) / f32(max(size.y - 1, 1));
    let gradient = mix(vec3(0.055, 0.064, 0.083), vec3(0.012, 0.014, 0.02), t);
    return encode_srgb(select(scene.background.rgb, gradient, scene.options.y > 0.5) * ground_visibility);
}

fn luma(color: vec3<f32>) -> f32 {
    return dot(color, vec3(0.299, 0.587, 0.114));
}

fn antialias(p: vec2<i32>, size: vec2<i32>, center: vec3<f32>) -> vec3<f32> {
    let x = vec2<i32>(1, 0);
    let y = vec2<i32>(0, 1);
    let left = color_at(p - x, size);
    let right = color_at(p + x, size);
    let top = color_at(p - y, size);
    let bottom = color_at(p + y, size);
    let sides = vec4(luma(left), luma(right), luma(top), luma(bottom));
    let middle = luma(center);
    let hi = max(middle, max(max(sides.x, sides.y), max(sides.z, sides.w)));
    let lo = min(middle, min(min(sides.x, sides.y), min(sides.z, sides.w)));
    if hi - lo < max(0.06, hi * 0.16) { return center; }
    let horizontal_edge = abs(sides.z + sides.w - 2.0 * middle);
    let vertical_edge = abs(sides.x + sides.y - 2.0 * middle);
    return mix(center, select((left + right) * 0.5, (top + bottom) * 0.5,
        horizontal_edge > vertical_edge), 0.35);
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(display));
    let p = vec2<i32>(id.xy);
    if any(p >= size) { return; }
    var color = color_at(p, size);
    if scene.background.w > 0.5 { color = antialias(p, size, color); }
    textureStore(display, p, vec4(color, 1.0));
}
