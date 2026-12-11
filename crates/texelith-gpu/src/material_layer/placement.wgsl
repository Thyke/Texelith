// Shared by material placement and the Projection mask modifier.
fn rotate_xy(v: vec2<f32>, cs: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(cs.x * v.x - cs.y * v.y, cs.y * v.x + cs.x * v.y);
}

fn placed_uv(pixel: vec2<u32>) -> vec2<f32> {
    let uv = (vec2<f32>(pixel) + 0.5) / vec2<f32>(u.dimensions.xy);
    return rotate_xy(uv * u.parameters.xy, bitcast<vec2<f32>>(u.reserved.xy)) + u.parameters.zw;
}

fn address(p: vec2<i32>, n: vec2<i32>, repeat: bool) -> vec2<i32> {
    return select(clamp(p, vec2<i32>(0), n - 1), (p % n + n) % n, repeat);
}

fn sample_uv(tex: texture_2d<f32>, uv: vec2<f32>, repeat: bool) -> vec4<f32> {
    let n = vec2<i32>(textureDimensions(tex));
    let p = select(clamp(uv, vec2<f32>(0), vec2<f32>(1)), fract(uv), repeat) * vec2<f32>(n) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    return mix(
        mix(textureLoad(tex, address(i, n, repeat), 0),
            textureLoad(tex, address(i + vec2<i32>(1,0), n, repeat), 0), f.x),
        mix(textureLoad(tex, address(i + vec2<i32>(0,1), n, repeat), 0),
            textureLoad(tex, address(i + vec2<i32>(1,1), n, repeat), 0), f.x), f.y);
}
