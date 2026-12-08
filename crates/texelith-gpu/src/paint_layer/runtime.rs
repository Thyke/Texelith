use super::*;
use crate::{
    MaterialError, NodeUniform, PaintKernel,
    paint_layer::{Blend, Kernels, prefix_hit, rasterized},
    paint_mask::UPLOAD_BYTES,
};
use std::{borrow::Cow, collections::BTreeMap};
use texelith_core::{
    Boundary, LayerBlend, MaskMode, MaterialNode, MaterialNodeParams, OutputPort, PaintStroke,
    PaintValues, paint_stroke_digest,
};

type Digest = [u8; 32];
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
                (s.erase || paint != PaintValues::default()).then(|| PaintStroke {
                    stroke: s.stroke.clone(),
                    paint,
                    erase: s.erase,
                })
            })
            .collect(),
    )
}

pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    let MaterialNodeParams::PaintLayer {
        strokes,
        visible,
        opacity,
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
    for edge in &node.inputs {
        let port = edge.source.port;
        let count = strokes
            .iter()
            .filter(|s| channel(s.paint, port).is_some())
            .take(2)
            .count();
        if count == 0 {
            continue;
        }
        let output_bpp = if port == OutputPort::Albedo { 8 } else { 4 };
        let accum_bpp = 8 * (count + erases).min(2) as u64;
        // Raster: prior and next RGBA16 accumulations, mask's two f32 lanes,
        // uploads and staging, one dummy texel, blend uniform and staging.
        let raster = pixels
            .checked_mul(accum_bpp + 8 - output_bpp)
            .and_then(|n| n.checked_add(2 * UPLOAD_BYTES + 4 + 128))
            .ok_or(MaterialError::Overflow)?;
        // Composite retains the completed accumulation and its prefix.
        let composite = pixels
            .checked_mul(accum_bpp)
            .and_then(|n| n.checked_add(128))
            .ok_or(MaterialError::Overflow)?;
        peak = peak.max(raster).max(composite);
    }
    Ok(peak)
}

fn current(runtime: &Runtime, work: &Work) -> Result<()> {
    if runtime.current(work) {
        Ok(())
    } else {
        Err(Failure::Cancelled)
    }
}

fn submit(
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

fn accumulate(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    base: &Lease,
    strokes: &[PaintStroke],
    boundary: Boundary,
    mut previous: Option<Lease>,
) -> Result<(Option<Lease>, Lease)> {
    let extent = context.extent;
    let coverage_bytes = u64::from(extent.width) * u64::from(extent.height) * 8;
    let mut scratch = runtime.allocate(&[
        texture_desc(Extent::new(1, 1)?, wgpu::TextureFormat::R32Float),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging {
            bytes: coverage_bytes + 2 * UPLOAD_BYTES + 64,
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
    for (i, stroke) in strokes.iter().enumerate() {
        current(runtime, context.work)?;
        let mut offset = 0;
        loop {
            let mut encoder = runtime.device.create_command_encoder(&Default::default());
            if offset == 0 {
                coverage.initialize(&runtime.queue, &mut encoder, false);
            }
            offset = coverage.batch_with_mode(
                &runtime.queue,
                &mut encoder,
                &stroke.stroke,
                boundary,
                offset,
                MaskMode::Replace,
            );
            submit(runtime, context.work, encoder, &scratch)?;
            if offset == stroke.stroke.points.len() {
                break;
            }
        }
        let next = runtime
            .allocate(&[texture_desc(extent, wgpu::TextureFormat::Rgba16Float)])?
            .remove(0);
        let input = previous.as_ref().unwrap_or(base);
        let mut params = NodeUniform::new(extent, extent);
        params.flags[0] = u32::from(previous.is_some());
        params.flags[1] = u32::from(stroke.erase);
        if !stroke.erase {
            params.parameters[..3].copy_from_slice(
                &channel(stroke.paint, context.output.port).expect("selected channel"),
            );
        }
        let mut encoder = runtime.device.create_command_encoder(&Default::default());
        let kernels = runtime
            .nodes
            .paint_layer
            .blend
            .get_or_insert_with(|| Kernels::new(&runtime.device));
        Blend {
            pipeline: &kernels.accumulate,
            input: input.view(),
            output: next.view(),
            uniform: scratch[1].buffer(),
            extra: wgpu::BindGroupEntry {
                binding: 0,
                resource: coverage.coverage_buffer().as_entire_binding(),
            },
        }
        .encode(&runtime.device, &runtime.queue, &mut encoder, params);
        let mut retained = scratch.clone();
        retained.extend([input.clone(), next.clone()]);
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
        ..
    } = &context.node.params
    else {
        unreachable!("registered layer")
    };
    current(runtime, context.work)?;
    let port = context.output.port;
    let input = port.input_port().expect("validated paint channel");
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
    let extent = context.extent;
    let slot = (
        context.node.id,
        port.map_kind(),
        extent.width,
        extent.height,
        *boundary == Boundary::Repeat,
    );
    let strokes = replay(strokes, port);
    debug_assert!(strokes.iter().any(|s| !s.erase), "unaliased paint channel");
    let digest = paint_stroke_digest(&strokes)?;
    let cached = runtime.nodes.paint_layer.checkpoints.get(&slot);
    let full = if let Some(hit) = cached.filter(|c| c.full_digest == digest) {
        hit.full.clone()
    } else {
        let last = strokes.len() - 1;
        let prefix_digest = paint_stroke_digest(&strokes[..last])?;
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
            &base,
            &strokes[start..],
            *boundary,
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
        .as_ref()
        .expect("completed accumulation");
    let mut params = NodeUniform::new(extent, extent);
    params.parameters[0] = *opacity;
    // Composite flags match the mode tags in blend.wgsl.
    params.flags[0] = match blend {
        LayerBlend::Normal => 0,
        LayerBlend::Multiply => 1,
        LayerBlend::Screen => 2,
        LayerBlend::Overlay => 3,
        LayerBlend::Add => 4,
    };
    params.flags[1] = u32::from(port != OutputPort::Height);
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
        extra: wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(full.view()),
        },
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.extend([base, full]);
    submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}
