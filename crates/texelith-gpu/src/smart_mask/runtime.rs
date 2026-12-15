use super::*;
use crate::{MaterialError, smart_mask as kernel};
use texelith_core::{
    MaskComponent, MaskKernel, MaterialNode, MaterialNodeParams, NormalConvention,
};

#[derive(Default)]
pub(super) struct State([Option<wgpu::ComputePipeline>; 2]);

impl State {
    pub(super) fn evict(&mut self) -> bool {
        false
    }
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(
        node.params,
        MaterialNodeParams::SmartMask { .. } | MaterialNodeParams::MaskStage { .. }
    )
}

pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    if matches!(
        node.params,
        MaterialNodeParams::MaskStage {
            kernel: MaskKernel::Normalize,
            ..
        }
    ) {
        return Ok(crate::PreparedMinMaxRemap::scratch_bytes(extent));
    }
    // Uniform, staging, and a dummy scalar texel for the zero-input noise source.
    Ok(2 * kernel::UNIFORM_BYTES + 4 * u64::from(node.inputs.is_empty()))
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    paint_layer::current(runtime, context.work)?;
    if matches!(
        context.node.params,
        MaterialNodeParams::MaskStage {
            kernel: MaskKernel::Normalize,
            ..
        }
    ) {
        return runtime.normalize_scalar(context.work, context.input(), context.extent);
    }
    let expanded = matches!(context.node.params, MaterialNodeParams::MaskStage { .. });
    let extent = context.extent;
    let format = wgpu::TextureFormat::R32Float;
    let mut allocations = vec![
        texture_desc(extent, format),
        AllocationDesc::Buffer {
            bytes: kernel::UNIFORM_BYTES,
        },
        AllocationDesc::Staging {
            bytes: kernel::UNIFORM_BYTES,
        },
    ];
    let noise = context.node.inputs.is_empty();
    let mesh_input = if let MaterialNodeParams::MaskStage {
        kernel: MaskKernel::Mesh { ref source, maps },
        ..
    } = context.node.params
    {
        use crate::mesh_maps::MeshMap;
        let map = match source {
            MaskComponent::MeshCurvature { .. } => MeshMap::Curvature,
            MaskComponent::MeshAo => MeshMap::Ao,
            MaskComponent::MeshNormalDirection { .. } => MeshMap::Normal,
            MaskComponent::MeshPositionGradient { .. } | MaskComponent::MeshNoise { .. } => {
                MeshMap::Position
            }
            MaskComponent::MeshId { .. } => MeshMap::Id,
            _ => unreachable!("validated mesh mask"),
        };
        Some(
            runtime
                .model_maps
                .get(maps)
                .ok_or_else(|| crate::GpuError("Mesh maps are not ready".into()))?
                .view(map),
        )
    } else {
        None
    };
    if noise {
        allocations.push(texture_desc(Extent::new(1, 1)?, format));
    }
    let mut leases = runtime.allocate(&allocations)?;
    let mut uniform = kernel::uniform(extent, context.source_extent, &context.node.params);
    if let MaterialNodeParams::MaskStage {
        kernel: MaskKernel::Generate(MaskComponent::TextureMap { ref image, .. }),
        ..
    } = context.node.params
    {
        let upload = runtime
            .sources
            .iter()
            .find(|(s, _, _)| *s == image.source)
            .ok_or_else(|| crate::GpuError("mask image is not installed".into()))?
            .1
            .clone();
        uniform.node.reserved[0] =
            u32::from(upload.texture().format() == wgpu::TextureFormat::R32Float);
        leases.push(upload);
    } else if !noise {
        leases.push(context.input());
    }
    if let MaterialNodeParams::MaskStage {
        kernel: MaskKernel::Generate(MaskComponent::NormalDirection { .. }),
        ..
    } = context.node.params
        && let Some(edge) = context.node.inputs.first()
    {
        let graph = &context
            .work
            .material
            .as_ref()
            .expect("material work")
            .snapshot
            .graph;
        uniform.node.flags[1] = 1;
        uniform.node.flags[2] = u32::from(
            graph.output_normal_convention(edge.source)? == Some(NormalConvention::DirectX),
        );
    }
    let pipeline = runtime.nodes.smart_mask.0[usize::from(expanded)]
        .get_or_insert_with(|| kernel::pipeline(&runtime.device, expanded));
    let field = context.input_at(texelith_core::InputPort::MaskField);
    if let Some(field) = field {
        leases.push(field);
    }
    let field_group = expanded.then(|| {
        runtime
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mask component field"),
                layout: &pipeline.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        leases.last().expect("mask input").view(),
                    ),
                }],
            })
    });
    let common = runtime
        .device
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("smart mask common"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        mesh_input.as_ref().unwrap_or(leases[3].view()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(leases[0].view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: leases[1].buffer().as_entire_binding(),
                },
            ],
        });
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &common, &[]);
        if let Some(group) = &field_group {
            pass.set_bind_group(1, group, &[]);
        }
        pass.dispatch_workgroups(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
    }
    paint_layer::current(runtime, context.work)?;
    runtime
        .queue
        .write_buffer(leases[1].buffer(), 0, bytemuck::bytes_of(&uniform));
    let (_, done, _) = runtime.submit(encoder, &leases)?;
    runtime.shared.lock().unwrap().compute_submissions += 1;
    runtime.wait(&done)?;
    paint_layer::current(runtime, context.work)?;
    Ok(leases.remove(0))
}
