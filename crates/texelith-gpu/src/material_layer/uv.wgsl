struct ProjectionCoords {
    uv: vec2<f32>,
    valid: bool,
}

fn projection_coords(id: vec2<u32>, uv: vec2<f32>) -> ProjectionCoords {
    return ProjectionCoords(uv, true);
}

fn offset_projection(p: ProjectionCoords, offset: vec2<f32>) -> ProjectionCoords {
    return ProjectionCoords(p.uv + offset, p.valid);
}

fn sample_projected(tex: texture_2d<f32>, p: ProjectionCoords, repeat: bool, kind: u32, normal: bool) -> vec4<f32> {
    return sample_sheet(tex, p.uv, repeat, kind);
}

fn projected_noise(p: ProjectionCoords) -> f32 {
    let uv = select(fract(p.uv), vec2<f32>(fract(p.uv.x), clamp(p.uv.y, 0.0, 1.0)), u.flags.y == 2u);
    return stack_noise(uv, source.flags.y, source.flags.z, source.dimensions.z, source.flags.w);
}
