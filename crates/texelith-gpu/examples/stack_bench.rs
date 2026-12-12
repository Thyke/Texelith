//! Headless layer-stack benchmark for the production session and GPU worker.
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::{
    Boundary, Brush, BrushSample, ChannelSource, ChannelSpec, CommandError, CommandRequest,
    Component, CoreError, EngineProfile, ExportCapture, ExportFormat, ExportOutput, ExportPlan,
    Extent, ImportToken, InputInterpretation, MAX_MATERIAL_NODES, MapKind, MaskMode, MaskSource,
    NodeId, NormalConvention, OpaqueLocator, PaintValues, ParameterAddress, ParameterId,
    ParameterValue, Session, SizePolicy, SourceDescriptor, StrokeId, Transfer,
};
use texelith_gpu::{
    ExportRequest, ExportStage, GpuConfig, GpuWorker, JobId, MaterialRequest, Quality, SourceQuota,
    SourceUpload, WorkerDiagnostics, WorkerEvent, proxy_extent, source_quota,
    viewport_shared::MATERIAL_MAPS,
};

const RUNS: usize = 10;
const TIMEOUT: Duration = Duration::from_secs(45);
const REPORT: &str = "target/stack-bench/report.json";
/// Chosen once from the adapter in `adapter()`; every case worker uses it.
static CONFIG: std::sync::OnceLock<GpuConfig> = std::sync::OnceLock::new();

fn config() -> GpuConfig {
    CONFIG.get().cloned().unwrap_or_default()
}

fn quota() -> SourceQuota {
    source_quota(config().budget_bytes)
}

#[derive(Debug)]
struct Failure {
    first_limit: Option<&'static str>,
    detail: Value,
}

type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    fn unexpected(error: impl std::fmt::Display) -> Self {
        Self {
            first_limit: None,
            detail: json!({"error": error.to_string()}),
        }
    }

    fn limit(name: &'static str, error: impl std::fmt::Display) -> Self {
        Self {
            first_limit: Some(name),
            ..Self::unexpected(error)
        }
    }

    fn command(error: CommandError) -> Self {
        if matches!(
            error,
            CommandError::Core(CoreError::InvalidMaterial(
                "material graph requires 1..=1024 nodes"
            ))
        ) {
            return Self::limit("graph_nodes", error);
        }
        Self::unexpected(error)
    }

    fn worker(error: String, exceeds_source_quota: bool) -> Self {
        if error.starts_with("source upload Busy: immutable export retains source registry")
            || (exceeds_source_quota && error.ends_with("source hash is not installed"))
        {
            Self::limit("source_quota", error)
        } else if error.contains("BudgetExceeded") {
            Self::limit("gpu_pool", error)
        } else {
            Self::unexpected(error)
        }
    }

    fn record(&self) -> Value {
        let mut detail = self.detail.clone();
        detail["first_limit"] = json!(self.first_limit);
        detail
    }
}

fn extent(size: u32) -> Extent {
    Extent {
        width: size,
        height: size,
    }
}

/// Repeatable synthetic RGB photos. Sampling one normalized recipe at both
/// resolutions keeps the input content comparable in the 2K and 4K stacks.
fn photo(size: u32, seed: u32) -> Result<SourceUpload> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let u = x * 1024 / size;
            let v = y * 1024 / size;
            let hash = (u + 31 * v + seed * 7919).wrapping_mul(0x9e37_79b9);
            let coarse = ((u * (seed + 3) + v * (seed + 7)) / 16) % 128;
            let grain = (hash >> 26) & 31;
            let tone = (48 + coarse + grain) as u8;
            pixels.extend([tone, tone ^ (seed as u8 * 7), tone.saturating_sub(23), 255]);
        }
    }
    let descriptor =
        SourceDescriptor::from_rgba8(&pixels, extent(size), InputInterpretation::SrgbPhoto)
            .map_err(Failure::unexpected)?;
    Ok(SourceUpload {
        descriptor,
        pixels: pixels.into(),
    })
}

fn locator(token: ImportToken) -> OpaqueLocator {
    OpaqueLocator(format!("synthetic-photo-{}", token.0))
}

fn document(base: &SourceUpload) -> Result<Session> {
    let mut session = Session::new();
    let token = ImportToken(1);
    session
        .dispatch(CommandRequest::NewFromImage {
            token,
            source: locator(token),
        })
        .map_err(Failure::command)?;
    session
        .complete_material_import(token, base.descriptor.clone())
        .map_err(Failure::command)?;
    Ok(session)
}

