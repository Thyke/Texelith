struct Camera {
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
}

@group(0) @binding(0) var position: texture_2d<f32>;
@group(0) @binding(1) var normals: texture_2d<f32>;
@group(0) @binding(2) var tangents: texture_2d<f32>;
@group(0) @binding(3) var id_curvature: texture_2d<f32>;
@group(0) @binding(4) var seeds: texture_2d<u32>;
@group(0) @binding(5) var shadows: texture_depth_2d_array;
@group(0) @binding(6) var<storage, read> cameras: array<Camera>;
@group(0) @binding(7) var maps: texture_storage_2d_array<rgba16float, write>;

fn visibility(position: vec3<f32>, normal: vec3<f32>) -> f32 {
    let p = vec4(position * 2. - 1. + normal * 0.006, 1.);
    let n = vec2<i32>(textureDimensions(shadows));
    var total = 0.;
    var seen = 0.;
    for (var i = 0u; i < arrayLength(&cameras); i++) {
        let camera = cameras[i];
        let cosine = max(dot(normal, normalize(-camera.forward.xyz)), 0.);
        if cosine == 0. { continue; }
        let uv = vec2(dot(camera.right, p), -dot(camera.up, p)) * 0.5 + 0.5;
        let q = clamp(vec2<i32>(uv * vec2<f32>(n)), vec2(0), n - 1);
        let depth = textureLoad(shadows, q, i32(i), 0);
        seen += select(0., cosine, dot(camera.forward, p) <= depth + 0.0015);
        total += cosine;
    }
    return select(1., seen / max(total, 1e-6), total > 0.);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(maps)) { return; }
    let p = vec2<i32>(id.xy);
    let seed = textureLoad(seeds, p, 0).r;
    if seed == 0u { return; }
    let q = vec2<i32>(vec2<u32>((seed - 1u) & 65535u, (seed - 1u) >> 16u));
    let point = textureLoad(position, q, 0);
    let normal = textureLoad(normals, q, 0);
    let part = textureLoad(id_curvature, q, 0);
    textureStore(maps, p, 0, vec4(point.xyz, 1.));
    textureStore(maps, p, 1, vec4(normal.xyz, 1.));
    textureStore(maps, p, 2, textureLoad(tangents, q, 0));
    textureStore(maps, p, 3, vec4(max(part.w, 0.), max(-part.w, 0.), 0., 1.));
    textureStore(maps, p, 4, vec4(vec3(visibility(point.xyz, normal.xyz)), 1.));
    textureStore(maps, p, 5, vec4(part.xyz, 1.));
    let occupied = textureLoad(position, p, 0).w;
    textureStore(maps, p, 6, vec4(vec3(f32(occupied > 0.)), 1.));
    textureStore(maps, p, 7, vec4(normal.xyz, 1.));
    if occupied > 0. {
        textureStore(maps, p, 8, vec4(occupied, textureLoad(normals, p, 0).w, 0., 0.));
    }
}
