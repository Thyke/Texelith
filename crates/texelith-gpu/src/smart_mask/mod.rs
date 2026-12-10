//! Source filtering, levels and breakup for a layer's procedural mask.
use crate::{NodeUniform, executor::common_layout};
use texelith_core::{Extent, MaskSource, MaterialNodeParams};

pub(crate) fn uniform(
    extent: Extent,
    source_extent: Extent,
    params: &MaterialNodeParams,
) -> NodeUniform {
    let MaterialNodeParams::SmartMask {
        source,
        detail,
        invert,
        low,
        high,
        breakup,
        noise_scale,
        seed,
    } = *params
    else {
        unreachable!("registered smart mask")
    };
    let mut uniform = NodeUniform::new(extent, source_extent);
    uniform.parameters = [low, high, breakup, (1.0 - detail) * 5.0];
    uniform.flags = [
        match source {
            MaskSource::Edges | MaskSource::Cavities | MaskSource::Height => 0,
            MaskSource::AmbientOcclusion => 1,
            MaskSource::Noise => 2,
        },
        u32::from(invert),
        noise_scale,
        seed,
    ];
    uniform
}

pub(crate) fn pipeline(device: &wgpu::Device) -> wgpu::ComputePipeline {
    let label = Some("smart mask");
    let common = common_layout(device, wgpu::TextureFormat::R32Float);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label,
        bind_group_layouts: &[Some(&common)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(include_str!("mask.wgsl").into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: Some(&layout),
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}