fn add_photo(
    session: &mut Session,
    photo: &SourceUpload,
    index: usize,
    masked: bool,
) -> Result<NodeId> {
    let token = ImportToken(index as u64 + 2);
    session
        .dispatch(CommandRequest::AddMaterialLayer {
            token,
            source: locator(token),
        })
        .map_err(Failure::command)?;
    session
        .complete_layer_material_import(token, photo.descriptor.clone())
        .map_err(Failure::command)?;
    let node = session
        .view_state()
        .selected_layer
        .ok_or_else(|| Failure::unexpected("material import did not select its layer"))?;
    if masked {
        session
            .dispatch(CommandRequest::AddMask { node })
            .map_err(Failure::command)?;
        session
            .dispatch(CommandRequest::SetMaskSource {
                node,
                source: MaskSource::Cavities,
            })
            .map_err(Failure::command)?;
    }
    Ok(node)
}

fn add_paint(session: &mut Session, index: usize) -> Result<NodeId> {
    session
        .dispatch(CommandRequest::AddPaintLayer {})
        .map_err(Failure::command)?;
    let node = session
        .view_state()
        .selected_layer
        .ok_or_else(|| Failure::unexpected("paint command did not select its layer"))?;
    for stroke in 0..4 {
        let stroke_id = StrokeId((index * 4 + stroke + 1) as u64);
        let sample = |point| BrushSample {
            uv: [
                0.12 + point as f32 * 0.035,
                0.17 + stroke as f32 * 0.16 + (index % 5) as f32 * 0.025,
            ],
            pressure: 0.75 + 0.07 * (point % 4) as f32,
        };
        for command in [
            CommandRequest::BeginPaintStroke {
                node,
                stroke_id,
                brush: Brush {
                    radius: 0.04,
                    opacity: 0.8,
                    hardness: 0.65,
                    mode: MaskMode::Replace,
                    dynamics: Default::default(),
                },
                paint: PaintValues {
                    color: Some([0.65, 0.3, 0.15]),
                    height: Some(0.35),
                    height_mode: Default::default(),
                    roughness: Some(0.55),
                    metallic: Some(0.2),
                },
                erase: false,
                clone: None,
                sample: sample(0),
            },
            CommandRequest::AppendStroke {
                stroke_id,
                samples: (1..20).map(sample).collect(),
            },
            CommandRequest::CommitStroke { stroke_id },
        ] {
            session.dispatch(command).map_err(Failure::command)?;
        }
    }
    Ok(node)
}

fn wait<T>(label: &str, mut receive: impl FnMut() -> Result<Option<T>>) -> Result<T> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(value) = receive()? {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(Failure::unexpected(format!("{label} timed out")));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

struct Worker {
    gpu: GpuWorker,
    next_id: u64,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Each case has its own pool and completes before the next worker takes the device.
        let _ = self.gpu.join();
    }
}

impl Worker {
    fn event(&self, exceeds_source_quota: bool) -> Result<Option<[u8; 32]>> {
        match self.gpu.try_event() {
            None => Ok(None),
            Some(WorkerEvent::SourceReady { content_hash }) => Ok(Some(content_hash)),
            Some(WorkerEvent::BudgetExceeded {
                budget_bytes,
                required_bytes,
            }) => Err(Failure {
                first_limit: Some("gpu_pool"),
                detail: json!({
                    "error": "BudgetExceeded",
                    "budget_bytes": budget_bytes,
                    "required_bytes": required_bytes,
                }),
            }),
            Some(WorkerEvent::DeviceLost) => Err(Failure::unexpected("device lost")),
            Some(WorkerEvent::Error(error)) => Err(Failure::worker(error.0, exceeds_source_quota)),
        }
    }

    fn upload(&self, source: &SourceUpload) -> Result<()> {
        self.gpu
            .install_source(source.clone())
            .map_err(Failure::unexpected)?;
        let hash = wait("source upload", || self.event(false))?;
        if hash != source.descriptor.content_hash {
            return Err(Failure::unexpected("unexpected source acknowledgement"));
        }
        Ok(())
    }

