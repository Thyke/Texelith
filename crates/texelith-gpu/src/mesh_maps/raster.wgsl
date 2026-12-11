struct Triangle {
    position: array<vec4<f32>, 3>,
    normal: array<vec4<f32>, 3>,
    tangent: array<vec4<f32>, 3>,
    uv: array<vec4<f32>, 3>,
    id: vec4<f32>,
    curvature: vec4<f32>,
    vertex_curvature: vec4<f32>,
}

struct Camera {
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(1) var<uniform> camera: Camera;

struct UvVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) triangle: u32,
}

@vertex
fn uv_vertex(@builtin(vertex_index) index: u32) -> UvVertex {
    let triangle = index / 6u;
    let uv = triangles[triangle].uv;
    let size = camera.right.xy;
    let start = floor(min(min(uv[0].xy, uv[1].xy), uv[2].xy) * size) / size;
    let end = ceil(max(max(uv[0].xy, uv[1].xy), uv[2].xy) * size) / size;
    let corners = array(vec2(0., 0.), vec2(1., 0.), vec2(0., 1.),
                        vec2(0., 1.), vec2(1., 0.), vec2(1., 1.));
    let p = mix(start, end, corners[index % 6u]);
    return UvVertex(vec4(p * vec2(2., -2.) + vec2(-1., 1.), 0., 1.), triangle);
}

fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

fn interp(values: array<vec4<f32>, 3>, w: vec3<f32>) -> vec4<f32> {
    return values[0] * w.x + values[1] * w.y + values[2] * w.z;
}

struct UvPixel {
    @location(0) position: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) id_curvature: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn uv_fragment(vertex: UvVertex) -> UvPixel {
    let t = triangles[vertex.triangle];
    let a = t.uv[0].xy * camera.right.xy;
    let b = t.uv[1].xy * camera.right.xy;
    let c = t.uv[2].xy * camera.right.xy;
    let pixel = vertex.position.xy;
    let area = cross2(b - a, c - a);
    if abs(area) < 1e-10 { discard; }
    let sides = vec3(cross2(c - b, pixel - b), cross2(a - c, pixel - c), cross2(b - a, pixel - a));
    let weight = sides / area;
    let delta = (abs(vec3(c.x - b.x, a.x - c.x, b.x - a.x)) +
                 abs(vec3(c.y - b.y, a.y - c.y, b.y - a.y))) * (0.5 / abs(area));
    if any(weight < -delta) { discard; }
    let clamped = max(weight, vec3(0.));
    let w = clamped / dot(clamped, vec3(1.));
    let world_position = interp(t.position, w).xyz;
    let n = normalize(interp(t.normal, w).xyz);
    let tangent = interp(t.tangent, w);
    // Distances to welded geometric edges in units of mesh width.
    let distances = w * vec3(t.uv[0].z, t.uv[1].z, t.uv[2].z);
    let curvature = t.curvature.xyz * (vec3(1.) - smoothstep(vec3(0.), vec3(0.06), distances));
    // Welded corners bridge the end of a bend into adjacent triangles that
    // touch the edge at just one vertex.
    let corner_distances = vec3(
        distance(world_position, t.position[0].xyz),
        distance(world_position, t.position[1].xyz),
        distance(world_position, t.position[2].xyz));
    let corners = t.vertex_curvature.xyz *
        (vec3(1.) - smoothstep(vec3(0.), vec3(0.085), corner_distances));
    let soften = max(curvature, corners);
    let sharpen = min(curvature, corners);
    let convex = max(0., max(soften.x, max(soften.y, soften.z)));
    let concave = min(0., min(sharpen.x, min(sharpen.y, sharpen.z)));
    let signed_curvature = clamp(convex + concave, -1., 1.);
    let island = u32(t.uv[0].w);
    // Two exact 10-bit lanes fit the existing half-float attachments.
    return UvPixel(vec4(world_position * 0.5 + 0.5, f32((island & 1023u) + 1u)),
                   vec4(n, f32(island >> 10u)), vec4(normalize(tangent.xyz - n * dot(tangent.xyz, n)), sign(tangent.w)),
                   vec4(t.id.xyz, signed_curvature),
                   select(0.65, 0.25, all(weight >= vec3(0.))));
}

@vertex
fn depth_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let p = triangles[index / 3u].position[index % 3u];
    return vec4(dot(camera.right, p), dot(camera.up, p), dot(camera.forward, p), 1.);
}

@group(0) @binding(2) var<uniform> projection: array<vec4<f32>, 4>;

@vertex
fn projection_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let p = triangles[index / 3u].position[index % 3u];
    return vec4(dot(projection[0], p), dot(projection[1], p),
                dot(projection[2], p), dot(projection[3], p));
}
