struct Material {
    color_roughness: vec4<f32>,
    metal_normal: vec4<f32>, // z: displacement strength, w: displacement midlevel
    reserved0: vec4<f32>, // POM, boundary and single-plane rim width
    reserved1: vec4<f32>, // preview tiling
}

// All canonical maps share one boundary policy.
fn sample_level(map: texture_2d<f32>, uv: vec2<f32>, level: i32) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(map, level));
    let repeat = material.reserved0.z > 0.5;
    let coords = select(clamp(uv, vec2(0.0), vec2(1.0)), fract(uv), repeat);
    let p = coords * vec2<f32>(size) - 0.5;
    let lo = vec2<i32>(floor(p));
    let f = fract(p);
    let a = textureLoad(map,address(lo,size,repeat),level);
    let b = textureLoad(map,address(lo+vec2(1,0),size,repeat),level);
    let c = textureLoad(map,address(lo+vec2(0,1),size,repeat),level);
    let d = textureLoad(map,address(lo+vec2(1,1),size,repeat),level);
    return mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
}

fn vertex_height(uv: vec2<f32>) -> f32 {
    return surface_sample(height_map, tiled_uv(uv, tile_rotation(uv)), material.reserved0.z > 0.5).r;
}
