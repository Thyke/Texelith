//! Baking a library project: a private session opens it like File > Open,
//! the export coordinator evaluates its final maps on a dedicated GPU worker,
//! and the files are published into the digest-named cache folder. The
//! person's document, GPU worker and export mailbox are never involved.
use super::{
    BAKE_MARKER, BakeJob, BakeProgress, BakePurpose, Baked, hex, normal_path, project_digest,
    project_name,
};
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    export_jobs::{ExportJobs, ExportOptions, FormatChoice},
    workspace::labels::text,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::*;
use texelith_gpu::{ExportStage, GpuConfig, GpuWorker, WorkerEvent};

const PROFILE: &str = "texelith-bake-v1";
/// A project that is still opening after this long is reported as failed.
const OPEN_TIMEOUT: Duration = Duration::from_secs(120);

/// The final maps a bake writes and their files. Height is 16-bit; normal
/// stays 8-bit RGB because that is what a set's normal slot decodes.
pub(crate) const BAKED_MAPS: [(MapKind, &str, ExportFormat); 6] = [
    (MapKind::Albedo, "albedo", ExportFormat::Png8),
    (MapKind::Normal, "normal", ExportFormat::Png8),
    (MapKind::Height, "height", ExportFormat::Png16),
    (MapKind::Roughness, "roughness", ExportFormat::Png8),
    (MapKind::Metallic, "metallic", ExportFormat::Png8),
    (MapKind::Ao, "ao", ExportFormat::Png8),
];

/// One file per final map the graph has, at the project's own resolution,
/// with OpenGL normals.
pub(crate) fn bake_preset(graph: &Graph) -> ExportPreset {
    let present = graph.material_outputs();
    let outputs = BAKED_MAPS
        .iter()
        .filter(|(map, ..)| present.is_some_and(|maps| maps.contains_key(map)))
        .map(|&(map, name, format)| {
            let components: &[Component] = match map {
                MapKind::Albedo | MapKind::Normal => &[Component::R, Component::G, Component::B],
                _ => &[Component::R],
            };
            let transfer = if map == MapKind::Albedo {
                Transfer::Srgb
            } else {
                Transfer::Linear
            };
            PresetOutput {
                name: name.into(),
                format,
                channels: components
                    .iter()
                    .map(|&component| PresetChannelSpec {
                        source: PresetChannelSource::Map {
                            map,
                            component,
                            missing: MissingMap::Error,
                        },
                        invert: false,
                        transfer,
                    })
                    .collect(),
                quantization: Some(IntegerQuantization::default()),
                import_hints: None,
            }
        })
        .collect();
    ExportPreset {
        profile: EngineProfile {
            id: PROFILE.into(),
            revision: 1,
            engine_safe_srgb: true,
            normal_convention: NormalConvention::OpenGl,
        },
        naming: "{map}".into(),
        size: SizePolicy::Keep,
        padding: Boundary::Repeat,
        displacement: DisplacementSettings::default(),
        outputs,
    }
}

/// The maps of a finished bake folder, with the provenance of `source`.
pub(crate) fn baked_maps(folder: &Path, source: &Path, digest: [u8; 32]) -> SurfaceMaps<PathBuf> {
    let mut maps = baked_files(folder);
    maps.provenance = Some(Box::new(SurfaceProvenance {
        flattened_from: None,
        path: normal_path(source).to_string_lossy().into_owned(),
        relative_path: None,
        digest,
    }));
    maps
}

pub(super) fn baked_files(folder: &Path) -> SurfaceMaps<PathBuf> {
    let file = |name: &str| Some(folder.join(format!("{name}.png"))).filter(|p| p.is_file());
    SurfaceMaps {
        coverage: None,
        opacity: None,
        region: None,
        albedo: file("albedo"),
        normal: file("normal").map(|p| (p, NormalConvention::OpenGl)),
        height: file("height"),
        roughness: file("roughness"),
        metallic: file("metallic"),
        ao: file("ao"),
        provenance: None,
    }
}

