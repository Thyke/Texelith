//! Blend surface and detail channels using the same height comparison and mask.
use crate::executor::common_layout;

pub(crate) fn placement_uniform(
    extent: texelith_core::Extent,
    placement: texelith_core::Placement,
) -> crate::NodeUniform {
    let mut u = crate::NodeUniform::new(extent, extent);
    let freeform = placement.mode == texelith_core::PlacementMode::Freeform;
    let offset = if freeform {
        placement.offset
    } else {
        placement.offset.map(|v| v.rem_euclid(1.0))
    };
    u.parameters = [placement.scale[0], placement.scale[1], offset[0], offset[1]];
    let (mut sin, mut cos) = placement.rotation.to_radians().sin_cos();
    if placement.rotation % 90.0 == 0.0 {
        sin = sin.round();
        cos = cos.round();
    }
    u.reserved = [cos.to_bits(), sin.to_bits(), 0, 0];
    u.flags[1] = u32::from(freeform);
    u
}

pub(crate) fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
) -> wgpu::ComputePipeline {
    pipeline_with_projection(device, format, false)
}

pub(crate) fn pipeline_with_projection(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    box_projection: bool,
) -> wgpu::ComputePipeline {
    let label = Some("material layer blend");
    let storage = match format {
        wgpu::TextureFormat::Rgba16Float => "rgba16float",
        wgpu::TextureFormat::Rgba32Float => "rgba32float",
        wgpu::TextureFormat::R32Float => "r32float",
        _ => unreachable!("material layer storage format"),
    };
    let common = common_layout(device, format);
    let mut entries: Vec<_> = (0..5)
        .map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        })
        .collect();
    if format == wgpu::TextureFormat::Rgba32Float {
        entries.extend([5, 6, 7].map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }));
    }
    if box_projection {
        entries.extend(
            (8..11)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    ..entries[0]
                })
                .collect::<Vec<_>>(),
        );
    }
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 11,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    });
    let extra = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label,
        entries: &entries,
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label,
        bind_group_layouts: &[Some(&common), Some(&extra)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(
            (concat!(
                include_str!("placement.wgsl"),
                include_str!("../smart_mask/noise.wgsl"),
                include_str!("../layer_blend_ops.wgsl"),
                include_str!("blend.wgsl")
            )
            .to_owned()
                + if box_projection {
                    include_str!("box.wgsl")
                } else {
                    include_str!("uv.wgsl")
                })
            .replace("OUTPUT_FORMAT", storage)
            .replace(
                "BOX_PROJECTION",
                if box_projection { "true" } else { "false" },
            )
            .into(),
        ),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: Some(&layout),
        module: &module,
        entry_point: Some(if format == wgpu::TextureFormat::Rgba32Float {
            "place"
        } else {
            "main"
        }),
        compilation_options: Default::default(),
        cache: None,
    })
}