    fn clear_results(&self) -> Result<()> {
        self.gpu
            .invalidate_result_caches()
            .map_err(Failure::unexpected)?
            .recv_timeout(TIMEOUT)
            .map_err(Failure::unexpected)
    }

    fn id(&mut self) -> JobId {
        self.next_id += 1;
        JobId(self.next_id)
    }

    fn render(&mut self, session: &Session, quality: Quality, over_quota: bool) -> Result<()> {
        let snapshot = session.snapshot().expect("imported benchmark graph");
        let named = snapshot.graph.material_outputs().expect("material outputs");
        let outputs = MATERIAL_MAPS
            .into_iter()
            .map(|map| (map, named[&map]))
            .collect();
        let full_extent = snapshot
            .graph
            .material_output_extent(named[&MapKind::Albedo])
            .map_err(Failure::unexpected)?;
        let target = match quality {
            Quality::Full => full_extent,
            Quality::Proxy => proxy_extent(full_extent).map_err(Failure::unexpected)?,
        };
        let id = self.id();
        let generation = snapshot.generation;
        self.gpu
            .request_material(MaterialRequest {
                job_id: id,
                request_id: id.0,
                snapshot: Arc::new(snapshot),
                outputs,
                extent: target,
                quality,
            })
            .map_err(Failure::unexpected)?;
        let frame = wait("material evaluation", || {
            self.event(over_quota)?;
            Ok(self.gpu.try_latest_material())
        })?;
        if frame.job_id != id
            || frame.request_id != id.0
            || frame.generation != generation
            || frame.extent != target
            || frame.quality != quality
            || frame.outputs.len() != MATERIAL_MAPS.len()
            || !MATERIAL_MAPS
                .iter()
                .all(|map| frame.outputs.contains_key(map))
        {
            return Err(Failure::unexpected("unexpected material bundle"));
        }
        Ok(())
    }

    fn export(
        &mut self,
        capture: &ExportCapture,
        plan: &ExportPlan,
        over_quota: bool,
    ) -> Result<()> {
        let id = self.id();
        self.gpu
            .request_export(
                ExportRequest::new(id, capture.clone(), plan.clone())
                    .map_err(Failure::unexpected)?,
            )
            .map_err(Failure::unexpected)?;
        let mut planes = 0;
        wait("all-map export", || {
            self.event(over_quota)?;
            if let Some(plane) = self.gpu.try_export_plane() {
                let expected = plan
                    .outputs
                    .get(planes)
                    .ok_or_else(|| Failure::unexpected("extra export plane"))?;
                if plane.job_id != id
                    || plane.item_index != planes
                    || plane.output_name != expected.name
                    || plane.pixels.len()
                        != plan.source_extent.width as usize
                            * plan.source_extent.height as usize
                            * expected.channels.len()
                {
                    return Err(Failure::unexpected("unexpected export plane"));
                }
                self.gpu
                    .acknowledge_export(plane, Ok(()))
                    .map_err(Failure::unexpected)?;
                planes += 1;
            }
            let Some(progress) = self.gpu.try_export_progress() else {
                return Ok(None);
            };
            match progress.stage {
                ExportStage::ReadyToPublish if planes == plan.outputs.len() => {
                    self.gpu
                        .begin_export_publication(id)
                        .map_err(Failure::unexpected)?;
                    self.gpu
                        .finish_export(id, Ok(()))
                        .map_err(Failure::unexpected)?;
                    self.gpu.try_export_progress();
                    Ok(Some(()))
                }
                ExportStage::Failed => Err(Failure::worker(
                    progress.error.unwrap_or_else(|| "export failed".into()),
                    over_quota,
                )),
                ExportStage::Cancelled | ExportStage::ReadyToPublish => {
                    Err(Failure::unexpected("export cancelled or incomplete"))
                }
                _ => Ok(None),
            }
        })
    }
}

