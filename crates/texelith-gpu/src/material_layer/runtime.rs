use super::*;
use crate::{MaterialError, NodeUniform, paint_layer::Blend};
use texelith_core::{InputPort, MaterialNode, MaterialNodeParams, OutputPort};

#[derive(Default)]
pub(super) struct State {
    placement: Option<wgpu::ComputePipeline>,
    color: Option<wgpu::ComputePipeline>,
    scalar: Option<wgpu::ComputePipeline>,
}

impl State {
    pub(super) fn evict(&mut self) -> bool {
        false
    }
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(
        node.params,
        MaterialNodeParams::MaterialLayer { .. } | MaterialNodeParams::GroupLayer { .. }
    )
}

pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    if let MaterialNodeParams::GroupLayer { extent: tile, .. } = node.params {
        // A proxy mix may need to restrict both incoming and child colors.
        let proxies = if extent != tile {
            2 * crate::material::map_bytes(MapKind::Albedo, extent)
        } else {
            0
        };
        return Ok(128 + proxies);
    }
    let MaterialNodeParams::MaterialLayer {
        visible,
        opacity,
        extent: tile,
        placement,
        surface,
        ..
    } = node.params
    else {
        unreachable!("registered material layer")
    };
    if !visible || opacity == 0.0 {
        // The first detail writer has no incoming texture to alias when hidden.
        let neutral = [OutputPort::Normal, OutputPort::Ao]
            .into_iter()
            .any(|port| node.has_output(port) && !node.detail_passthrough(port));
        return Ok(if neutral { 128 } else { 0 });
    }
    // A directly connected base ColorSource can still be native-size in a proxy request.
    let base_proxy = if extent != tile {
        crate::material::map_bytes(MapKind::Albedo, extent)
    } else {
        0
    };
    let placement_scratch = if placement.resamples(surface) {
        u64::from(extent.width) * u64::from(extent.height) * 16 + 128
    } else {
        0
    };
    base_proxy
        .checked_add(128 + placement_scratch)
        .ok_or(MaterialError::Overflow)
}

/// Reduce scalar coverage or accumulated paint alpha into the same R32 output.
pub(super) fn coverage(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    previous: Option<Lease>,
    sample: Option<Lease>,
    alpha: bool,
    weight: Option<f32>,
) -> Result<Lease> {
    let mut params = NodeUniform::new(context.extent, context.extent);
    params.flags[3] = 5;
    params.flags[2] = (u32::from(previous.is_some()) << 3)
        | (u32::from(sample.is_some()) << 1)
        | (u32::from(alpha) << 7);
    params.parameters[0] = weight.unwrap_or(1.0);
    mix_pass(runtime, context, previous, sample, params, weight.is_some())
}

fn texture_bindings(views: [&wgpu::TextureView; 5]) -> [wgpu::BindGroupEntry<'_>; 5] {
    std::array::from_fn(|i| wgpu::BindGroupEntry {
        binding: i as u32,
        resource: wgpu::BindingResource::TextureView(views[i]),
    })
}

