@group(1) @binding(8) var mesh_position: texture_2d<f32>;
@group(1) @binding(9) var mesh_normal: texture_2d<f32>;
@group(1) @binding(10) var mesh_tangent: texture_2d<f32>;

struct ProjectionCoords {
    uy: array<vec2<f32>, 3>,
    weights: vec3<f32>,
    signs: vec3<f32>,
    to_object: mat3x3<f32>,
    normal: vec3<f32>,
    tangent: vec4<f32>,
    valid: bool,
}

fn projection_coords(id: vec2<u32>, uv: vec2<f32>) -> ProjectionCoords {
    let size = vec2<f32>(textureDimensions(mesh_position));
    let p = vec2<i32>((vec2<f32>(id) + 0.5) / vec2<f32>(u.dimensions.xy) * size);
    let point = textureLoad(mesh_position, p, 0);
    let n = textureLoad(mesh_normal, p, 0).xyz;
    let tangent = textureLoad(mesh_tangent, p, 0);
    let angles = vec3(u.parameters.zw, bitcast<f32>(u.reserved.x));
    let c = cos(angles);
    let s = sin(angles);
    let rx = mat3x3(vec3(1., 0., 0.), vec3(0., c.x, s.x), vec3(0., -s.x, c.x));
    let ry = mat3x3(vec3(c.y, 0., -s.y), vec3(0., 1., 0.), vec3(s.y, 0., c.y));
    let rz = mat3x3(vec3(c.z, s.z, 0.), vec3(-s.z, c.z, 0.), vec3(0., 0., 1.));
    let axes = rz * ry * rx;
    let q = axes * (point.xyz - 0.5) * u.parameters.x;
    let direction = axes * n;
    let a = abs(direction);
    let signs = select(vec3(-1.), vec3(1.), direction >= vec3(0.));
    let max_weight = max(a.x, max(a.y, a.z));
    // Softness 0 is the hard box: the dominant axis alone (ties prefer X, then Y).
    var weights = select(vec3(0., 0., 1.), vec3(0., 1., 0.), a.y >= a.z);
    if a.x >= a.y && a.x >= a.z { weights = vec3(1., 0., 0.); }
    if u.parameters.y > 0. {
        // Triplanar: |n| raised to k = 1 / softness, normalised to sum to one.
        // Dividing by the largest component first keeps pow() finite for any k;
        // as softness falls to 0, k grows and the weights meet the hard box.
        let ratio = clamp(a / max(max_weight, 1e-6), vec3(1e-6), vec3(1.));
        let w = pow(ratio, vec3(1. / u.parameters.y));
        weights = w / max(dot(w, vec3(1.)), 1e-6);
    }
    return ProjectionCoords(
        array(vec2(-signs.x * q.z, -q.y) + 0.5,
              vec2(q.x, signs.y * q.z) + 0.5,
              vec2(signs.z * q.x, -q.y) + 0.5),
        weights, signs, transpose(axes), n, tangent, point.w > 0.);
}

// Colour, height and roughness blend linearly by the triplanar weights. A
// normal map is not averaged: each axis turns its tangent-space sample into a
// slope along that projection's own U and V axes in object space, the weighted
// slopes are summed, and the sum is expressed in the mesh tangent frame. A flat
// sample has zero slope on every axis, so it stays exactly flat.
fn sample_projected(tex: texture_2d<f32>, p: ProjectionCoords, repeat: bool, kind: u32, normal: bool) -> vec4<f32> {
    var sample = vec4(0.);
    var slope = vec3(0.);
    let u_axes = array(vec3(0., 0., -p.signs.x), vec3(1., 0., 0.), vec3(p.signs.z, 0., 0.));
    let v_axes = array(vec3(0., -1., 0.), vec3(0., 0., p.signs.y), vec3(0., -1., 0.));
    let normal_y = select(1., -1., (blend.flags.z & 32u) != 0u);
    for (var i = 0u; i < 3u; i++) {
        if p.weights[i] <= 0. { continue; }
        let value = sample_sheet(tex, p.uy[i], true, kind);
        sample += value * p.weights[i];
        if normal {
            slope += (u_axes[i] * value.x + v_axes[i] * (normal_y * value.y))
                    * (p.weights[i] / max(value.z, 0.05));
        }
    }
    if !normal { return sample; }
    let n = normalize(p.normal);
    let t = normalize(p.tangent.xyz - n * dot(n, p.tangent.xyz));
    let b = cross(n, t) * p.tangent.w;
    let object_slope = p.to_object * slope;
    let reoriented = normalize(vec3(dot(object_slope, t), dot(object_slope, b), 1.));
    return vec4(reoriented, 1.);
}

fn offset_projection(p: ProjectionCoords, offset: vec2<f32>) -> ProjectionCoords {
    var shifted = p;
    for (var i = 0u; i < 3u; i++) {
        shifted.uy[i] += offset;
    }
    return shifted;
}

fn projected_noise(p: ProjectionCoords) -> f32 {
    var noise = 0.;
    for (var i = 0u; i < 3u; i++) {
        if p.weights[i] <= 0. { continue; }
        noise += p.weights[i] * stack_noise(fract(p.uy[i]), source.flags.y, source.flags.z, source.dimensions.z, source.flags.w);
    }
    return noise;
}
