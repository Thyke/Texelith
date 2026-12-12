use super::*;
use crate::{
    MaterialError, NodeUniform, PaintKernel,
    mesh_maps::projection,
    paint_layer::{Blend, Kernels, prefix_hit, rasterized},
    paint_mask::UPLOAD_BYTES,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};
use texelith_core::{
    Boundary, CacheKey, CloneMode, HeightPaintMode, LayerBlend, MaskMode, MaterialNode,
    MaterialNodeParams, OutputPort, PaintStroke, PaintValues, paint_stroke_digest,
};

type Digest = ([u8; 32], Option<CacheKey>);

fn checkpoint_digest(strokes: &[PaintStroke], input: CacheKey) -> Result<Digest> {
    Ok((
        paint_stroke_digest(strokes)?,
        strokes.iter().any(|s| s.clone.is_some()).then_some(input),
    ))
}
type Slot = (NodeId, MapKind, u32, u32, bool);

struct Checkpoints {
    prefix_digest: Digest,
    prefix: Option<Lease>, // Empty prefix is exactly transparent.
    full_digest: Digest,
    full: Lease,
}

#[derive(Default)]
pub(super) struct State {
    raster: Option<PaintKernel>,
    blend: Option<Kernels>,
    checkpoints: BTreeMap<Slot, Checkpoints>,
}

impl State {
    pub(super) fn evict(&mut self) -> bool {
        self.checkpoints.pop_first().is_some()
    }
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(node.params, MaterialNodeParams::PaintLayer { .. })
}

fn channel(paint: PaintValues, port: OutputPort) -> Option<[f32; 3]> {
    match port {
        OutputPort::Albedo => paint.color,
        OutputPort::Height => paint.height.map(|v| [v; 3]),
        OutputPort::Roughness => paint.roughness.map(|v| [v; 3]),
        OutputPort::Metallic => paint.metallic.map(|v| [v; 3]),
        _ => None,
    }
}

// Use core's versioned geometry/value digest, excluding other channels. The
// common all-single-channel case borrows the snapshot including its point lists.
fn replay(strokes: &[PaintStroke], port: OutputPort) -> Cow<'_, [PaintStroke]> {
    let project = |paint: PaintValues| PaintValues {
        color: paint.color.filter(|_| port == OutputPort::Albedo),
        height: paint.height.filter(|_| port == OutputPort::Height),
        height_mode: if port == OutputPort::Height {
            paint.height_mode
        } else {
            HeightPaintMode::Set
        },
        roughness: paint.roughness.filter(|_| port == OutputPort::Roughness),
        metallic: paint.metallic.filter(|_| port == OutputPort::Metallic),
    };
    if strokes.iter().all(|s| project(s.paint) == s.paint) {
        return Cow::Borrowed(strokes);
    }
    Cow::Owned(
        strokes
            .iter()
            .filter_map(|s| {
                let paint = project(s.paint);
                (s.erase || s.clone.is_some() || paint != PaintValues::default()).then(|| {
                    PaintStroke {
                        stroke: s.stroke.clone(),
                        paint,
                        erase: s.erase,
                        clone: s.clone,
                    }
                })
            })
            .collect(),
    )
}

fn wide_accumulation(stroke: &PaintStroke, port: OutputPort) -> bool {
    port != OutputPort::Albedo && stroke.clone.is_some()
        || port == OutputPort::Height && stroke.paint.height_mode != HeightPaintMode::Set
}

pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    let MaterialNodeParams::PaintLayer {
        strokes,
        visible,
        opacity,
        extent: original,
        ..
    } = &node.params
    else {
        unreachable!("registered layer")
    };
    if !visible || *opacity == 0.0 || strokes.is_empty() {
        return Ok(0);
    }
    // Admission is per node. Take the largest cold replay over its outputs.
    // The planner already charges the final output throughout both phases.
    let pixels = u64::from(extent.width) * u64::from(extent.height);
    let mut peak = 0;
    let erases = strokes.iter().filter(|s| s.erase).take(2).count();
    let radii: BTreeSet<_> = strokes
        .iter()
        .filter_map(|s| heal_radius(s, extent))
        .collect();
    let resize = *original != extent && strokes.iter().any(|s| s.clone.is_some());
    for edge in &node.inputs {
        let port = edge.source.port;
        // Detail normal and AO channels pass through without a replay.
        if matches!(port, OutputPort::Normal | OutputPort::Ao) {
            continue;
        }
        let count = strokes
            .iter()
            .filter(|s| s.clone.is_some() || channel(s.paint, port).is_some())
            .take(2)
            .count();
        if count == 0 {
            continue;
        }
        let output_bpp = if port == OutputPort::Albedo { 8 } else { 4 };
        let wide = strokes.iter().any(|stroke| wide_accumulation(stroke, port));
        let accum_bpp = (if wide { 16 } else { 8 }) * (count + erases).min(2) as u64;
        // Raster: prior and next RGBA16 accumulations, mask's two f32 lanes,
        // uploads and staging, one dummy texel, blend uniform and staging.
        let blur_textures = radii.len() as u64 + u64::from(!radii.is_empty());
        let sample_bpp = (u64::from(resize) + blur_textures) * output_bpp;
        let weights = if radii.is_empty() { 0 } else { 256 };
        let raster = pixels
            .checked_mul(accum_bpp + 8 - output_bpp + sample_bpp)
            .and_then(|n| n.checked_add(2 * UPLOAD_BYTES + 4 + 128 + weights))
            .ok_or(MaterialError::Overflow)?;
        // Composite retains the completed accumulation and its prefix.
        let composite = pixels
            .checked_mul(accum_bpp)
            .and_then(|n| n.checked_add(128))
            .ok_or(MaterialError::Overflow)?;
        peak = peak.max(raster).max(composite);
    }
    peak.checked_add(projection_bytes(strokes, extent, *original))
        .ok_or(MaterialError::Overflow)
}

fn projection_bytes(strokes: &[PaintStroke], extent: Extent, original: Extent) -> u64 {
    projection::scratch(
        strokes
            .iter()
            .filter_map(|s| s.stroke.projected.as_ref())
            .map(|p| projection::camera_extent(&p.footprint)),
        (extent != original).then_some(extent),
    )
}

pub(super) fn current(runtime: &Runtime, work: &Work) -> Result<()> {
    if runtime.current(work) {
        Ok(())
    } else {
        Err(Failure::Cancelled)
    }
}

pub(super) fn submit(
    runtime: &mut Runtime,
    work: &Work,
    encoder: wgpu::CommandEncoder,
    leases: &[Lease],
) -> Result<()> {
    current(runtime, work)?;
    let (_, done, _) = runtime.submit(encoder, leases)?;
    runtime.shared.lock().unwrap().compute_submissions += 1;
    runtime.wait(&done)?;
    current(runtime, work)
}

// Three-sigma support is half the brush radius along the longest image axis,
// rounded to the nearest evaluation pixel with a minimum support of one pixel.
fn heal_radius(stroke: &PaintStroke, extent: Extent) -> Option<u32> {
    let source = stroke.clone?;
    (source.mode == CloneMode::Heal).then(|| {
        (0.5 * stroke.stroke.brush.radius * extent.width.max(extent.height) as f32)
            .round()
            .max(1.0) as u32
    })
}

fn sample_input(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    base: &Lease,
    uniform: &Lease,
    strokes: &[PaintStroke],
) -> Result<Lease> {
    let extent = context.extent;
    if (base.texture().width(), base.texture().height()) == (extent.width, extent.height)
        || !strokes.iter().any(|s| s.clone.is_some())
    {
        return Ok(base.clone());
    }
    let format = base.texture().format();
    let resized = runtime.allocate(&[texture_desc(extent, format)])?.remove(0);
    let kernels = runtime
        .nodes
        .paint_layer
        .blend
        .as_ref()
        .expect("initialized layer kernels");
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    Blend {
        pipeline: &kernels.resample[usize::from(context.output.port == OutputPort::Albedo)],
        input: base.view(),
        output: resized.view(),
        uniform: uniform.buffer(),
        extra: &[],
    }
    .encode(
        &runtime.device,
        &runtime.queue,
        &mut encoder,
        NodeUniform::new(extent, extent),
    );
    submit(
        runtime,
        context.work,
        encoder,
        &[base.clone(), resized.clone(), uniform.clone()],
    )?;
    Ok(resized)
}

