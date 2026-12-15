use super::*;
use crate::{MaterialError, NodeUniform, paint_layer::Blend};
use texelith_core::{InputPort, MaterialNode, MaterialNodeParams, OutputPort};

#[derive(Default)]
pub(super) struct State {
    placement: Option<wgpu::ComputePipeline>,
    box_placement: Option<wgpu::ComputePipeline>,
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
    if let MaterialNodeParams::GroupLayer {
        extent: tile,
        blend,
        ..
    } = node.params
    {
        // A proxy mix may need to restrict both incoming and child colors.
        let proxies = if extent != tile {
            2 * crate::material::map_bytes(MapKind::Albedo, extent)
        } else {
            0
        };
        // A blending group reduces its children's coverage in two R32 buffers.
        let coverage = if blend != texelith_core::LayerBlend::Normal {
            2 * (crate::material::map_bytes(MapKind::Height, extent) + 128)
        } else {
            0
        };
        return Ok(128 + proxies + coverage);
    }
    let MaterialNodeParams::MaterialLayer {
        channels,
        visible,
        opacity,
        full_coverage,
        extent: tile,
        placement,
        box_maps,
        surface,
        ..
    } = node.params
    else {
        unreachable!("registered material layer")
    };
    if !visible || (!full_coverage && opacity == 0.0) {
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
    let needs_adjustment = texelith_core::LayerChannels::CHANNELS.into_iter().any(|p| {
        node.has_output(p)
            && channels.contributes(p)
            && (adjustment(channels, p, extent).is_some() || channels.reads_below(p))
    });
    let needs_source_uniform = matches!(
        surface,
        texelith_core::SurfaceBinding::Imported {
            region: Some(_),
            ..
        }
    ) || node
        .inputs
        .iter()
        .any(|e| e.port == InputPort::LayerChannel(OutputPort::Mask))
        || matches!(
            surface,
            texelith_core::SurfaceBinding::Noise(_) | texelith_core::SurfaceBinding::Liquid(_)
        );
    let placement_scratch = if placement.resamples(surface)
        || box_maps.is_some()
        || needs_adjustment
        || needs_source_uniform
    {
        u64::from(extent.width) * u64::from(extent.height) * 16
            + 128
            + u64::from(needs_adjustment) * 128
            + u64::from(needs_source_uniform) * 128
    } else {
        0
    };
    base_proxy
        .checked_add(256 + placement_scratch)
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
    mix_pass(
        runtime,
        context,
        previous,
        sample,
        None,
        params,
        weight.is_some(),
    )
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
    children: Option<Lease>,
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
        children.as_ref().unwrap_or(&base).view(),
        mask.as_ref().unwrap_or(&base).view(),
        clip.as_ref().unwrap_or(&base).view(),
    ];
    let mut extra = Vec::from(texture_bindings(views));
    extra.push(height_filter_binding(leases[1].buffer()));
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
    leases.extend(children);
    leases.extend(mask);
    leases.extend(clip);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}

fn height_filter_binding(buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: 11,
        resource: buffer.as_entire_binding(),
    }
}

fn group(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    weight: f32,
    blend: texelith_core::LayerBlend,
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
    // A blending group recovers its own colour from the union of its
    // children's coverage, reduced without the group's opacity, mask or clip.
    let mut covered = None;
    if texelith_core::group_blends(blend, port) {
        for i in 0..children {
            let sample = context.input_at(InputPort::ChildCoverage(i as u32));
            covered = Some(coverage(runtime, context, covered, sample, false, None)?);
        }
    }
    let mut params = NodeUniform::new(context.extent, context.extent);
    params.parameters[0] = weight;
    params.flags[2] = u32::from(below.is_some()) << 3;
    params.flags[3] = 4;
    params.dimensions[3] = if covered.is_some() {
        u32::from(blend.tag())
    } else {
        0
    };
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
    mix_pass(runtime, context, below, above, covered, params, true)
}