struct Device {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

impl Device {
    fn worker(&self) -> Result<Worker> {
        Ok(Worker {
            gpu: GpuWorker::spawn(self.device.clone(), self.queue.clone(), config())
                .map_err(Failure::unexpected)?,
            next_id: 0,
        })
    }
}

fn adapter(report: &mut Value) -> Result<Device> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::PRIMARY
    };
    let instance = wgpu::Instance::new(descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(Failure::unexpected)?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err(Failure::unexpected("hardware GPU adapter required"));
    }
    #[cfg(windows)]
    let dedicated_vram_bytes = {
        // Read the DXGI descriptor under wgpu's HAL guard without changing the adapter.
        unsafe {
            adapter
                .as_hal::<wgpu::hal::api::Dx12>()
                .and_then(|hal| hal.raw_adapter().GetDesc2().ok())
                .map(|desc| desc.DedicatedVideoMemory as u64)
        }
    };
    #[cfg(not(windows))]
    let dedicated_vram_bytes: Option<u64> = None;
    report["adapter"] = json!({
        "name": info.name,
        "backend": format!("{:?}", info.backend),
        "driver": info.driver,
        "driver_info": info.driver_info,
        "dedicated_vram_bytes": dedicated_vram_bytes,
        "vram_source": dedicated_vram_bytes.map(|_| "DXGI adapter descriptor"),
    });
    println!("Adapter {}", report["adapter"]);
    let config = GpuConfig::for_adapter(&adapter);
    let limits = source_quota(config.budget_bytes);
    report["pool_budget_bytes"] = json!(config.budget_bytes);
    report["adapter_memory_budget_bytes"] = json!(texelith_gpu::adapter_memory_budget(&adapter));
    report["source_registry_limit_count"] = json!(limits.max_count);
    report["source_registry_limit_bytes"] = json!(limits.max_bytes);
    println!(
        "Pool budget {} MiB, source quota {} MiB / {} sources",
        config.budget_bytes >> 20,
        limits.max_bytes >> 20,
        limits.max_count
    );
    let _ = CONFIG.set(config);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("stack benchmark"),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: 4096,
            ..Default::default()
        },
        ..Default::default()
    }))
    .map_err(Failure::unexpected)?;
    Ok(Device {
        device: Arc::new(device),
        queue: Arc::new(queue),
    })
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn probe(run: impl FnOnce() -> Result<()>) -> Result<Value> {
    let start = Instant::now();
    let result = run();
    let elapsed = ms(start);
    let mut report = match result {
        Ok(()) => json!({"status": "ok"}),
        Err(error) if error.first_limit.is_some() => {
            let mut report = error.record();
            report["status"] = json!("limited");
            report
        }
        Err(error) => return Err(error),
    };
    report["wall_ms"] = json!(elapsed);
    Ok(report)
}

fn sources_report(sources: &[&SourceUpload]) -> Value {
    let bytes = sources
        .iter()
        .map(|source| source.pixels.len() as u64)
        .sum::<u64>();
    json!({
        "distinct_count": sources.len(),
        "raw_bytes": bytes,
        "exceeds_quota": sources.len() > quota().max_count || bytes > quota().max_bytes,
    })
}

fn stats(before: WorkerDiagnostics, after: WorkerDiagnostics) -> Value {
    json!({
        "pool_peak_bytes": after.peak_bytes,
        "cache_hits": after.cache_hits - before.cache_hits,
        "cache_misses": after.cache_misses - before.cache_misses,
        "cache_evictions": after.cache_evictions - before.cache_evictions,
        "compute_submissions": after.submitted - before.submitted,
        "validation_errors": after.validation_errors,
    })
}

fn push(report: &mut Value, case: Value) {
    let label = format!(
        "{} / {} / {} layers / {} px",
        case["scenario"], case["workload"], case["layers"], case["size"]
    );
    if let Some(median) = case["median_ms"].as_f64() {
        println!(
            "{label}  median {median:.2} ms  p95 {:.2} ms  peak {:.1} MiB",
            case["p95_ms"].as_f64().unwrap(),
            case["worker"]["pool_peak_bytes"].as_f64().unwrap() / 1048576.0
        );
    } else {
        println!("{label}  {}", case["outcome"]);
    }
    report["cases"].as_array_mut().unwrap().push(case);
}

enum Workload<'a> {
    ProxyEdit(NodeId, ParameterId),
    Full,
    Export(&'a ExportCapture, &'a ExportPlan),
}

struct Case<'a> {
    scenario: &'static str,
    layers: usize,
    size: u32,
    session: &'a mut Session,
    sources: &'a [&'a SourceUpload],
    workload: Workload<'a>,
}