fn low_input(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    base: &Lease,
    uniform: &Lease,
    radius: u32,
) -> Result<Lease> {
    let extent = context.extent;
    let texture = texture_desc(extent, base.texture().format());
    let leases = runtime.allocate(&[
        texture,
        texture,
        AllocationDesc::Buffer { bytes: 128 },
        AllocationDesc::Staging { bytes: 128 },
    ])?;
    let sigma = f64::from(radius) / 3.0;
    let (weights, _) = crate::BlurWeights::gaussian(sigma)?;
    runtime
        .queue
        .write_buffer(leases[2].buffer(), 0, bytemuck::bytes_of(&weights));
    for (axis, input, output) in [(0, base, &leases[0]), (1, &leases[0], &leases[1])] {
        let mut params = NodeUniform::new(extent, extent);
        params.flags = [axis, radius, 1, 0];
        params.parameters[0] = sigma as f32;
        let kernels = runtime
            .nodes
            .paint_layer
            .blend
            .as_ref()
            .expect("initialized layer kernels");
        let mut encoder = runtime.device.create_command_encoder(&Default::default());
        Blend {
            pipeline: &kernels.blur[usize::from(context.output.port == OutputPort::Albedo)],
            input: input.view(),
            output: output.view(),
            uniform: uniform.buffer(),
            extra: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: leases[2].buffer().as_entire_binding(),
            }],
        }
        .encode(&runtime.device, &runtime.queue, &mut encoder, params);
        submit(
            runtime,
            context.work,
            encoder,
            &[
                input.clone(),
                output.clone(),
                uniform.clone(),
                leases[2].clone(),
            ],
        )?;
    }
    Ok(leases[1].clone())
}