/// Pack only the settings for the requested source channel.
fn adjustment(
    channels: texelith_core::LayerChannels,
    port: OutputPort,
    extent: Extent,
) -> Option<NodeUniform> {
    let mut u = NodeUniform::new(extent, extent);
    match port {
        OutputPort::Albedo if channels.albedo != Default::default() => {
            let a = channels.albedo;
            u.flags[0] = 1;
            u.parameters = [a.brightness, a.contrast, a.saturation, a.hue / 360.];
            u.reserved[..3].copy_from_slice(&a.tint.map(f32::to_bits));
        }
        OutputPort::Roughness if channels.roughness != [0., 1.] || channels.invert_roughness => {
            u.flags[0] = 2;
            u.flags[1] = u32::from(channels.invert_roughness);
            u.parameters[..2].copy_from_slice(&channels.roughness);
        }
        OutputPort::Metallic if channels.metallic != [0., 1.] => {
            u.flags[0] = 2;
            u.parameters[..2].copy_from_slice(&channels.metallic);
        }
        OutputPort::Normal if channels.normal_strength != 1. => {
            u.flags[0] = 3;
            u.parameters[0] = channels.normal_strength;
        }
        OutputPort::Ao if channels.ao_strength != 1. => {
            u.flags[0] = 4;
            u.parameters[0] = channels.ao_strength;
        }
        _ => return None,
    }
    Some(u)
}

