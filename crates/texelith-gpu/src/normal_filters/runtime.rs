use super::*;
use crate::MaterialError;
use crate::normal_filters::DetailCombine;
use crate::{NodeUniform, NormalParameters, PreparedNormal};
use texelith_core::{Boundary, CacheKey, InputPort};
use texelith_core::{MaterialNode, MaterialNodeParams as P};

pub(super) struct NormalState {
    key: CacheKey,
    boundary: Boundary,
    prepared: PreparedNormal,
    // Retain ledger ownership for every texture kept alive by the bind groups.
    input: Lease,
    output: Lease,
}
impl Runtime {
    pub(super) fn normal_from_height(
        &mut self,
        work: &Work,
        input: Lease,
        key: CacheKey,
        extent: Extent,
        source: Extent,
        parameters: &NormalParameters,
    ) -> Result<Lease> {
        if let Some(warmup) = self.normal_warmup.take() {
            let start = self.trace_import.then(Instant::now);
            let pipeline = warmup
                .join()
                .map_err(|_| GpuError("Normal pipeline compilation panicked".into()))??;
            trace_import_stage(start, "normal_warmup_wait");
            let _ = self.executor.normal_pipeline.set(pipeline);
        }
        // A replacement may fit only after allocate evicts the completed state.
        let output = self
            .allocate(&[texture_desc(extent, wgpu::TextureFormat::Rgba16Float)])?
            .remove(0);
        let cached = self.nodes.normal_filters.0.take().filter(|s| {
            s.key == key
                && s.boundary == parameters.boundary
                && s.prepared.is_ready()
                && (parameters.scale_weights.len() == 1 || s.prepared.has_pyramid())
        });
        let hit = cached.is_some();
        let mut state = if let Some(mut state) = cached {
            state
                .prepared
                .reweight(&self.executor, output.texture(), parameters)?;
            state.output = output.clone();
            state
        } else {
            NormalState {
                key,
                boundary: parameters.boundary,
                prepared: PreparedNormal::new(
                    &self.executor,
                    input.texture(),
                    output.texture(),
                    &SourceDescriptor {
                        content_hash: key.0,
                        extent: source,
                        interpretation: texelith_core::InputInterpretation::LinearHeight,
                    },
                    parameters,
                    self.pool.clone(),
                )?,
                input,
                output: output.clone(),
            }
        };
        let passes = if hit {
            Vec::new()
        } else {
            state.prepared.pyramid_passes().to_vec()
        };
        let leases = [state.input.clone(), output.clone()];
        for index in 0..=passes.len() {
            if !self.current(work) {
                return Err(Failure::Cancelled);
            }
            let mut encoder = self.device.create_command_encoder(&Default::default());
            if index < passes.len() {
                passes[index].encode(&mut encoder);
            } else {
                state.prepared.encode(&mut encoder);
            }
            let (fence, done, _) = self.submit(encoder, &leases)?;
            state.prepared.mark_submitted(fence)?;
            self.shared.lock().unwrap().compute_submissions += 1;
            self.wait(&done)?;
            state.prepared.complete(fence, index == passes.len());
            if !self.current(work) {
                return Err(Failure::Cancelled);
            }
        }
        self.nodes.normal_filters.0 = Some(state);
        Ok(output)
    }
}

#[derive(Default)]
pub(super) struct State(
    Option<NormalState>,
    // Detail combine pipelines (F-6), compiled on first use: normal, AO.
    [Option<wgpu::ComputePipeline>; 2],
);
impl State {
    pub(super) fn evict(&mut self) -> bool {
        self.0.take().is_some()
    }
}

/// The final map's detail input (F-6), if the base carries that channel.
pub(super) fn detail_input(node: &MaterialNode) -> Option<&texelith_core::InputEdge> {
    node.inputs
        .get(1)
        .filter(|edge| matches!(edge.port, InputPort::DetailNormal | InputPort::DetailAo))
}

/// Scratch of the combine pass: the uncombined map and the pass uniform.
pub(super) fn detail_scratch(node: &MaterialNode, extent: Extent) -> u64 {
    match detail_input(node) {
        Some(edge) => crate::material::map_bytes(edge.source.port.map_kind(), extent) + 128,
        None => 0,
    }
}