fn accumulate(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    base: &Lease,
    strokes: &[PaintStroke],
    boundary: Boundary,
    mut previous: Option<Lease>,
) -> Result<(Option<Lease>, Lease)> {
    let extent = context.extent;
    let MaterialNodeParams::PaintLayer {
        extent: original, ..
    } = context.node.params
    else {
        unreachable!("registered layer")
    };
    let coverage_bytes = u64::from(extent.width) * u64::from(extent.height) * 8;
    let mut scratch = runtime.allocate(&[
        texture_desc(Extent::new(1, 1)?, wgpu::TextureFormat::R32Float),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging {
            bytes: coverage_bytes
                + 2 * UPLOAD_BYTES
                + 64
                + projection_bytes(strokes, extent, original),
        },
    ])?;
    let kernel = runtime
        .nodes
        .paint_layer
        .raster
        .get_or_insert_with(|| PaintKernel::new(&runtime.device));
    let coverage = kernel.prepare_coverage(
        &runtime.device,
        base.texture(),
        scratch[0].texture(),
        extent,
    )?;
    scratch.push(base.clone());
    runtime
        .nodes
        .paint_layer
        .blend
        .get_or_insert_with(|| Kernels::new(&runtime.device));
    let sampled = sample_input(runtime, context, base, &scratch[1], strokes)?;
    let mut projected = runtime.projection_replay(strokes.iter().map(|s| &s.stroke), extent)?;
    let mut lows = BTreeMap::new();
    for (i, stroke) in strokes.iter().enumerate() {
        current(runtime, context.work)?;
        let mut offset = 0;
        loop {
            let mut encoder = runtime.device.create_command_encoder(&Default::default());
            if offset == 0 {
                coverage.initialize(&runtime.queue, &mut encoder, false);
            }
            offset = if stroke.stroke.projected.is_some() {
                projected.as_mut().expect("projected strokes").batch(
                    &runtime.device,
                    &mut encoder,
                    coverage.coverage_buffer(),
                    &stroke.stroke,
                    MaskMode::Replace,
                    offset,
                )?
            } else {
                coverage.batch_with_mode(
                    &runtime.queue,
                    &mut encoder,
                    &stroke.stroke,
                    boundary,
                    offset,
                    MaskMode::Replace,
                )
            };
            submit(runtime, context.work, encoder, &scratch)?;
            if offset == stroke.stroke.point_count() {
                break;
            }
        }
        // Preserve R32 input precision through subsequent strokes and checkpoints.
        let port = context.output.port;
        let wide = wide_accumulation(stroke, port)
            || previous
                .as_ref()
                .is_some_and(|p| p.texture().format() == wgpu::TextureFormat::Rgba32Float);
        let format = if wide {
            wgpu::TextureFormat::Rgba32Float
        } else {
            wgpu::TextureFormat::Rgba16Float
        };
        let next = runtime.allocate(&[texture_desc(extent, format)])?.remove(0);
        let input = previous.as_ref().unwrap_or(base);
        let mut params = NodeUniform::new(extent, extent);
        params.flags[0] = u32::from(previous.is_some());
        params.flags[1] = u32::from(stroke.erase);
        params.flags[3] = u32::from(wide);
        params.reserved[0] = u32::from(port == OutputPort::Height);
        if let Some(source) = stroke.clone {
            params.flags[1] = match source.mode {
                CloneMode::Clone => 2,
                CloneMode::Heal => 3,
            };
            params.flags[2] = u32::from(context.output.port != OutputPort::Height);
            params.parameters[..2].copy_from_slice(&source.offset);
        } else if !stroke.erase {
            let mut value = channel(stroke.paint, port).expect("selected channel");
            if stroke.paint.height_mode != HeightPaintMode::Set {
                params.flags[1] = 4;
                if stroke.paint.height_mode == HeightPaintMode::Lower {
                    value[0] = -value[0];
                }
            }
            params.parameters[..3].copy_from_slice(&value);
        }
        let low = if let Some(radius) = heal_radius(stroke, extent) {
            match lows.entry(radius) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(low_input(runtime, context, &sampled, &scratch[1], radius)?)
                }
            }
        } else {
            &sampled
        };
        let mut encoder = runtime.device.create_command_encoder(&Default::default());
        let kernels = runtime
            .nodes
            .paint_layer
            .blend
            .as_ref()
            .expect("initialized layer kernels");
        Blend {
            pipeline: if wide {
                &kernels.accumulate_scalar_clone
            } else {
                &kernels.accumulate
            },
            input: input.view(),
            output: next.view(),
            uniform: scratch[1].buffer(),
            extra: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: coverage.coverage_buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(sampled.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(low.view()),
                },
            ],
        }
        .encode(&runtime.device, &runtime.queue, &mut encoder, params);
        let mut retained = scratch.clone();
        retained.extend([input.clone(), next.clone(), sampled.clone(), low.clone()]);
        submit(runtime, context.work, encoder, &retained)?;
        rasterized();
        if i + 1 == strokes.len() {
            return Ok((previous, next));
        }
        previous = Some(next);
    }
    unreachable!("nonempty replay")
}

pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    let MaterialNodeParams::PaintLayer {
        strokes,
        boundary,
        opacity,
        blend,
        visible,
        ..
    } = &context.node.params
    else {
        unreachable!("registered layer")
    };
    current(runtime, context.work)?;
    let port = context.output.port;
    if port == OutputPort::BlendMask {
        let mut reduced = None;
        if *visible && *opacity > 0.0 {
            for channel_port in [
                OutputPort::Albedo,
                OutputPort::Height,
                OutputPort::Roughness,
                OutputPort::Metallic,
            ] {
                let Some(edge) = context
                    .node
                    .inputs
                    .iter()
                    .find(|e| Some(e.port) == channel_port.stack_input())
                else {
                    continue;
                };
                if !strokes
                    .iter()
                    .any(|s| s.clone.is_some() || channel(s.paint, channel_port).is_some())
                {
                    continue;
                }
                let replay_context = NodeContext {
                    output: texelith_core::OutputRef {
                        port: channel_port,
                        ..context.output
                    },
                    ..*context
                };
                let base = context.live[&edge.source.into()].clone();
                let full = accumulated(
                    runtime,
                    &replay_context,
                    strokes,
                    *boundary,
                    &base,
                    context.plan.keys[&edge.source.into()],
                )?;
                reduced = Some(material_layer::coverage(
                    runtime,
                    context,
                    reduced,
                    Some(full),
                    true,
                    None,
                )?);
            }
        }
        return material_layer::coverage(runtime, context, reduced, None, false, Some(*opacity));
    }
    // Detail channels (F-6) are never painted: their keys alias below.
    let input = port.stack_input().expect("validated paint channel");
    let edge = context
        .node
        .inputs
        .iter()
        .find(|e| e.port == input)
        .expect("validated layer input");
    let base = context.input_at(input).expect("live layer input");
    // Core has already computed the alias condition, including visibility,
    // zero opacity and per-channel stroke selection, in the material plan.
    if context.plan.keys[&context.output.into()] == context.plan.keys[&edge.source.into()] {
        return Ok(base);
    }
    let full = accumulated(
        runtime,
        context,
        strokes,
        *boundary,
        &base,
        context.plan.keys[&edge.source.into()],
    )?;
    composite(runtime, context, base, full, *opacity, *blend)
}

