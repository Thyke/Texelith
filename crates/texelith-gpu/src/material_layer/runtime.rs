use super::*;
use crate::{MaterialError, NodeUniform, paint_layer::Blend};
use texelith_core::{InputPort, MaterialNode, MaterialNodeParams, OutputPort};

#[derive(Default)]
pub(super) struct State {
    color: Option<wgpu::ComputePipeline>,
    scalar: Option<wgpu::ComputePipeline>,
}

impl State {
    pub(super) fn evict(&mut self) -> bool {
        false
    }
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(node.params, MaterialNodeParams::MaterialLayer { .. })
}

pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    let MaterialNodeParams::MaterialLayer {
        visible,
        opacity,
        extent: tile,
        ..
    } = node.params
    else {
        unreachable!("registered material layer")
    };
    if !visible || opacity == 0.0 {
        return Ok(0);
    }
    // A directly connected base ColorSource can still be native-size in a proxy request.
    let base_proxy = if extent != tile {
        crate::material::map_bytes(MapKind::Albedo, extent)
    } else {
        0
    };
    base_proxy.checked_add(128).ok_or(MaterialError::Overflow)
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    let MaterialNodeParams::MaterialLayer {
        opacity,
        height_blend,
        offset,
        softness,
        cover_from_above,
        height_scale,
        ..
    } = context.node.params
    else {
        unreachable!("registered material layer")
    };
    paint_layer::current(runtime, context.work)?;
    let port = context.output.port;
    // Detail channels (F-6) pass through: their keys alias below.
    let input = port.stack_input().expect("validated stack channel");
    let edge = context
        .node
        .inputs
        .iter()
        .find(|edge| edge.port == input)
        .expect("validated stack input");
    let mut base = context.input_at(input).expect("live stack channel");
    if context.plan.keys[&context.output.into()] == context.plan.keys[&edge.source.into()] {
        return Ok(base);
    }

    let extent = context.extent;
    if port == OutputPort::Albedo
        && (base.texture().width(), base.texture().height()) != (extent.width, extent.height)
    {
        base = runtime.compare_color_proxy(context.work, base, extent)?;
    }
    let inputs = [
        InputPort::LayerChannel(port),
        InputPort::Height,
        InputPort::LayerChannel(OutputPort::Height),
    ]
    .map(|port| context.input_at(port).expect("live material layer input"));
    let mask = context.input_at(InputPort::Mask);
    let format = base.texture().format();
    let mut leases = runtime.allocate(&[
        texture_desc(extent, format),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ])?;
    let state = &mut runtime.nodes.material_layer;
    let pipeline = if port == OutputPort::Albedo {
        &mut state.color
    } else {
        &mut state.scalar
    }
    .get_or_insert_with(|| crate::material_layer::pipeline(&runtime.device, format));

    let mut params = NodeUniform::new(extent, extent);
    params.parameters = [
        opacity,
        offset,
        (softness * 0.5).max(1e-4),
        height_scale,
    ];
    params.flags = [
        u32::from(height_blend),
        u32::from(cover_from_above),
        u32::from(mask.is_some()),
        u32::from(port == OutputPort::Height),
    ];
    let views = [
        inputs[0].view(),
        inputs[1].view(),
        inputs[2].view(),
        mask.as_ref().unwrap_or(&inputs[1]).view(),
    ];
    let extra = [0, 1, 2, 3].map(|binding| wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(views[binding as usize]),
    });
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    Blend {
        pipeline,
        input: base.view(),
        output: leases[0].view(),
        uniform: leases[1].buffer(),
        extra: &extra,
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.push(base);
    leases.extend(inputs);
    leases.extend(mask);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}