/// Settings consumed by the placement pass before channel adjustments and masks.
fn source_uniform(
    surface: texelith_core::SurfaceBinding,
    port: OutputPort,
    extent: Extent,
) -> Option<NodeUniform> {
    use texelith_core::SurfaceBinding;
    let mut u = NodeUniform::new(extent, extent);
    match surface {
        SurfaceBinding::Noise(v) => {
            u.flags = [1, v.kind as u32, v.scale, v.seed];
            u.dimensions[2] = v.octaves;
            u.dimensions[3] = v.contrast.to_bits();
            let (a, b) = match port {
                OutputPort::Albedo => (v.colour_a, v.colour_b),
                OutputPort::Roughness => ([v.roughness_a; 3], [v.roughness_b; 3]),
                OutputPort::Metallic => ([v.metallic_a; 3], [v.metallic_b; 3]),
                _ => ([0.; 3], [0.; 3]),
            };
            u.parameters = [a[0], a[1], a[2], v.height_amount];
            u.reserved[..3].copy_from_slice(&b.map(f32::to_bits));
        }
        SurfaceBinding::Liquid(v) => {
            u.flags[0] = 2;
            u.flags[1] = u32::from(port == OutputPort::Albedo);
            u.parameters = [v.level, v.edge_softness, v.depth_darkening, v.roughness];
            u.reserved[..3].copy_from_slice(&v.colour.map(f32::to_bits));
            u.flags[2] = u32::from(port == OutputPort::Roughness);
        }
        _ => return None,
    }
    Some(u)
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    if let MaterialNodeParams::GroupLayer {
        visible,
        opacity,
        blend,
        ref children,
        ..
    } = context.node.params
    {
        return group(
            runtime,
            context,
            if visible { opacity } else { 0.0 },
            blend,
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
        blur_underlying,
        frequency_radius,
        frequency_low,
        frequency_high,
        surface,
        placement,
        box_maps,
        channels,
        visible,
        full_coverage,
        extent: document_extent,
        ..
    } = context.node.params
    else {
        unreachable!("registered material layer")
    };
    let opacity = if full_coverage { 1.0 } else { opacity };
    let height_blend = height_blend && !full_coverage;
    let height_scale = if full_coverage { 1.0 } else { height_scale };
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
    let layer = if full_coverage && diagnostic {
        None
    } else {
        context.input_at(InputPort::LayerChannel(port))
    };
    let layer_height = context.input_at(InputPort::LayerChannel(OutputPort::Height));
    let mask = (!full_coverage)
        .then(|| context.input_at(InputPort::Mask))
        .flatten();
    let clip = (!full_coverage)
        .then(|| context.input_at(InputPort::Clip))
        .flatten();
    let color = matches!(port, OutputPort::Albedo | OutputPort::Normal);
    let format = if color {
        wgpu::TextureFormat::Rgba16Float
    } else {
        wgpu::TextureFormat::R32Float
    };
    let missing_base_map = full_coverage
        && matches!(surface, texelith_core::SurfaceBinding::Imported { .. })
        && !diagnostic
        && layer.is_none();
    let active = visible && opacity > 0. && channels.contributes(port) && !missing_base_map;
    let adjust = adjustment(channels, port, extent);
    let box_maps = box_maps.filter(|_| {
        active
            && !matches!(
                surface,
                texelith_core::SurfaceBinding::Solid(_) | texelith_core::SurfaceBinding::Liquid(_)
            )
    });
    let box_views = box_maps
        .map(|key| {
            use crate::mesh_maps::MeshMap;
            let maps = runtime
                .model_maps
                .get(key)
                .ok_or_else(|| GpuError("Mesh maps are not ready".into()))?;
            Ok::<_, GpuError>(
                [
                    MeshMap::Position,
                    MeshMap::GeometricNormal,
                    MeshMap::Tangent,
                ]
                .map(|map| maps.view(map)),
            )
        })
        .transpose()?;
    let place = box_views.is_some() || placement.resamples(surface);
    let opacity_edge = edge(InputPort::LayerChannel(OutputPort::Mask));
    let mut atlas_views = [None, None, None];
    let source = if let texelith_core::SurfaceBinding::Imported { region, .. } = surface
        && (opacity_edge.is_some() || region.is_some())
    {
        // Crop the original uploads. A canvas-sized intermediate can already
        // have averaged several tiny elements before the rectangle is chosen.
        for (slot, channel) in
            atlas_views
                .iter_mut()
                .zip([port, OutputPort::Height, OutputPort::Mask])
        {
            let Some(input) = edge(InputPort::LayerChannel(channel)) else {
                continue;
            };
            let descriptor = context
                .work
                .request
                .snapshot
                .graph
                .material_node(input.source.node)
                .and_then(crate::builtin::source_descriptor)
                .ok_or_else(|| GpuError("invalid atlas source".into()))?;
            *slot = Some(
                runtime
                    .sources
                    .iter()
                    .find(|(s, _, _)| s == descriptor)
                    .map(|(_, lease, _)| lease.clone())
                    .ok_or_else(|| GpuError("atlas source is not installed".into()))?,
            );
        }
        let mut settings = NodeUniform::new(extent, extent);
        settings.flags[0] = 3;
        settings.flags[1] =
            u32::from(opacity_edge.is_some_and(|e| e.source.port == OutputPort::Albedo));
        settings.flags[2] = match port {
            OutputPort::Albedo => 1,
            OutputPort::Normal => 2,
            _ => 0,
        };
        settings.flags[3] = u32::from(opacity_edge.is_some() && channels.opacity_enabled);
        settings.parameters = region.unwrap_or([0., 0., 1., 1.]);
        Some(settings)
    } else {
        source_uniform(surface, port, extent)
    };
    // Adjust layers (A-1) read this channel from the stack below in the
    // placement pass, then apply the channel adjustment to it.
    let from_below = channels.reads_below(port) && !diagnostic;
    let prepare = active
        && !(full_coverage && diagnostic)
        && (place || adjust.is_some() || source.is_some() || from_below);
    let mut allocations = vec![
        texture_desc(extent, format),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ];
    if prepare {
        allocations.extend([
            texture_desc(extent, wgpu::TextureFormat::Rgba32Float),
            AllocationDesc::Buffer { bytes: 64 },
            AllocationDesc::Staging { bytes: 64 },
        ]);
        if adjust.is_some() {
            allocations.extend([
                AllocationDesc::Buffer { bytes: 64 },
                AllocationDesc::Staging { bytes: 64 },
            ]);
        }
    }
    if prepare && source.is_some() {
        allocations.extend([
            AllocationDesc::Buffer { bytes: 64 },
            AllocationDesc::Staging { bytes: 64 },
        ]);
    }
    let filter_index = allocations.len();
    allocations.push(AllocationDesc::Buffer { bytes: 64 });
    let mut leases = runtime.allocate(&allocations)?;
    let filter = leases[filter_index].buffer();
    let output_scale = extent.width.max(extent.height) as f32
        / document_extent.width.max(document_extent.height) as f32;
    let height_filter = [
        blur_underlying * output_scale,
        frequency_radius / document_extent.width.max(document_extent.height) as f32,
        frequency_low,
        frequency_high,
    ];
    runtime
        .queue
        .write_buffer(filter, 0, bytemuck::bytes_of(&height_filter));

    let mut params = NodeUniform::new(extent, extent);
    params.parameters = [
        if active { opacity } else { 0.0 },
        offset,
        (softness * 0.5).max(1e-4),
        height_scale,
    ];
    params.dimensions[2] = channels.height_contrast.to_bits();
    // The blend operation tag; the main pass does not read the source height.
    params.dimensions[3] = u32::from(texelith_core::material_layer_blend_tag(
        &context.node.params,
        port,
    ));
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
        OutputPort::Height
            if !full_coverage && !matches!(surface, texelith_core::SurfaceBinding::Liquid(_)) =>
        {
            [wrap, preserve_details, 0.0]
        }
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
    let edge_wear = matches!(placement.mode, texelith_core::PlacementMode::Strip(_))
        && edge(InputPort::Mask).is_some_and(|input| {
            context.work.request.snapshot.graph.material_node(input.source.node).is_some_and(
                |node| matches!(&node.params,
                    MaterialNodeParams::MaskStage { document: Some(stack), .. }
                    if stack.generator.is_some_and(|record| record.preset == texelith_core::GeneratorPreset::EdgeWear)
                ),
            )
        });
    let mut flags = u32::from(mask.is_some() && !edge_wear)
        | (u32::from(layer.is_some()) << 1)
        | (u32::from(layer_height.is_some()) << 2)
        | (u32::from(has_below) << 3)
        | (u32::from(clip.is_some()) << 6)
        | (u32::from(full_coverage) << 9)
        | (u32::from(from_below && has_below) << 10);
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
    if prepare {
        let pipeline = (if box_views.is_some() {
            &mut state.box_placement
        } else {
            &mut state.placement
        })
        .get_or_insert_with(|| {
            crate::material_layer::pipeline_with_projection(
                &runtime.device,
                wgpu::TextureFormat::Rgba32Float,
                box_views.is_some(),
            )
        });
        let mut transform = crate::material_layer::placement_uniform(extent, placement);
        if let texelith_core::PlacementMode::Strip(strip) = placement.mode {
            let graph = &context.work.request.snapshot.graph;
            let source_aspect = [OutputPort::Albedo, OutputPort::Height, port]
                .into_iter()
                .filter_map(|channel| edge(InputPort::LayerChannel(channel)))
                .find_map(|input| graph.material_output_extent(input.source).ok())
                .map_or(1.0, |size| size.width as f32 / size.height as f32);
            let edge =
                |edge: texelith_core::StripEdge| edge.width | (edge.profile.shader_tag() << 16);
            transform.flags[1] = 2;
            transform.parameters = [
                placement.scale[0] * document_extent.width as f32
                    / (strip.height as f32 * source_aspect),
                document_extent.height as f32,
                placement.offset[0].rem_euclid(1.0),
                strip.height as f32,
            ];
            transform.reserved = [strip.top, 0, edge(strip.upper), edge(strip.lower)];
            transform.dimensions[2] = strip.upper.depth.to_bits();
            transform.dimensions[3] = strip.lower.depth.to_bits();
        }
        if box_views.is_some()
            && let texelith_core::Projection::Box {
                scale,
                rotation,
                seam_softness,
            } = placement.projection
        {
            let [x, y, z] = rotation.map(f32::to_radians);
            transform.parameters = [scale, seam_softness, x, y];
            transform.reserved[0] = z.to_bits();
        }
        transform.flags[0] = u32::from(place) | (u32::from(edge_wear) << 1);
        transform.flags[2] = u32::from(adjust.is_some());
        // Placement alone reuses its transform buffer for the unused adjustment binding.
        let adjustment_buffer = if let Some(settings) = adjust {
            let buffer = leases[6].buffer();
            runtime
                .queue
                .write_buffer(buffer, 0, bytemuck::bytes_of(&settings));
            buffer
        } else {
            leases[4].buffer()
        };
        let source_buffer = if let Some(settings) = source {
            let buffer = leases[filter_index - 2].buffer();
            runtime
                .queue
                .write_buffer(buffer, 0, bytemuck::bytes_of(&settings));
            buffer
        } else {
            leases[4].buffer()
        };
        transform.flags[3] = source.map_or(0, |s| s.flags[0]);
        let mut placed_views = views;
        for (index, upload) in [0, 2, 3].into_iter().zip(&atlas_views) {
            if let Some(upload) = upload {
                placed_views[index] = upload.view();
            }
        }
        let mut extra = Vec::from(texture_bindings(placed_views));
        extra.push(wgpu::BindGroupEntry {
            binding: 5,
            resource: leases[1].buffer().as_entire_binding(),
        });
        extra.push(wgpu::BindGroupEntry {
            binding: 6,
            resource: adjustment_buffer.as_entire_binding(),
        });
        extra.push(wgpu::BindGroupEntry {
            binding: 7,
            resource: source_buffer.as_entire_binding(),
        });
        if let Some(geometry) = &box_views {
            extra.extend(
                geometry
                    .iter()
                    .enumerate()
                    .map(|(i, view)| wgpu::BindGroupEntry {
                        binding: 8 + i as u32,
                        resource: wgpu::BindingResource::TextureView(view),
                    }),
            );
        }
        extra.push(height_filter_binding(filter));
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
        if box_views.is_some() {
            params.flags[2] &= !32;
        }
    }
    let pipeline = (if color {
        &mut state.color
    } else {
        &mut state.scalar
    })
    .get_or_insert_with(|| crate::material_layer::pipeline(&runtime.device, format));
    let mut extra = Vec::from(texture_bindings(views));
    extra.push(height_filter_binding(filter));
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
    leases.extend(atlas_views.into_iter().flatten());
    leases.extend(mask);
    leases.extend(clip);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}
