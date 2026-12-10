use super::*;
use crate::{MaterialError, NodeUniform, paint_layer::Blend};
use texelith_core::{InputPort, MaterialNode, MaterialNodeParams, OutputPort, SourceDescriptor};

#[derive(Default)]
pub(super) struct State {
    coverage: Option<wgpu::ComputePipeline>,
}

impl State {
    pub(super) fn evict(&mut self) -> bool {
        false
    }
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(node.params, MaterialNodeParams::DecalLayer { .. })
}

pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    let MaterialNodeParams::DecalLayer {
        visible, opacity, ..
    } = node.params
    else {
        unreachable!("registered decal layer")
    };
    if !visible || opacity == 0.0 {
        return Ok(0);
    }
    // The planner charges both image representations and the composite output.
    // Coverage stays live through the composite. Each pass uses one uniform and staging.
    crate::material::map_bytes(MapKind::Albedo, extent)
        .checked_add(128)
        .ok_or(MaterialError::Overflow)
}

fn rasterize(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    source: &SourceDescriptor,
    mut params: NodeUniform,
) -> Result<Lease> {
    let image = context.input_at(InputPort::DecalImage).expect("live image");
    let mask = context.input_at(InputPort::Mask);
    params.flags[3] = u32::from(mask.is_some());
    // ColorSource decodes sRGB at native size and writes opaque alpha. The upload
    // carries the original straight alpha at the same coordinates.
    let upload = runtime
        .sources
        .iter()
        .find(|(descriptor, _, _)| descriptor == source)
        .map(|(_, lease, _)| lease.clone())
        .ok_or_else(|| GpuError("requested decal source hash is not installed".into()))?;
    let mut leases = runtime.allocate(&[
        texture_desc(context.extent, wgpu::TextureFormat::Rgba16Float),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ])?;
    let pipeline = runtime
        .nodes
        .decal_layer
        .coverage
        .get_or_insert_with(|| crate::decal_layer::pipeline(&runtime.device));
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    Blend {
        pipeline,
        input: image.view(),
        output: leases[0].view(),
        uniform: leases[1].buffer(),
        extra: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(upload.view()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    mask.as_ref().unwrap_or(&upload).view(),
                ),
            },
        ],
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.extend([image, upload]);
    leases.extend(mask);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    let MaterialNodeParams::DecalLayer {
        center,
        size,
        rotation,
        wrap,
        visible,
        opacity,
        blend,
        roughness,
        metallic,
        height,
        ..
    } = context.node.params
    else {
        unreachable!("registered decal layer")
    };
    paint_layer::current(runtime, context.work)?;
    let port = context.output.port;
    // Detail channels (F-6) pass through: their keys alias below.
    let diagnostic = port == OutputPort::BlendMask;
    let input = port.stack_input().unwrap_or(InputPort::DecalImage);
    let edge = context
        .node
        .inputs
        .iter()
        .find(|edge| edge.port == input)
        .expect("validated channel input");
    let base = context.input_at(input).expect("live channel input");
    if !diagnostic
        && context.plan.keys[&context.output.into()] == context.plan.keys[&edge.source.into()]
    {
        return Ok(base);
    }

    let image_edge = context
        .node
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::DecalImage)
        .expect("validated image edge");
    let graph = &context.work.request.snapshot.graph;
    let image = graph
        .material_node(image_edge.source.node)
        .expect("validated image node");
    let MaterialNodeParams::ColorSource(source) = &image.params else {
        unreachable!("validated decal color source")
    };
    let value = match port {
        OutputPort::Albedo | OutputPort::BlendMask => 0.0,
        OutputPort::Roughness => roughness.expect("enabled roughness"),
        OutputPort::Metallic => metallic.expect("enabled metallic"),
        OutputPort::Height => height.expect("enabled height"),
        _ => unreachable!("validated decal channel"),
    };
    let (sin, cos) = rotation.sin_cos();
    let mut params = NodeUniform::new(context.extent, source.extent);
    params.parameters = [center[0], center[1], size[0], size[1]];
    params.flags = [
        u32::from(wrap),
        u32::from(port == OutputPort::Albedo),
        value.to_bits(),
        0,
    ];
    params.reserved = [cos.to_bits(), sin.to_bits(), 0, 0];
    let coverage = rasterize(runtime, context, source, params)?;
    if diagnostic {
        return material_layer::coverage(
            runtime,
            context,
            None,
            Some(coverage),
            true,
            Some(if visible { opacity } else { 0.0 }),
        );
    }
    paint_layer::composite(runtime, context, base, coverage, opacity, blend)
}