/// The finished cache folder of `digest`, when one exists.
pub(crate) fn cached(cache: &Path, digest: &[u8; 32]) -> Option<PathBuf> {
    let folder = cache.join(hex(digest));
    folder.join(BAKE_MARKER).is_file().then_some(folder)
}

struct Running {
    job: BakeJob,
    digest: [u8; 32],
    folder: PathBuf,
    staging: PathBuf,
    gpu: Arc<GpuWorker>,
    exports: ExportJobs,
    controls: Box<Controls>,
    exporting: bool,
    started: Instant,
}

impl Running {
    /// Advance the bake; `Some` when the maps are published.
    fn step(&mut self, progress: &mut BakeProgress) -> Result<Option<Baked>, String> {
        if !self.exporting {
            return self.open().map(|()| None);
        }
        let Some(status) = self.exports.status() else {
            return Ok(None);
        };
        progress.done = status.completed_items;
        progress.total = status.total_items;
        if !status.terminal() {
            return Ok(None);
        }
        match status.stage {
            ExportStage::Completed => self.publish().map(Some),
            _ => Err(status
                .error
                .unwrap_or_else(|| text("library-bake-cancelled"))),
        }
    }

    /// Drive the private project open; start the export once it is in.
    fn open(&mut self) -> Result<(), String> {
        let c = &mut self.controls;
        c.poll_project_io();
        c.start_project_upload(&self.gpu);
        while let Some(event) = self.gpu.try_event() {
            match event {
                WorkerEvent::SourceReady { content_hash } => {
                    c.ack_project_upload(content_hash);
                }
                other => return Err(format!("{other:?}")),
            }
        }
        if !c.project_asset_issues().is_empty() {
            return Err(text("library-bake-missing-images"));
        }
        if c.project_busy() {
            return if self.started.elapsed() > OPEN_TIMEOUT {
                Err(text("library-bake-timeout"))
            } else {
                Ok(())
            };
        }
        let Some(snapshot) = c.session().snapshot() else {
            return Err(c.project_feedback().to_owned());
        };
        let plan = bake_preset(&snapshot.graph)
            .bind(&snapshot.graph, &[])
            .map_err(|e| e.to_string())?;
        c.messages.command.clear();
        c.action(UiAction::Request(CommandRequest::SetExportSettings {
            settings: plan,
        }));
        c.action(UiAction::Request(CommandRequest::RequestExport {}));
        let effect = c
            .take_export_effects()
            .into_iter()
            .map(|(effect, _)| effect)
            .find(|effect| matches!(effect, Effect::Export { .. }))
            .ok_or_else(|| c.messages.command.clone())?;
        self.exports.start(
            effect,
            ExportOptions {
                preset: PROFILE.into(),
                size: SizePolicy::Keep,
                format: FormatChoice::Preset,
                destination: self.staging.clone(),
                material_name: project_name(&self.job.source),
                replace_existing: false,
            },
        )?;
        self.exporting = true;
        Ok(())
    }

