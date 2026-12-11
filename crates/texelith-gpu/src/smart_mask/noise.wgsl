fn lattice_value(cell: vec2<u32>, period: u32, octave: u32, seed: u32) -> f32 {
    let wrapped = cell % vec2<u32>(period);
    var hash = seed ^ (wrapped.x * 0x9e3779b9u) ^ (wrapped.y * 0x85ebca6bu)
        ^ (octave * 0xc2b2ae35u);
    hash = (hash ^ (hash >> 16u)) * 0x7feb352du;
    hash = (hash ^ (hash >> 15u)) * 0x846ca68bu;
    hash ^= hash >> 16u;
    return f32(hash >> 8u) / 16777215.0;
}

fn value_noise(uv: vec2<f32>, period: u32, octave: u32, seed: u32) -> f32 {
    let p = uv * f32(period);
    let cell = vec2<u32>(floor(p));
    let f = fract(p);
    let fade = f * f * (3.0 - 2.0 * f);
    let top = mix(lattice_value(cell, period, octave, seed),
        lattice_value(cell + vec2<u32>(1u, 0u), period, octave, seed), fade.x);
    let bottom = mix(lattice_value(cell + vec2<u32>(0u, 1u), period, octave, seed),
        lattice_value(cell + vec2<u32>(1u, 1u), period, octave, seed), fade.x);
    return mix(top, bottom, fade.y);
}

fn tile_noise(uv: vec2<f32>, scale: u32, seed: u32) -> f32 {
    var period = scale;
    var amplitude = 1.0;
    var value = 0.0;
    for (var octave = 0u; octave < 3u; octave++) {
        value += amplitude * value_noise(uv, period, octave, seed);
        period *= 2u;
        amplitude *= 0.5;
    }
    return value / 1.75;
}

fn gradient(cell: vec2<u32>, period: u32, octave: u32, seed: u32) -> vec2<f32> {
    let gradients = array<vec2<f32>, 8>(
        vec2<f32>(1,0), vec2<f32>(0,1), vec2<f32>(-1,0), vec2<f32>(0,-1),
        vec2<f32>(0.7071,0.7071), vec2<f32>(-0.7071,0.7071),
        vec2<f32>(0.7071,-0.7071), vec2<f32>(-0.7071,-0.7071));
    return gradients[min(7u, u32(lattice_value(cell, period, octave, seed) * 8.0))];
}

fn perlin(p: vec2<f32>, period: u32, octave: u32, seed: u32) -> f32 {
    let cell = vec2<u32>(floor(p));
    let f = fract(p);
    let w = f*f*f*(f*(f*6.0-15.0)+10.0);
    let a = dot(gradient(cell, period, octave, seed), f);
    let b = dot(gradient(cell + vec2<u32>(1,0), period, octave, seed), f - vec2<f32>(1,0));
    let c = dot(gradient(cell + vec2<u32>(0,1), period, octave, seed), f - vec2<f32>(0,1));
    let d = dot(gradient(cell + vec2<u32>(1,1), period, octave, seed), f - vec2<f32>(1,1));
    return 0.5 + 0.5 * mix(mix(a,b,w.x), mix(c,d,w.x), w.y);
}

fn worley(p: vec2<f32>, period: u32, octave: u32, seed: u32) -> f32 {
    let origin = vec2<i32>(floor(p));
    let size = vec2<i32>(i32(period));
    var nearest = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2<i32>(x,y);
            let cell = vec2<u32>((origin + offset + size) % size);
            let jitter = vec2<f32>(lattice_value(cell, period, octave * 2u, seed),
                lattice_value(cell, period, octave * 2u + 1u, seed));
            let delta = vec2<f32>(offset) + 0.15 + 0.7 * jitter - fract(p);
            nearest = min(nearest, dot(delta, delta));
        }
    }
    return sqrt(nearest);
}

fn stack_noise(uv: vec2<f32>, kind: u32, scale: u32, octaves: u32, seed: u32) -> f32 {
    if kind == 0u && octaves == 3u { return tile_noise(uv, scale, seed); }
    var period = scale;
    var amplitude = 1.0;
    var sum = 0.0;
    var weight = 0.0;
    for (var octave = 0u; octave < octaves; octave++) {
        var n: f32;
        switch kind {
            case 1u: { n = perlin(uv * f32(period), period, octave, seed); }
            case 2u: { n = worley(uv * f32(period), period, octave, seed); }
            default: { n = value_noise(uv, period, octave, seed); }
        }
        sum += amplitude * n;
        weight += amplitude;
        amplitude *= 0.5;
        period *= 2u;
    }
    return sum / weight;
}
