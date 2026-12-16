//! `material` and `export`. Both evaluate on a GPU device created without a
//! display handle and publish through the desktop export coordinator, so each
//! result folder is one export transaction, as in the app.
//!
//! A photo follows the batch pipeline per item: decode, import into a fresh
//! Material document, capture the export recipe, install the typed source and
//! export. A project opens through the app's project IO, uploads its linked
//! sources, bakes a linked model's mesh maps and exports its saved settings.
use super::{
    Console, Decision,
    args::{ExportArgs, MaterialArgs, Preset},
    decide,
    summary::{Item, Summary},
    summary_for,
};
use crate::{
    batch_jobs::{BatchSource, InputSelection},
    controls::Controls,
    export_jobs::{ExportJobs, ExportOptions},
};
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::*;
use texelith_gpu::{ExportStage, GpuWorker, TypedSourceUpload, WorkerEvent};

/// Longest wait for a source upload or a project open.
const OPEN_TIMEOUT: Duration = Duration::from_secs(300);
/// Longest wait for a linked model's mesh-map bake.
const BAKE_TIMEOUT: Duration = Duration::from_secs(900);

fn err(e: impl ToString) -> String {
    e.to_string()
}

/// A GPU device without a window or surface, its worker and the export
/// coordinator. Dropping it stops both threads.
struct Engine {
    device: Arc<wgpu::Device>,
    gpu: Arc<GpuWorker>,
    exports: Option<ExportJobs>,
    adapter: String,
}