fn measure(device: &Device, report: &mut Value, case: Case<'_>) -> Result<()> {
    let mut worker = device.worker()?;
    let sources = sources_report(case.sources);
    let over_quota = sources["exceeds_quota"] == true;
    let workload = match case.workload {
        Workload::ProxyEdit(..) => "proxy_edit",
        Workload::Full => "full",
        Workload::Export(..) => "export_all_maps",
    };
    let nodes = case
        .session
        .snapshot()
        .unwrap()
        .graph
        .material_nodes()
        .len();
    let mut result = json!({
        "scenario": case.scenario,
        "workload": workload,
        "layers": case.layers,
        "size": case.size,
        "graph_nodes": nodes,
        "sources": sources,
    });
    for (index, source) in case.sources.iter().enumerate() {
        let upload = probe(|| worker.upload(source))?;
        if upload["status"] == "limited" {
            result["outcome"] = json!({"phase": "upload", "source_index": index, "result": upload});
            result["worker"] = stats(WorkerDiagnostics::default(), worker.gpu.diagnostics());
            push(report, result);
            return Ok(());
        }
    }

    let mut run = |worker: &mut Worker, sample: Option<usize>| match &case.workload {
        Workload::ProxyEdit(node, parameter) => {
            if let Some(sample) = sample {
                case.session
                    .dispatch(CommandRequest::SetParameter {
                        address: ParameterAddress {
                            node: *node,
                            parameter: *parameter,
                        },
                        value: ParameterValue::Float(0.1 + sample as f32 * 0.07),
                        gesture: None,
                    })
                    .map_err(Failure::command)?;
            }
            worker.render(case.session, Quality::Proxy, over_quota)
        }
        Workload::Full => worker.render(case.session, Quality::Full, over_quota),
        Workload::Export(capture, plan) => worker.export(capture, plan, over_quota),
    };
    let warmup = probe(|| run(&mut worker, None))?;
    let before = worker.gpu.diagnostics();
    let mut samples = Vec::with_capacity(RUNS);
    let mut outcome = json!({"phase": "warmup", "result": warmup});
    if outcome["result"]["status"] == "ok" {
        for index in 0..RUNS {
            if !matches!(case.workload, Workload::ProxyEdit(..)) {
                worker.clear_results()?;
            }
            let attempt = probe(|| run(&mut worker, Some(index)))?;
            outcome = json!({"phase": "sample", "index": index, "result": attempt});
            if outcome["result"]["status"] == "limited" {
                break;
            }
            samples.push(outcome["result"]["wall_ms"].as_f64().unwrap());
        }
    }
    if samples.len() == RUNS {
        let mut sorted = samples.clone();
        sorted.sort_by(f64::total_cmp);
        result["median_ms"] = json!((sorted[RUNS / 2 - 1] + sorted[RUNS / 2]) / 2.0);
        result["p95_ms"] = json!(sorted[(95 * RUNS).div_ceil(100) - 1]);
        outcome = json!({"status": "ok"});
    }
    result["warmup"] = warmup;
    result["outcome"] = outcome;
    result["samples_ms"] = json!(samples);
    result["worker"] = stats(before, worker.gpu.diagnostics());
    push(report, result);
    Ok(())
}

fn three_4k(device: &Device, report: &mut Value, sources: [&SourceUpload; 3]) -> Result<()> {
    let mut session = document(sources[0])?;
    add_photo(&mut session, sources[1], 0, false)?;
    let top = add_photo(&mut session, sources[2], 1, false)?;
    let mut worker = device.worker()?;
    let before = worker.gpu.diagnostics();
    let mut steps = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        steps.push(json!({"upload_source": index, "result": probe(|| worker.upload(source))?}));
    }
    steps.push(json!({"phase": "three_sources", "result": probe(|| {
        worker.render(&session, Quality::Full, true)
    })?}));
    session
        .dispatch(CommandRequest::RemoveLayer { node: top })
        .map_err(Failure::command)?;
    steps.push(json!({"phase": "drop_top_layer", "result": probe(|| {
        // This graph is within the quota, but the earlier preload exceeded it.
        worker.render(&session, Quality::Full, true)
    })?}));

    let upload = |worker: &Worker, source: &SourceUpload| -> Result<Value> {
        let before = worker.gpu.diagnostics().queue_submit_ns;
        let mut result = probe(|| worker.upload(source))?;
        result["queue_submit_ns_delta"] = json!(worker.gpu.diagnostics().queue_submit_ns - before);
        Ok(result)
    };
    let reload = upload(&worker, sources[0])?;
    steps.push(json!({"phase": "reload_base_after_drop", "result": reload}));
    steps.push(
        json!({"phase": "two_sources_after_reload", "result": probe(|| {
        worker.render(&session, Quality::Full, reload["status"] == "limited")
    })?}),
    );
    session
        .dispatch(CommandRequest::Undo)
        .map_err(Failure::command)?;
    steps
        .push(json!({"phase": "restore_top_layer_upload", "result": upload(&worker, sources[2])?}));
    steps.push(
        json!({"phase": "three_sources_after_undo", "result": probe(|| {
        worker.render(&session, Quality::Full, true)
    })?}),
    );
    push(
        report,
        json!({
            "scenario": "S-d", "workload": "source_residency", "layers": 2, "size": 4096,
            "sources": sources_report(&sources), "outcome": steps,
            "worker": stats(before, worker.gpu.diagnostics()),
        }),
    );
    Ok(())
}

