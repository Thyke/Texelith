// Final-map detail combine (F-6): the base's height-derived Normal or AO with
// the stack's blended detail channel.
struct NodeUniform {
    dimensions: vec4<u32>,
    parameters: vec4<f32>,
    flags: vec4<u32>, // base normal is DirectX, detail normal is DirectX
    reserved: vec4<u32>,
}
@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var output: texture_storage_2d<OUTPUT_FORMAT, write>;
@group(0) @binding(2) var<uniform> u: NodeUniform;
@group(1) @binding(0) var detail: texture_2d<f32>;

// Nearest texel of a detail map whose size may differ from the output.
fn detail_texel(p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(detail));
    let q = (p * size) / vec2<i32>(u.dimensions.xy);
    return textureLoad(detail, min(q, size - 1), 0);
}

// Reoriented normal mapping (Barré-Brisebois and Hill 2012) of unit tangent
// normals: the detail is rotated onto the base, so a neutral detail (0, 0, 1)
// returns the base. Both are canonicalized to OpenGL (+Y up) once and the
// result is stored in the base's convention.
@compute @workgroup_size(8, 8)
fn rnm(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    var n1 = textureLoad(base, p, 0).xyz;
    var n2 = detail_texel(p).xyz;
    if u.flags.x != 0u { n1.y = -n1.y; }
    if u.flags.y != 0u { n2.y = -n2.y; }
    let t = n1 + vec3<f32>(0.0, 0.0, 1.0);
    let d = n2 * vec3<f32>(-1.0, -1.0, 1.0);
    var r = normalize(t * dot(t, d) / max(t.z, 1e-6) - d);
    if u.flags.x != 0u { r.y = -r.y; }
    textureStore(output, p, vec4<f32>(r, 1.0));
}

@compute @workgroup_size(8, 8)
fn multiply(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= u.dimensions.xy) { return; }
    let p = vec2<i32>(id.xy);
    let ao = textureLoad(base, p, 0).r * detail_texel(p).r;
    textureStore(output, p, vec4<f32>(ao, 0.0, 0.0, 1.0));
}