/// Combine a final Normal or AO with the stack's detail channel: RNM in the
/// OpenGL frame for normals (both conventions resolved from the graph), a
/// product for AO. Without a detail input the map is returned as it is.
pub(super) fn combine_detail(
    runtime: &mut Runtime,
    context: &NodeContext<'_>,
    map: Lease,
) -> Result<Lease> {
    let Some(edge) = detail_input(context.node) else {
        return Ok(map);
    };
    let combine = if edge.port == InputPort::DetailNormal {
        DetailCombine::Normal
    } else {
        DetailCombine::Ao
    };
    let detail = context.live[&edge.source.into()].clone();
    let mut params = NodeUniform::new(context.extent, context.extent);
    if combine == DetailCombine::Normal {
        let graph = &context
            .work
            .material
            .as_ref()
            .expect("material work")
            .snapshot
            .graph;
        let directx = |output| -> Result<u32> {
            let convention = graph
                .output_normal_convention(output)?
                .ok_or_else(|| GpuError("missing normal convention".into()))?;
            Ok(u32::from(
                convention == texelith_core::NormalConvention::DirectX,
            ))
        };
        params.flags = [directx(context.output)?, directx(edge.source)?, 0, 0];
    }
    paint_layer::current(runtime, context.work)?;
    let mut leases = runtime.allocate(&[
        texture_desc(context.extent, combine.format()),
        AllocationDesc::Buffer { bytes: 64 },
        AllocationDesc::Staging { bytes: 64 },
    ])?;
    let pipeline = runtime.nodes.normal_filters.1[combine as usize]
        .get_or_insert_with(|| crate::normal_filters::detail_pipeline(&runtime.device, combine));
    let extra = [wgpu::BindGroupEntry {
        binding: 0,
        resource: wgpu::BindingResource::TextureView(detail.view()),
    }];
    let mut encoder = runtime.device.create_command_encoder(&Default::default());
    crate::paint_layer::Blend {
        pipeline,
        input: map.view(),
        output: leases[0].view(),
        uniform: leases[1].buffer(),
        extra: &extra,
    }
    .encode(&runtime.device, &runtime.queue, &mut encoder, params);
    leases.push(map);
    leases.push(detail);
    paint_layer::submit(runtime, context.work, encoder, &leases)?;
    Ok(leases.remove(0))
}

pub(super) fn supports(node: &MaterialNode) -> bool {
    matches!(node.params, P::NormalFromHeight { .. })
}
pub(super) fn scratch(
    node: &MaterialNode,
    extent: Extent,
) -> std::result::Result<u64, MaterialError> {
    Ok(match &node.params {
        P::NormalFromHeight { scale_weights, .. } => {
            crate::normal_filters::scratch_bytes(extent, scale_weights.len())
                .map_err(|e| MaterialError::InvalidRequest(e.to_string()))?
                + detail_scratch(node, extent)
        }
        _ => unreachable!("registered parameters"),
    })
}
pub(super) fn evaluate(runtime: &mut Runtime, context: &NodeContext<'_>) -> Result<Lease> {
    let NodeContext {
        work,
        node,
        extent,
        source_extent,
        ..
    } = *context;
    let input = context.input();
    let normal = match node.params {
        P::NormalFromHeight {
            strength,
            filter,
            ref scale_weights,
            boundary,
            convention,
        } if (crate::NormalParameters {
            strength,
            filter,
            scale_weights: scale_weights.clone(),
            boundary,
            convention,
        })
        .is_legacy() =>
        {
            runtime.material_pass(
                work,
                Pass::Normal { strength },
                input,
                extent,
                source_extent,
            )?
        }
        P::NormalFromHeight {
            strength,
            filter,
            ref scale_weights,
            boundary,
            convention,
        } => runtime.normal_from_height(
            work,
            input,
            context.input_key(),
            extent,
            source_extent,
            &crate::NormalParameters {
                strength,
                filter,
                scale_weights: scale_weights.clone(),
                boundary,
                convention,
            },
        )?,
        _ => unreachable!("registered parameters"),
    };
    combine_detail(runtime, context, normal)
}