impl Engine {
    fn start(name: Option<&str>) -> Result<Self, String> {
        // The same backend choice as the app, including TEXELITH_BACKEND.
        let backends = crate::startup::Config::parse(Vec::<String>::new())?.backends()?;
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let mut adapters: Vec<_> =
            crate::material_ui::block_on(instance.enumerate_adapters(backends))
                .into_iter()
                .filter(|adapter| {
                    name.is_none_or(|name| {
                        adapter
                            .get_info()
                            .name
                            .to_lowercase()
                            .contains(&name.to_lowercase())
                    })
                })
                .collect();
        adapters.sort_by_key(|adapter| match adapter.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            _ => 2,
        });
        let mut rejected = Vec::new();
        let adapter = adapters
            .into_iter()
            .find(|adapter| match crate::startup::validate_adapter(adapter) {
                Ok(()) => true,
                Err(error) => {
                    rejected.push(format!("{}: {error}", adapter.get_info().name));
                    false
                }
            })
            .ok_or_else(|| match (rejected.is_empty(), name) {
                (false, _) => format!("no usable GPU adapter ({})", rejected.join("; ")),
                (true, Some(name)) => format!("no GPU adapter name contains {name:?}"),
                (true, None) => "no GPU adapter found; material and export need a GPU".into(),
            })?;
        let info = adapter.get_info();
        let (device, queue) =
            crate::material_ui::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("Texelith headless device"),
                required_limits: wgpu::Limits {
                    max_texture_dimension_2d: 4096,
                    ..Default::default()
                },
                ..Default::default()
            }))
            .map_err(err)?;
        let device = Arc::new(device);
        let gpu = Arc::new(
            GpuWorker::spawn(device.clone(), Arc::new(queue), Default::default()).map_err(err)?,
        );
        let exports = ExportJobs::spawn(gpu.clone())?;
        Ok(Self {
            device,
            gpu,
            exports: Some(exports),
            adapter: format!("{} ({:?})", info.name, info.backend),
        })
    }

    fn poll(&self) -> Result<(), String> {
        self.device
            .poll(wgpu::PollType::Poll)
            .map(drop)
            .map_err(err)
    }

    /// Drain worker events: report ready sources, fail on anything else.
    fn events(&self, mut ready: impl FnMut([u8; 32])) -> Result<(), String> {
        while let Some(event) = self.gpu.try_event() {
            match event {
                WorkerEvent::SourceReady { content_hash } => ready(content_hash),
                WorkerEvent::BudgetExceeded {
                    budget_bytes,
                    required_bytes,
                } => {
                    return Err(format!(
                        "GPU memory budget exceeded ({required_bytes} of {budget_bytes} bytes)"
                    ));
                }
                WorkerEvent::DeviceLost => return Err("GPU device lost".into()),
                WorkerEvent::Error(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    }

    /// Install one typed source and wait until the worker holds it.
    fn install(&self, upload: TypedSourceUpload) -> Result<(), String> {
        let hash = upload.descriptor.content_hash;
        let started = Instant::now();
        loop {
            match self.gpu.install_typed_source(upload.clone()) {
                Ok(()) => break,
                Err(error) if error.0 == "source upload Busy" => {}
                Err(error) => return Err(error.to_string()),
            }
            self.events(|_| {})?;
            wait(started, OPEN_TIMEOUT, "the source upload")?;
        }
        let mut ready = false;
        while !ready {
            self.poll()?;
            self.events(|content_hash| ready |= content_hash == hash)?;
            wait(started, OPEN_TIMEOUT, "the source upload")?;
        }
        Ok(())
    }

    /// Run the project open the app would run, uploading linked sources.
    fn open_project(&self, c: &mut Controls, path: &Path) -> Result<(), String> {
        c.project_source_quota = Some(self.gpu.source_quota());
        c.open_project_path(path.to_owned());
        let started = Instant::now();
        loop {
            c.poll_project_io();
            c.start_project_upload(&self.gpu);
            self.poll()?;
            let mut acknowledged = Vec::new();
            self.events(|hash| acknowledged.push(hash))?;
            for hash in acknowledged {
                c.ack_project_upload(hash);
            }
            if !c.project_busy() {
                break;
            }
            wait(started, OPEN_TIMEOUT, "the project to open")?;
        }
        c.release_project_upload_pins(&self.gpu);
        let issues = c.project_asset_issues();
        if !issues.is_empty() {
            let files: Vec<_> = issues
                .iter()
                .map(|issue| {
                    format!(
                        "{} ({})",
                        issue.path.display(),
                        if issue.changed { "changed" } else { "missing" }
                    )
                })
                .collect();
            return Err(format!("linked files need attention: {}", files.join(", ")));
        }
        if c.project_path().is_none() || c.session().snapshot().is_none() {
            let feedback = c.project_feedback();
            return Err(if feedback.is_empty() {
                "the project could not be opened".into()
            } else {
                feedback.to_owned()
            });
        }
        Ok(())
    }

    /// Bake a linked model's mesh maps, as the Mix workspace does on open.
    fn bake(&self, c: &Controls) -> Result<bool, String> {
        let (Some(binding), Some(model)) = (c.session().model_binding(), c.projects.model.as_ref())
        else {
            return Ok(false);
        };
        self.gpu
            .bake_model_maps(
                binding.map_key(),
                model.geometry.clone(),
                model.imports.clone(),
            )
            .map_err(err)?;
        let started = Instant::now();
        loop {
            self.poll()?;
            self.events(|_| {})?;
            use texelith_gpu::mesh_maps::ModelBakeStatus;
            match self.gpu.model_bake_status() {
                Some(ModelBakeStatus::Ready { .. }) => return Ok(true),
                Some(ModelBakeStatus::Failed(error)) => {
                    return Err(format!("mesh-map bake failed: {error}"));
                }
                Some(ModelBakeStatus::Cancelled) => return Err("mesh-map bake cancelled".into()),
                Some(ModelBakeStatus::Baking(_)) | None => {}
            }
            wait(started, BAKE_TIMEOUT, "the mesh-map bake")?;
        }
    }

    /// Export one captured set and wait for its transaction to finish.
    fn export(
        &mut self,
        effect: Effect,
        options: ExportOptions,
        console: &mut Console<'_>,
        label: &str,
    ) -> Result<(), String> {
        let exports = self.exports.as_mut().ok_or("export coordinator stopped")?;
        let id = exports.start(effect, options)?;
        let mut last = None;
        loop {
            self.device
                .poll(wgpu::PollType::Poll)
                .map(drop)
                .map_err(err)?;
            let exports = self.exports.as_ref().ok_or("export coordinator stopped")?;
            if let Some(status) = exports.status().filter(|s| s.job_id == id) {
                let step = (status.stage, status.completed_items);
                if last != Some(step) && !status.terminal() {
                    last = Some(step);
                    console.progress(format_args!(
                        "{label}: {} {} ({}/{})",
                        stage_name(status.stage),
                        status.output_name,
                        status.completed_items,
                        status.total_items
                    ));
                }
                if status.terminal() {
                    // The coordinator takes the next job once it is idle.
                    while exports.busy() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    return match status.stage {
                        ExportStage::Completed => Ok(()),
                        ExportStage::Cancelled => Err("export cancelled".into()),
                        _ => Err(status.error.unwrap_or_else(|| "export failed".into())),
                    };
                }
            }
            self.events(|_| {})?;
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The export thread holds a worker handle; stop it first.
        drop(self.exports.take());
        self.gpu.close();
        let _ = self.gpu.join();
    }
}

fn wait(started: Instant, limit: Duration, what: &str) -> Result<(), String> {
    if started.elapsed() > limit {
        return Err(format!("timed out waiting for {what}"));
    }
    std::thread::sleep(Duration::from_millis(1));
    Ok(())
}

fn stage_name(stage: ExportStage) -> &'static str {
    match stage {
        ExportStage::Evaluating => "evaluating",
        ExportStage::Readback => "reading back",
        ExportStage::Encoding => "encoding",
        ExportStage::ReadyToPublish | ExportStage::Publishing => "publishing",
        ExportStage::Completed => "completed",
        ExportStage::Cancelled => "cancelled",
        ExportStage::Failed => "failed",
    }
}

/// A preset ready to select: built in, or read from a file.
enum Selected {
    Builtin(&'static str),
    Custom(Box<ExportPreset>),
}

/// Read a custom export preset: one preset, or a preset library holding one.
fn load_preset(preset: &Preset) -> Result<Selected, String> {
    let path = match preset {
        Preset::Builtin(id) => return Ok(Selected::Builtin(id)),
        Preset::File(path) => path,
    };
    let fail = |error: String| format!("cannot load preset {}: {error}", path.display());
    let value = texelith_io::project_io::read_json(path).map_err(|e| fail(e.to_string()))?;
    let preset = if value.get("presets").is_some() {
        let library: crate::packing_editor::PresetLibrary =
            serde_json::from_value(value).map_err(|e| fail(e.to_string()))?;
        let [preset] = <[ExportPreset; 1]>::try_from(library.presets)
            .map_err(|presets| fail(format!("expected one preset, found {}", presets.len())))?;
        preset
    } else {
        serde_json::from_value(value).map_err(|e| fail(e.to_string()))?
    };
    crate::packing_editor::PresetLibrary {
        version: crate::packing_editor::PRESET_LIBRARY_VERSION,
        presets: vec![preset.clone()],
    }
    .validate()
    .map_err(|error| {
        fail(format!(
            "{error} (custom preset ids start with \"custom-\")"
        ))
    })?;
    Ok(Selected::Custom(Box::new(preset)))
}

/// Apply the requested preset, size and maps to the active document's export.
fn configure(
    c: &mut Controls,
    preset: Option<&Selected>,
    size: Option<u32>,
    maps: Option<&BTreeSet<MapKind>>,
) -> Result<(), String> {
    match preset {
        Some(Selected::Builtin(id)) => c.select_export_preset(id)?,
        Some(Selected::Custom(preset)) => {
            let presets = &mut c.packing_library.library.presets;
            presets.retain(|known| known.profile.id != preset.profile.id);
            presets.push((**preset).clone());
            c.select_export_preset(&preset.profile.id)?;
        }
        None => {}
    }
    if let Some(size) = size {
        c.export_options_mut().size = SizePolicy::Resize {
            width: size,
            height: size,
        };
    }
    if let Some(maps) = maps {
        c.workspace.export_maps = Some(maps.clone());
    }
    Ok(())
}

/// Capture the export through the same command route as the Export panel.
/// Without `rebuild` the document's saved export settings are used as they are.
fn capture(c: &mut Controls, rebuild: bool) -> Result<Effect, String> {
    if rebuild {
        let plan = c.packing_plan()?;
        c.session
            .dispatch(CommandRequest::SetExportSettings { settings: plan })
            .map_err(err)?;
    }
    c.session
        .dispatch(CommandRequest::RequestExport {})
        .map_err(err)?
        .effects
        .into_iter()
        .find(|effect| matches!(effect, Effect::Export { .. }))
        .ok_or_else(|| "the export could not be captured".into())
}

fn options(c: &Controls, destination: &Path, name: &str, replace: bool) -> ExportOptions {
    let current = c.export_options();
    ExportOptions {
        preset: current.preset.clone(),
        size: current.size,
        format: current.format,
        destination: destination.to_owned(),
        material_name: name.to_owned(),
        replace_existing: replace,
    }
}

/// One planned result folder.
struct Planned {
    input: PathBuf,
    /// What the item reads: a decoded photo or a project file.
    source: PathBuf,
    destination: PathBuf,
    name: String,
}

/// Decide every item's fate before the GPU starts, then run the writes.
fn run_items(
    summary: &mut Summary,
    planned: Vec<Planned>,
    adapter: Option<&str>,
    console: &mut Console<'_>,
    mut work: impl FnMut(&mut Engine, &Planned, bool, &mut Console<'_>, &str) -> Result<(), String>,
) -> Result<(), String> {
    std::fs::create_dir_all(&summary.out)
        .map_err(|error| format!("cannot create {}: {error}", summary.out.display()))?;
    let total = planned.len();
    let mut seen = HashSet::new();
    let mut queue = Vec::new();
    let mut items: Vec<Option<Item>> = Vec::with_capacity(total);
    for (index, plan) in planned.iter().enumerate() {
        let item = Item::new(&plan.input, Some(plan.destination.clone()));
        let label = format!("[{}/{total}] {}", index + 1, plan.name);
        if !seen.insert(plan.destination.to_string_lossy().to_lowercase()) {
            console.progress(format_args!("{label}: failed, duplicate result folder"));
            items.push(Some(item.failed(
                "another input writes the same result folder; rename one of them",
            )));
            continue;
        }
        match decide(summary.overwrite, &plan.destination, &mut *console.ask) {
            Decision::Write { replace } => {
                queue.push((index, replace));
                items.push(None);
            }
            Decision::Skip(reason) => {
                console.progress(format_args!("{label}: skipped, {reason}"));
                items.push(Some(item.skipped(reason)));
            }
        }
    }
    if !queue.is_empty() {
        match Engine::start(adapter) {
            Ok(mut engine) => {
                summary.adapter = Some(engine.adapter.clone());
                console.progress(format_args!("GPU: {}", engine.adapter));
                for (index, replace) in queue {
                    let plan = &planned[index];
                    let label = format!("[{}/{total}] {}", index + 1, plan.name);
                    let item = Item::new(&plan.input, Some(plan.destination.clone()));
                    let item = match work(&mut engine, plan, replace, console, &label) {
                        Ok(()) => item.written(),
                        Err(error) => item.failed(error),
                    };
                    match &item.error {
                        Some(error) => console.progress(format_args!("{label}: failed, {error}")),
                        None => console.progress(format_args!(
                            "{label}: written {} files -> {}",
                            item.files.len(),
                            plan.destination.display()
                        )),
                    }
                    items[index] = Some(item);
                }
            }
            Err(error) => {
                for (index, _) in queue {
                    let plan = &planned[index];
                    items[index] = Some(
                        Item::new(&plan.input, Some(plan.destination.clone()))
                            .failed(format!("not started: {error}")),
                    );
                }
                summary.items = items.into_iter().flatten().collect();
                return Err(error);
            }
        }
    }
    summary.items = items.into_iter().flatten().collect();
    Ok(())
}

pub(super) fn run_material(args: &MaterialArgs, console: &mut Console<'_>) -> Summary {
    let mut summary = summary_for("material", &args.common);
    let result = (|| {
        let preset = load_preset(&args.preset)?;
        let selection = if args.input.is_dir() {
            InputSelection::Folder {
                path: args.input.clone(),
                recursive: args.common.recursive,
            }
        } else {
            InputSelection::Files(vec![args.input.clone()])
        };
        let sources = crate::batch_jobs::enumerate(&selection).map_err(|error| {
            format!(
                "no photos to read in {} ({error}; PNG, JPEG and EXR are read)",
                args.input.display()
            )
        })?;
        let planned = sources
            .into_iter()
            .map(|source| plan_photo(args, &summary.out, source))
            .collect::<Result<Vec<_>, String>>()?;
        let intent = if args.seamless {
            MaterialIntent::Tileable
        } else {
            MaterialIntent::UvTexture
        };
        run_items(
            &mut summary,
            planned,
            args.adapter.as_deref(),
            console,
            |engine, plan, replace, console, label| {
                console.progress(format_args!("{label}: decoding"));
                let upload = crate::material_ui::presenter::decode(
                    &plan.source,
                    crate::material_ui::ImportKind::Photo,
                    NormalConvention::OpenGl,
                )
                .map_err(|error| format!("cannot read the photo: {error}"))?;
                let mut c = Controls::new_material();
                c.open_image_with_intent(plan.source.clone(), intent);
                let mut token = None;
                for effect in c.take_effects() {
                    if let Effect::LoadImage { token: id, source } = effect {
                        c.take_path(source);
                        token = Some(id);
                    }
                }
                let token = token.ok_or("the photo import did not start")?;
                c.complete_import(token, upload.descriptor.clone())?;
                c.take_effects();
                configure(&mut c, Some(&preset), args.size, args.maps.as_ref())?;
                let effect = capture(&mut c, true)?;
                let options = options(&c, &plan.destination, &plan.name, replace);
                engine.install(upload)?;
                engine.export(effect, options, console, label)
            },
        )
    })();
    if let Err(error) = result {
        summary.error = Some(error);
    }
    summary
}

fn plan_photo(args: &MaterialArgs, out: &Path, source: BatchSource) -> Result<Planned, String> {
    // `name` is the path below the input folder, with forward slashes.
    let relative = Path::new(&source.name).with_extension("");
    let name = relative
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("photo names must be Unicode text")?
        .to_owned();
    let input = if args.input.is_dir() {
        args.input.join(&source.name)
    } else {
        args.input.clone()
    };
    Ok(Planned {
        input,
        source: source.path,
        destination: out.join(&relative),
        name,
    })
}

pub(super) fn run_export(args: &ExportArgs, console: &mut Console<'_>) -> Summary {
    let mut summary = summary_for("export", &args.common);
    let result = (|| {
        let preset = args.preset.as_ref().map(load_preset).transpose()?;
        let projects = find_projects(&args.input, args.common.recursive)?;
        let planned = projects
            .into_iter()
            .map(|(input, relative)| {
                let name = project_name(&input)?;
                let destination = summary.out.join(relative).join(&name);
                Ok(Planned {
                    source: input.clone(),
                    input,
                    destination,
                    name,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let rebuild = preset.is_some() || args.size.is_some();
        run_items(
            &mut summary,
            planned,
            args.adapter.as_deref(),
            console,
            |engine, plan, replace, console, label| {
                console.progress(format_args!("{label}: opening"));
                let mut c = Controls::new_material();
                engine.open_project(&mut c, &plan.source)?;
                if c.session().model_binding().is_some() {
                    console.progress(format_args!("{label}: baking mesh maps"));
                }
                engine.bake(&c)?;
                configure(&mut c, preset.as_ref(), args.size, None)?;
                let effect = capture(&mut c, rebuild)?;
                let options = options(&c, &plan.destination, &plan.name, replace);
                engine.export(effect, options, console, label)
            },
        )
    })();
    if let Err(error) = result {
        summary.error = Some(error);
    }
    summary
}

/// The project's name: its file name without the project suffix.
pub(super) fn project_name(path: &Path) -> Result<String, String> {
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("project names must be Unicode text")?;
    let lower = file.to_ascii_lowercase();
    let stem = [".texelith.json", ".texelith"]
        .into_iter()
        .find(|suffix| lower.ends_with(suffix))
        .map_or(file, |suffix| &file[..file.len() - suffix.len()]);
    if stem.is_empty() {
        return Err(format!("{} has no name before its suffix", path.display()));
    }
    Ok(stem.to_owned())
}

/// Project files in a folder (sorted), or the one project given. Each comes
/// with its folder relative to the input, so recursive results keep the layout.
pub(super) fn find_projects(
    input: &Path,
    recursive: bool,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if !input.is_dir() {
        if !crate::library::is_project_file(input) {
            return Err(format!(
                "{} is not a Texelith project (.texelith)",
                input.display()
            ));
        }
        return Ok(vec![(input.to_owned(), PathBuf::new())]);
    }
    fn scan(
        folder: &Path,
        relative: &Path,
        recursive: bool,
        depth: usize,
        found: &mut Vec<(PathBuf, PathBuf)>,
    ) -> Result<(), String> {
        if depth > 64 {
            return Err("folder depth limit exceeded".into());
        }
        let entries = std::fs::read_dir(folder)
            .map_err(|error| format!("cannot read {}: {error}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(err)?;
            let kind = entry.file_type().map_err(err)?;
            let path = entry.path();
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() && recursive {
                scan(
                    &path,
                    &relative.join(entry.file_name()),
                    true,
                    depth + 1,
                    found,
                )?;
            } else if kind.is_file() && crate::library::is_project_file(&path) {
                found.push((path, relative.to_owned()));
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    scan(input, Path::new(""), recursive, 0, &mut found)?;
    found.sort();
    if found.is_empty() {
        return Err(format!("no Texelith projects in {}", input.display()));
    }
    Ok(found)
}