    /// Mark the staging folder finished and move it into place in one rename.
    fn publish(&mut self) -> Result<Baked, String> {
        let marker = serde_json::json!({
            "schema_version": 1,
            "source": normal_path(&self.job.source),
            "digest": hex(&self.digest),
        });
        std::fs::write(
            self.staging.join(BAKE_MARKER),
            serde_json::to_vec_pretty(&marker).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if self.folder.join(BAKE_MARKER).is_file() {
            // Another bake of the same content finished first.
            let _ = std::fs::remove_dir_all(&self.staging);
        } else {
            let _ = std::fs::remove_dir_all(&self.folder);
            std::fs::rename(&self.staging, &self.folder).map_err(|e| e.to_string())?;
        }
        Ok(Baked {
            maps: baked_maps(&self.folder, &self.job.source, self.digest),
            folder: self.folder.clone(),
        })
    }
}

/// The bake worker's memory budget. It runs beside the person's own worker
/// on the same GPU, so it takes half of the adapter-derived budget (`full`,
/// from `GpuConfig::for_adapter`), never less than the 1 GiB minimum.
pub(crate) fn bake_gpu_config(full: &GpuConfig) -> GpuConfig {
    GpuConfig {
        budget_bytes: (full.budget_bytes / 2).max(texelith_gpu::MIN_BUDGET_BYTES),
        ..full.clone()
    }
}

/// Runs the library's bake queue, one project at a time.
pub(crate) struct Baker {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    config: GpuConfig,
    running: Option<Running>,
    next: u64,
}

impl Baker {
    /// `adapter` is the budget the adapter allows one worker
    /// (`GpuConfig::for_adapter`); the bake worker takes its share of it.
    pub(crate) fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        adapter: &GpuConfig,
    ) -> Self {
        Self {
            device,
            queue,
            config: bake_gpu_config(adapter),
            running: None,
            next: 0,
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn tick(&mut self, c: &mut Controls) {
        if self.running.is_none() {
            c.library.cancel = false;
            if let Some(job) = c.library.queue.pop_front() {
                self.start(c, job);
            }
            return;
        }
        if std::mem::take(&mut c.library.cancel) {
            self.retire(true);
            c.library.running = None;
            c.library.feedback = text("library-bake-cancelled");
            return;
        }
        let run = self.running.as_mut().unwrap();
        let Some((_, progress)) = c.library.running.as_mut() else {
            self.retire(true);
            return;
        };
        let result = run.step(progress);
        let job = run.job.clone();
        match result {
            Ok(None) => {}
            Ok(Some(baked)) => {
                self.retire(false);
                c.library.running = None;
                c.finish_library_bake(job, Ok(baked));
            }
            Err(error) => {
                self.retire(true);
                c.library.running = None;
                c.finish_library_bake(job, Err(error));
            }
        }
    }

    fn start(&mut self, c: &mut Controls, job: BakeJob) {
        let Some(cache) = c.library.cache_root() else {
            c.finish_library_bake(job, Err(text("library-no-folder")));
            return;
        };
        let digest = match project_digest(&job.source, c.library.file_hashes()) {
            Ok(digest) => digest,
            Err(error) => return c.finish_library_bake(job, Err(error)),
        };
        if let Some(folder) = cached(&cache, &digest) {
            let maps = baked_maps(&folder, &job.source, digest);
            return c.finish_library_bake(job, Ok(Baked { folder, maps }));
        }
        let result = (|| {
            std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
            let gpu = Arc::new(
                GpuWorker::spawn(self.device.clone(), self.queue.clone(), self.config.clone())
                    .map_err(|e| e.to_string())?,
            );
            let exports = ExportJobs::spawn(gpu.clone())?;
            let mut controls = Box::new(Controls::new_material());
            controls.open_project_path(job.source.clone());
            self.next += 1;
            Ok::<_, String>(Running {
                job: job.clone(),
                digest,
                folder: cache.join(hex(&digest)),
                staging: cache.join(format!(
                    "{}.partial-{}-{}",
                    hex(&digest),
                    std::process::id(),
                    self.next
                )),
                gpu,
                exports,
                controls,
                exporting: false,
                started: Instant::now(),
            })
        })();
        match result {
            Ok(run) => {
                c.library.running = Some((
                    job.clone(),
                    BakeProgress {
                        name: project_name(&job.source),
                        done: 0,
                        total: 0,
                        background: job.purpose == BakePurpose::Thumbnail,
                    },
                ));
                self.running = Some(run);
            }
            Err(error) => c.finish_library_bake(job, Err(error)),
        }
    }

    /// Stop the private workers; a discarded bake leaves no files behind.
    fn retire(&mut self, discard: bool) {
        let Some(run) = self.running.take() else {
            return;
        };
        let Running {
            gpu,
            exports,
            staging,
            ..
        } = run;
        // Dropping the coordinator cancels its job and stops its thread.
        drop(exports);
        gpu.close();
        std::thread::Builder::new()
            .name("texelith-library-bake-cleanup".into())
            .spawn(move || {
                // Wait for the export thread to release the folder.
                let _ = gpu.join();
                if discard {
                    for _ in 0..50 {
                        if !staging.exists() || std::fs::remove_dir_all(&staging).is_ok() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .ok();
    }
}