fn mix_pass(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    below: Option<Lease>,
    above: Option<Lease>,
    mut params: NodeUniform,
    weighted: bool,
) -> Result<Lease> {
    let extent = context.extent;
    let port = context.output.port;
    let color = matches!(port, OutputPort::Normal | OutputPort::Albedo);
    let format = if color {
        wgpu::TextureFormat::Rgba16Float
    } else {
        wgpu::TextureFormat::R32Float
    };
    let mut base = below.unwrap_or_else(|| context.input());
    let mut result = above.unwrap_or_else(|| base.clone());
    if port == OutputPort::Albedo {
        for lease in [&mut base, &mut result] {
            if (lease.texture().width(), lease.texture().height()) != (extent.width, extent.height)
            {
                *lease = runtime.compare_color_proxy(context.work, lease.clone(), extent)?;
            }
        }
    }
    let mask = (weighted && matches!(context.node.params, MaterialNodeParams::GroupLayer { .. }))
        .then(|| context.input_at(InputPort::Mask))
        .flatten();
    let clip = weighted
        .then(|| context.input_at(InputPort::Clip))
        .flatten();
    params.flags[2] |= u32::from(mask.is_some()) | (u32::from(clip.is_some()) << 6);
    let mut leases = runtime.allocate(&[
        texture_desc(extent, format),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ])?;
    let state = &mut runtime.nodes.material_layer;
    let pipeline = (if color {
        &mut state.color
    } else {
        &mut state.scalar
    })
    .get_or_insert_with(|| crate::material_layer::pipeline(&runtime.device, format));
    let views = [
        result.view(),
        base.view(),
        base.view(),
        mask.as_ref().unwrap_or(&base).view(),
        clip.as_ref().unwrap_or(&base).view(),
    ];
    let extra = texture_bindings(views);
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    Blend {
        pipeline,
        input: base.view(),
        output: leases[0].view(),
        uniform: leases[1].buffer(),
        extra: &extra,
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.extend([base, result]);
    leases.extend(mask);
    leases.extend(clip);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}

fn group(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    weight: f32,
    children: usize,
) -> Result<Lease> {
    let port = context.output.port;
    if port == OutputPort::BlendMask {
        let mut reduced = None;
        if weight != 0.0 {
            for i in 0..children {
                let sample = context.input_at(InputPort::ChildCoverage(i as u32));
                reduced = Some(coverage(
                    runtime,
                    context,
                    reduced,
                    sample,
                    false,
                    (i + 1 == children).then_some(weight),
                )?);
            }
        }
        return match reduced {
            Some(result) => Ok(result),
            None => coverage(runtime, context, None, None, false, Some(0.0)),
        };
    }
    let input = port.stack_input().expect("group channel");
    let below = context.input_at(input);
    let edge = |p| context.node.inputs.iter().find(|e| e.port == p);
    if let Some(e) = edge(input)
        && context.plan.keys[&context.output.into()] == context.plan.keys[&e.source.into()]
    {
        return Ok(below.expect("group alias"));
    }
    let result = InputPort::LayerChannel(port);
    let above = context.input_at(result);
    if let Some(e) = edge(result)
        && context.plan.keys[&context.output.into()] == context.plan.keys[&e.source.into()]
    {
        return Ok(above.expect("group result alias"));
    }
    let mut params = NodeUniform::new(context.extent, context.extent);
    params.parameters[0] = weight;
    params.flags[2] = u32::from(below.is_some()) << 3;
    params.flags[3] = 4;
    let neutral = if port == OutputPort::Normal {
        [0., 0., 1., 0.]
    } else {
        [1., 1., 1., 0.]
    };
    params.reserved = neutral.map(f32::to_bits);
    if port == OutputPort::Normal {
        let graph = &context.work.request.snapshot.graph;
        for (p, bit) in [(input, 4), (InputPort::LayerChannel(port), 5)] {
            if let Some(e) = edge(p)
                && graph.output_normal_convention(e.source)?
                    == Some(texelith_core::NormalConvention::DirectX)
            {
                params.flags[2] |= 1 << bit;
            }
        }
    }
    mix_pass(runtime, context, below, above, params, true)
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    if let MaterialNodeParams::GroupLayer {
        visible,
        opacity,
        ref children,
        ..
    } = context.node.params
    {
        return group(
            runtime,
            context,
            if visible { opacity } else { 0.0 },
            children.len(),
        );
    }
    let MaterialNodeParams::MaterialLayer {
        opacity,
        height_blend,
        offset,
        softness,
        cover_from_above,
        height_scale,
        wrap,
        preserve_details,
        surface,
        placement,
        visible,
        ..
    } = context.node.params
    else {
        unreachable!("registered material layer")
    };
    paint_layer::current(runtime, context.work)?;
    let port = context.output.port;
    // The blend weight diagnostic has no stack channel of its own: it reads the
    // stack height and the layer's own height and mask, like every other pass.
    let diagnostic = port == OutputPort::BlendMask;
    let input = if diagnostic {
        InputPort::Height
    } else {
        port.stack_input().expect("validated stack channel")
    };
    let edge = |port| context.node.inputs.iter().find(|edge| edge.port == port);
    if !diagnostic
        && let Some(below) = edge(input)
        && context.plan.keys[&context.output.into()] == context.plan.keys[&below.source.into()]
    {
        return Ok(context.live[&below.source.into()].clone());
    }
    let base_height = context
        .input_at(InputPort::Height)
        .expect("validated stack height");
    let below = context.input_at(input).filter(|_| !diagnostic);
    let has_below = below.is_some();
    let mut base = below.unwrap_or_else(|| base_height.clone());
    let extent = context.extent;
    if port == OutputPort::Albedo
        && (base.texture().width(), base.texture().height()) != (extent.width, extent.height)
    {
        base = runtime.compare_color_proxy(context.work, base, extent)?;
    }
    let layer = context.input_at(InputPort::LayerChannel(port));
    let layer_height = context.input_at(InputPort::LayerChannel(OutputPort::Height));
    let mask = context.input_at(InputPort::Mask);
    let clip = context.input_at(InputPort::Clip);
    let color = matches!(port, OutputPort::Albedo | OutputPort::Normal);
    let format = if color {
        wgpu::TextureFormat::Rgba16Float
    } else {
        wgpu::TextureFormat::R32Float
    };
    let place = visible && opacity > 0.0 && placement.resamples(surface);
    let mut allocations = vec![
        texture_desc(extent, format),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ];
    if place {
        allocations.extend([
            texture_desc(extent, wgpu::TextureFormat::Rgba32Float),
            AllocationDesc::Buffer { bytes: 64 },
            AllocationDesc::Staging { bytes: 64 },
        ]);
    }
    let mut leases = runtime.allocate(&allocations)?;

    let mut params = NodeUniform::new(extent, extent);
    params.parameters = [
        if visible { opacity } else { 0.0 },
        offset,
        (softness * 0.5).max(1e-4),
        height_scale,
    ];
    let values = match surface {
        texelith_core::SurfaceBinding::Solid(values) => values,
        _ => Default::default(),
    };
    let rgb = match port {
        OutputPort::Albedo => values.albedo,
        OutputPort::Roughness => [values.roughness; 3],
        OutputPort::Metallic => [values.metallic; 3],
        // The height pass has no channel color; its lanes carry the height
        // shaping controls (see blend.wgsl).
        OutputPort::Height => [wrap, preserve_details, 0.0],
        _ => [0.0; 3],
    };
    params.reserved = [rgb[0], rgb[1], rgb[2], values.height].map(f32::to_bits);
    let directx = |port| -> Result<bool> {
        let Some(e) = edge(port) else {
            return Ok(false);
        };
        let graph = &context
            .work
            .material
            .as_ref()
            .expect("material work")
            .snapshot
            .graph;
        Ok(graph.output_normal_convention(e.source)?
            == Some(texelith_core::NormalConvention::DirectX))
    };
    let mut flags = u32::from(mask.is_some())
        | (u32::from(layer.is_some()) << 1)
        | (u32::from(layer_height.is_some()) << 2)
        | (u32::from(has_below) << 3)
        | (u32::from(clip.is_some()) << 6);
    if port == OutputPort::Normal {
        flags |= (u32::from(directx(input)?) << 4)
            | (u32::from(directx(InputPort::LayerChannel(port))?) << 5);
    }
    params.flags = [
        u32::from(height_blend),
        u32::from(cover_from_above),
        flags,
        match port {
            OutputPort::Height => 1,
            OutputPort::Normal => 2,
            OutputPort::BlendMask => 3,
            _ => 0,
        },
    ];
    let mut views = [
        layer.as_ref().unwrap_or(&base_height).view(),
        base_height.view(),
        layer_height.as_ref().unwrap_or(&base_height).view(),
        mask.as_ref().unwrap_or(&base_height).view(),
        clip.as_ref().unwrap_or(&base_height).view(),
    ];
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    let state = &mut runtime.nodes.material_layer;
    if place {
        let pipeline = state.placement.get_or_insert_with(|| {
            crate::material_layer::pipeline(&runtime.device, wgpu::TextureFormat::Rgba32Float)
        });
        let transform = crate::material_layer::placement_uniform(extent, placement);
        let mut extra = Vec::from(texture_bindings(views));
        extra.push(wgpu::BindGroupEntry {
            binding: 5,
            resource: leases[1].buffer().as_entire_binding(),
        });
        Blend {
            pipeline,
            input: base.view(),
            output: leases[3].view(),
            uniform: leases[4].buffer(),
            extra: &extra,
        }
        .encode(&runtime.device, &runtime.queue, &mut encoder, transform);
        views[0] = leases[3].view();
        params.flags[2] |= 256;
    }
    let pipeline = (if color {
        &mut state.color
    } else {
        &mut state.scalar
    })
    .get_or_insert_with(|| crate::material_layer::pipeline(&runtime.device, format));
    let extra = texture_bindings(views);
    Blend {
        pipeline,
        input: base.view(),
        output: leases[0].view(),
        uniform: leases[1].buffer(),
        extra: &extra,
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.push(base);
    leases.push(base_height);
    leases.extend(layer);
    leases.extend(layer_height);
    leases.extend(mask);
    leases.extend(clip);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}
