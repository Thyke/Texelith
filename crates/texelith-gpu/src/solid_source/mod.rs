use texelith_core::{OutputPort, SolidValues};

pub(crate) fn clear_value(values: SolidValues, port: OutputPort) -> wgpu::Color {
    let [r, g, b] = match port {
        OutputPort::Albedo => values.albedo,
        OutputPort::Height => [values.height; 3],
        OutputPort::Roughness => [values.roughness; 3],
        OutputPort::Metallic => [values.metallic; 3],
        _ => unreachable!("validated solid output"),
    };
    wgpu::Color {
        r: r.into(),
        g: g.into(),
        b: b.into(),
        a: 1.0,
    }
}
