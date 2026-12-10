use super::*;
use texelith_core::{MaterialNode, MaterialNodeParams, OutputPort};

#[derive(Default)]
pub(super) struct State;

impl State {
    pub(super) fn evict(&mut self) -> bool {
        false
    }
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(node.params, MaterialNodeParams::SolidSource { .. })
}

pub(super) fn scratch(
    _: &MaterialNode,
    _: Extent,
) -> std::result::Result<u64, crate::MaterialError> {
    Ok(0)
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    let MaterialNodeParams::SolidSource { values, .. } = context.node.params else {
        unreachable!("registered solid source")
    };
    paint_layer::current(runtime, context.work)?;
    let port = context.output.port;
    let format = if port == OutputPort::Albedo {
        wgpu::TextureFormat::Rgba16Float
    } else {
        wgpu::TextureFormat::R32Float
    };
    let leases = runtime.allocate(&[AllocationDesc::Texture {
        extent: context.extent,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC,
    }])?;
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("solid material source"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: leases[0].view(),
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(crate::solid_source::clear_value(values, port)),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases[0].clone())
}