fn sweep(
    device: &Device,
    report: &mut Value,
    sources: [&SourceUpload; 2],
    quality: Quality,
) -> Result<()> {
    let mut session = document(sources[0])?;
    let mut worker = device.worker()?;
    for source in sources {
        worker.upload(source)?;
    }
    let before = worker.gpu.diagnostics();
    let mut steps = Vec::new();
    for index in 0..MAX_MATERIAL_NODES {
        let graph_build = probe(|| add_photo(&mut session, sources[1], index, true).map(|_| ()))?;
        let nodes = session.snapshot().unwrap().graph.material_nodes().len();
        let outcome = if graph_build["status"] == "limited" {
            json!({"phase": "graph_build", "result": graph_build})
        } else {
            json!({"phase": "material_evaluation", "result": probe(|| {
                worker.render(&session, quality, false)
            })?})
        };
        steps
            .push(json!({"layers_attempted": index + 1, "graph_nodes": nodes, "outcome": outcome}));
        if outcome["result"]["status"] == "limited" {
            push(
                report,
                json!({
                    "scenario": "S-e", "workload": format!("{quality:?}_depth_sweep"),
                    "layers": index, "size": if quality == Quality::Proxy { 1024 } else { 2048 },
                    "sources": sources_report(&sources), "outcome": outcome,
                    "last_successful_layers": index, "first_failed_layers": index + 1,
                    "steps": steps, "worker": stats(before, worker.gpu.diagnostics()),
                }),
            );
            return Ok(());
        }
    }
    Err(Failure::unexpected("depth sweep never reached a limit"))
}

fn export_plan(session: &Session) -> Result<(ExportCapture, ExportPlan)> {
    let snapshot = session.snapshot().unwrap();
    let maps = snapshot.graph.material_outputs().unwrap();
    let outputs = maps
        .iter()
        .map(|(&map, &reference)| {
            let components: &[_] = if matches!(map, MapKind::Albedo | MapKind::Normal) {
                &[Component::R, Component::G, Component::B]
            } else {
                &[Component::R]
            };
            ExportOutput {
                name: format!("{map:?}").to_lowercase(),
                format: ExportFormat::Png8,
                channels: components
                    .iter()
                    .map(|&component| ChannelSpec {
                        source: ChannelSource::Map(reference, component),
                        invert: false,
                        transfer: if map == MapKind::Albedo {
                            Transfer::Srgb
                        } else {
                            Transfer::Linear
                        },
                    })
                    .collect(),
                normal_has_negative_z: false,
                quantization: None,
                import_hints: None,
            }
        })
        .collect();
    let plan = ExportPlan {
        source_extent: extent(4096),
        size: SizePolicy::Keep,
        naming: "{name}_{map}".into(),
        profile: EngineProfile {
            id: "stack-bench".into(),
            revision: 1,
            engine_safe_srgb: true,
            normal_convention: NormalConvention::OpenGl,
        },
        outputs,
        displacement: Default::default(),
        padding: Boundary::Repeat,
    };
    let capture = ExportCapture::new(&snapshot, session.document_revision(), &plan)
        .map_err(Failure::unexpected)?;
    Ok((capture, plan))
}

