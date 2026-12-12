struct Params {
    clip: array<vec4<f32>, 4>,
    eye: vec4<f32>,
    brush: vec4<f32>,
    flags: vec4<u32>,
    bounds: vec4<f32>,
    dynamics: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var positions: texture_2d<f32>;
@group(0) @binding(2) var normals: texture_2d<f32>;
@group(0) @binding(3) var islands: texture_2d<f32>;
@group(0) @binding(4) var depths: texture_depth_2d;
@group(0) @binding(5) var<storage, read_write> pixels: array<vec2<f32>>;
@group(0) @binding(6) var<storage, read> stamps: array<Segment>;

fn occupied(p: vec2<i32>) -> bool {
    if u.flags.w != 0u { return textureLoad(positions, p, 0).w > 0.; }
    return textureLoad(islands, p, 0).x > 0.;
}

fn opacity_at(p: vec2<i32>) -> f32 {
    if u.flags.z != 0u {
        var id = textureLoad(islands, p, 0).xy;
        if u.flags.w != 0u {
            id = vec2(textureLoad(positions, p, 0).w, textureLoad(normals, p, 0).w);
        }
        if id.x == 0. { return 0.; }
        let island = u32(id.x - 1.) + (u32(id.y) << 10u);
        return f32(island == u.flags.z);
    }
    var source = p;
    if !occupied(p) {
        // Supply the UV island's nearest edge texel to the bilinear sampler.
        // This one-texel guard is independent of authored mesh-map padding.
        let neighbors = array(vec2(0, -1), vec2(-1, 0), vec2(1, 0), vec2(0, 1),
                              vec2(-1, -1), vec2(1, -1), vec2(-1, 1), vec2(1, 1));
        let limit = vec2<i32>(textureDimensions(positions));
        var found = false;
        for (var i = 0u; i < 8u; i++) {
            let q = p + neighbors[i];
            if all(q >= vec2(0)) && all(q < limit) && occupied(q) {
                source = q;
                found = true;
                break;
            }
        }
        if !found { return 0.; }
    }

    let position = textureLoad(positions, source, 0);
    let point = position.xyz * 2. - 1.;
    let object = vec4(point, 1.);
    let clip = vec4(dot(u.clip[0], object), dot(u.clip[1], object),
                    dot(u.clip[2], object), dot(u.clip[3], object));
    if clip.w <= 0. || clip.z < 0. || clip.z > clip.w { return 0.; }
    let ndc = clip.xy / clip.w;
    let uv = ndc * vec2(0.5, -0.5) + 0.5;
    let size = vec2<f32>(textureDimensions(depths));
    let screen = uv * size;
    if any(uv < vec2(0.)) || any(uv >= vec2(1.)) ||
        any(screen < u.bounds.xy) || any(screen > u.bounds.zw) { return 0.; }
    let depth = textureLoad(depths, vec2<i32>(screen), 0);
    if depth == 1. || clip.z / clip.w > depth + 0.000025 { return 0.; }

    var alpha = 0.;
    var facing = 1.0;
    if u.eye.w != 0. {
        let normal = textureLoad(normals, source, 0);
        facing = max(dot(normalize(normal.xyz), normalize(u.eye.xyz - point)), 0.);
    }
    for (var i = 0u; i < u.flags.x; i++) {
        let stamp = stamps[i];
        if u.dynamics.x != 0.0 {
            let weight = facing * dab_weight(screen, stamp, u32(u.dynamics.y), u.brush.y, u.dynamics.zw);
            alpha += (1.0 - alpha) * weight;
            if alpha >= 1. { break; }
            continue;
        }
        let a = stamp.a;
        let b = stamp.b;
        let delta = b.xy - a.xy;
        let length_sq = dot(delta, delta);
        var t = 0.;
        if length_sq > 0. { t = clamp(dot(screen - a.xy, delta) / length_sq, 0., 1.); }
        let d = distance(screen, mix(a.xy, b.xy, t));
        if d >= u.brush.x { continue; }
        var falloff = 1.;
        if u.brush.y < 1. { falloff = 1. - smoothstep(u.brush.x * u.brush.y, u.brush.x, d); }
        let pressure = select(max(a.z, b.z), mix(a.z, b.z, t), length_sq > 0.);
        alpha = max(alpha, pressure * falloff);
        if alpha >= 1. { break; }
    }
    return select(alpha * facing, alpha, u.dynamics.x != 0.0);
}

@compute @workgroup_size(8, 8)
fn paint(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(positions);
    if any(id.xy >= size) { return; }
    let index = id.y * size.x + id.x;
    let before = pixels[index];
    let coverage = opacity_at(vec2<i32>(id.xy));
    let alpha = select(max(before.y, coverage), before.y + (1.0 - before.y) * coverage,
                      u.dynamics.x != 0.0);
    if u.flags.y == 0u {
        pixels[index] = vec2(before.x, alpha);
        return;
    }
    let amount = alpha * u.brush.z;
    var value = before.x;
    if u.flags.y == 1u { value += amount; }
    else if u.flags.y == 2u { value -= amount; }
    else { value += (1. - value) * amount; }
    pixels[index] = vec2(clamp(value, 0., 1.), 0.);
}
