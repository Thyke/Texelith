struct Material {
    color_roughness: vec4<f32>,
    metal_normal: vec4<f32>, // z: displacement strength, w: displacement midlevel
    reserved0: vec4<f32>, // POM scale, POM midlevel or geometry UV spacing, boundary, rim width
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
    let top = a + (b - a) * f.x;
    let bottom = c + (d - c) * f.x;
    return top + (bottom - top) * f.y;
}

fn displacement_mip() -> i32 {
    let size = textureDimensions(height_map);
    let tiles = max(material.reserved1.x, 1.0);
    // Area-average a footprint at least two mesh steps wide before sampling
    // at the vertices. Round up so sub-vertex frequencies cannot pick the mip.
    let footprint = 2.0 * material.reserved0.y * tiles * f32(max(size.x, size.y));
    return i32(clamp(ceil(log2(max(footprint, 1.0))), 0.0, f32(textureNumLevels(height_map) - 1u)));
}

fn vertex_height(uv: vec2<f32>, level: i32) -> f32 {
    return sample_level(height_map, tiled_uv(uv, tile_rotation(uv)), level).r;
}