fn execute(report: &mut Value) -> Result<()> {
    let device = adapter(report)?;
    let base = photo(2048, 0)?;
    for layers in [1, 4, 8, 12] {
        let mut session = document(&base)?;
        let mut top = NodeId(0);
        for index in 0..layers {
            top = add_paint(&mut session, index)?;
        }
        for (size, workload) in [
            (1024, Workload::ProxyEdit(top, ParameterId::LayerOpacity)),
            (2048, Workload::Full),
        ] {
            measure(
                &device,
                report,
                Case {
                    scenario: "S-a",
                    layers,
                    size,
                    session: &mut session,
                    sources: &[&base],
                    workload,
                },
            )?;
        }
    }

    let photos = (1..=8)
        .map(|seed| photo(2048, seed))
        .collect::<Result<Vec<_>>>()?;
    let base_4k = photo(4096, 0)?;
    let mut export_session = None;
    for (scenario, masked) in [("S-b", false), ("S-c", true)] {
        for layers in [2, 4, 8] {
            for document_base in [&base, &base_4k] {
                let sources = std::iter::once(document_base)
                    .chain(photos.iter().take(layers))
                    .collect::<Vec<_>>();
                let mut session = document(document_base)?;
                let mut top = NodeId(0);
                for (index, photo) in photos.iter().take(layers).enumerate() {
                    top = add_photo(&mut session, photo, index, masked)?;
                }
                let size = document_base.descriptor.extent.width;
                if size == 2048 {
                    measure(
                        &device,
                        report,
                        Case {
                            scenario,
                            layers,
                            size: 1024,
                            session: &mut session,
                            sources: &sources,
                            workload: Workload::ProxyEdit(top, ParameterId::HeightOffset),
                        },
                    )?;
                }
                measure(
                    &device,
                    report,
                    Case {
                        scenario,
                        layers,
                        size,
                        session: &mut session,
                        sources: &sources,
                        workload: Workload::Full,
                    },
                )?;
                if masked && layers == 8 && size == 4096 {
                    export_session = Some(session);
                }
            }
        }
    }

    three_4k(
        &device,
        report,
        [&base_4k, &photo(4096, 1)?, &photo(4096, 2)?],
    )?;
    for quality in [Quality::Proxy, Quality::Full] {
        sweep(&device, report, [&base, &photos[0]], quality)?;
    }
    let mut session = export_session.expect("4K S-c stack");
    let (capture, plan) = export_plan(&session)?;
    report["export_maps"] = json!(plan.outputs.iter().map(|map| &map.name).collect::<Vec<_>>());
    let sources = std::iter::once(&base_4k).chain(&photos).collect::<Vec<_>>();
    measure(
        &device,
        report,
        Case {
            scenario: "S-f",
            layers: 8,
            size: 4096,
            session: &mut session,
            sources: &sources,
            workload: Workload::Export(&capture, &plan),
        },
    )
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut report = json!({
        "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "graph_node_limit": MAX_MATERIAL_NODES,
        "successful_samples_per_case": RUNS,
        "cases": [],
        "notes": [
            "Synthetic sRGB inputs. Full 4K uses a 4K variant of the base because full requests must match the document extent. S-b, S-c and S-f retain distinct 2K layer photos.",
            "Proxy timing starts before the Session edit and ends at bundle receipt. Full and export timings use an initial warmup and the worker's result-cache invalidation before each measured request. Source uploads and cache invalidation are outside these timings.",
            "Material requests evaluate the six lit viewport maps without drawing the viewport. S-f uses the export worker to evaluate, pack and read back each named map at 4K without file encoding.",
            "Peak bytes come from the case worker's pool across setup and measurement. They exclude allocations outside the worker pool and are distinct from adapter VRAM. The first surfaced limit is recorded at the failing phase.",
            "The worker does not expose per-pass GPU timestamps. Reported wall time includes scheduling and host polling. P95 uses nearest rank.",
            "S-d uses explicit reload probes with queue-submit time deltas. The worker does not automatically reload evicted sources. S-e shares one layer photo to keep the source registry below its quota while probing graph and GPU pool limits.",
        ],
    });
    let result = execute(&mut report);
    report["completed"] = json!(result.is_ok());
    if let Err(error) = &result {
        report["error"] = error.record();
    }
    std::fs::create_dir_all("target/stack-bench")?;
    std::fs::write(REPORT, serde_json::to_vec_pretty(&report)?)?;
    println!("Report written to {REPORT}");
    result.map_err(|error| error.record().to_string().into())
}