fn accumulated(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    strokes: &[PaintStroke],
    boundary: Boundary,
    base: &Lease,
    input_key: CacheKey,
) -> Result<Lease> {
    let port = context.output.port;
    let extent = context.extent;
    let slot = (
        context.node.id,
        port.map_kind(),
        extent.width,
        extent.height,
        boundary == Boundary::Repeat,
    );
    let strokes = replay(strokes, port);
    debug_assert!(strokes.iter().any(|s| !s.erase), "unaliased paint channel");
    let digest = checkpoint_digest(&strokes, input_key)?;
    let cached = runtime.nodes.paint_layer.checkpoints.get(&slot);
    let full = if let Some(hit) = cached.filter(|c| c.full_digest == digest) {
        hit.full.clone()
    } else {
        let last = strokes.len() - 1;
        let prefix_digest = checkpoint_digest(&strokes[..last], input_key)?;
        let prefix = cached.and_then(|c| {
            if c.full_digest == prefix_digest {
                Some(Some(c.full.clone()))
            } else if c.prefix_digest == prefix_digest {
                Some(c.prefix.clone())
            } else {
                None
            }
        });
        let (start, previous) = match prefix {
            Some(previous) => {
                prefix_hit();
                (last, previous)
            }
            None => (0, None),
        };
        let (prefix, full) = accumulate(
            runtime,
            context,
            base,
            &strokes[start..],
            boundary,
            previous,
        )?;
        runtime.nodes.paint_layer.checkpoints.insert(
            slot,
            Checkpoints {
                prefix_digest,
                prefix,
                full_digest: digest,
                full: full.clone(),
            },
        );
        full
    };
    Ok(full)
}

pub(super) fn composite(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    base: Lease,
    accumulation: Lease,
    opacity: f32,
    blend: LayerBlend,
) -> Result<Lease> {
    let extent = context.extent;
    let port = context.output.port;
    let format = base.texture().format();
    let mut leases = runtime.allocate(&[
        texture_desc(extent, format),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ])?;
    let kernels = runtime
        .nodes
        .paint_layer
        .blend
        .get_or_insert_with(|| Kernels::new(&runtime.device));
    let mut params = NodeUniform::new(extent, extent);
    params.parameters[0] = opacity;
    // Composite flags match the mode tags in blend.wgsl.
    params.flags[0] = match blend {
        LayerBlend::Normal => 0,
        LayerBlend::Multiply => 1,
        LayerBlend::Screen => 2,
        LayerBlend::Overlay => 3,
        LayerBlend::Add => 4,
    };
    params.flags[1] = u32::from(port != OutputPort::Height);
    params.reserved[0] = u32::from(
        port == OutputPort::Height
            && matches!(context.node.params, MaterialNodeParams::PaintLayer { .. }),
    );
    let clip = context.input_at(texelith_core::InputPort::Clip);
    params.flags[2] = u32::from(clip.is_some());
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    Blend {
        pipeline: if port == OutputPort::Albedo {
            &kernels.color
        } else {
            &kernels.scalar
        },
        input: base.view(),
        output: leases[0].view(),
        uniform: leases[1].buffer(),
        extra: &[
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(accumulation.view()),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(clip.as_ref().unwrap_or(&base).view()),
            },
        ],
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.extend([base, accumulation]);
    leases.extend(clip);
    submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}
