use super::{ImportKind, presenter};
use crate::controls::{Controls, LayerPhotoKind};
use crossbeam_channel::{Receiver, Sender, bounded};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
use texelith_core::*;
use texelith_gpu::*;

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

#[path = "../inspectors/runtime.rs"]
mod inspector_runtime;

// Includes all seven cached 128-square RGBA workspace thumbnails.
pub(crate) const PRESENTATION_RESERVATION: u64 = 224 * 1024 * 1024 + 7 * 128 * 128 * 4;
struct PendingUpload {
    token: ImportToken,
    source: SourceDescriptor,
    convention: NormalConvention,
    layer_photo: Option<LayerPhotoKind>,
}

pub(crate) enum SurfaceImport<T> {
    Group(Vec<GroupImage<T>>),
    Set(Box<SurfaceMaps<T>>),
    Map {
        channel: OutputPort,
        convention: Option<NormalConvention>,
        library_map: Option<OutputPort>,
        item: T,
    },
}

pub(crate) struct GroupImage<T> {
    pub id: AssetId,
    expected: SourceDescriptor,
    convention: NormalConvention,
    pub item: T,
}

impl<T> SurfaceImport<T> {
    pub(crate) fn items(&self) -> impl Iterator<Item = &T> {
        let (maps, single, group) = match self {
            Self::Set(maps) => (Some(maps), None, &[][..]),
            Self::Map { item, .. } => (None, Some(item), &[][..]),
            Self::Group(images) => (None, None, images.as_slice()),
        };
        maps.into_iter()
            .flat_map(|maps| maps.iter().map(|(_, item)| item))
            .chain(single)
            .chain(group.iter().map(|image| &image.item))
    }

    fn try_map<U, E>(
        &self,
        mut f: impl FnMut(OutputPort, NormalConvention, &T) -> Result<U, E>,
    ) -> Result<SurfaceImport<U>, E> {
        Ok(match self {
            Self::Group(images) => SurfaceImport::Group(
                images
                    .iter()
                    .map(|image| {
                        let port = match image.expected.interpretation {
                            InputInterpretation::LinearNormal => OutputPort::Normal,
                            InputInterpretation::LinearHeight => OutputPort::Height,
                            InputInterpretation::SrgbPhoto => OutputPort::Albedo,
                        };
                        Ok(GroupImage {
                            id: image.id,
                            expected: image.expected.clone(),
                            convention: image.convention,
                            item: f(port, image.convention, &image.item)?,
                        })
                    })
                    .collect::<Result<_, E>>()?,
            ),
            Self::Set(maps) => {
                let convention = maps
                    .normal
                    .as_ref()
                    .map(|(_, c)| *c)
                    .unwrap_or(NormalConvention::OpenGl);
                SurfaceImport::Set(Box::new(
                    maps.try_map(|port, item| f(port, convention, item))?,
                ))
            }
            Self::Map {
                channel,
                convention,
                library_map,
                item,
            } => SurfaceImport::Map {
                channel: *channel,
                convention: *convention,
                library_map: *library_map,
                item: f(
                    *channel,
                    convention.unwrap_or(NormalConvention::OpenGl),
                    item,
                )?,
            },
        })
    }
}

type DecodedSurface = SurfaceImport<(PathBuf, TypedSourceUpload)>;

struct SurfaceInstall {
    result: SurfaceImport<(PathBuf, SourceDescriptor)>,
    uploads: VecDeque<(PathBuf, TypedSourceUpload)>,
    uploading_path: Option<PathBuf>,
    /// Maps replaced by a fallback, shown once the import completes.
    warnings: Vec<String>,
}

pub(crate) fn decode_source(
    path: &Path,
    kind: ImportKind,
    convention: NormalConvention,
    imported_scalar: bool,
) -> Result<TypedSourceUpload, String> {
    match presenter::decode(path, kind, convention) {
        Err(error) if imported_scalar && kind == ImportKind::Height => {
            let decoded = texelith_io::decode_path(path, texelith_io::ColorIntent::LinearHeight)
                .map_err(|e| format!("{error} / {e}"))?;
            let pixels = TypedSourcePixels::Rgba8 {
                pixels: decoded.rgba8.into(),
                interpretation: InputInterpretation::LinearHeight,
            };
            let extent = Extent::new(decoded.width, decoded.height).map_err(|e| e.to_string())?;
            let descriptor = pixels.descriptor(extent).map_err(|e| e.to_string())?;
            Ok(TypedSourceUpload { descriptor, pixels })
        }
        result => result,
    }
}

/// Decode one surface map. `prepare_as` names the library channel whose large,
/// gloss, EXR or TIFF files can be converted into the library cache.
fn decode_map(
    path: &Path,
    kind: ImportKind,
    convention: NormalConvention,
    prepare_as: Option<OutputPort>,
    cache: Option<&Path>,
) -> Result<(PathBuf, TypedSourceUpload), String> {
    let Some(channel) = prepare_as else {
        return decode_source(path, kind, convention, true).map(|upload| (path.to_owned(), upload));
    };
    let hint = texelith_io::material_map_name(path);
    if hint.resolution != Some(8192) && !(channel == OutputPort::Roughness && hint.gloss) {
        // Keep ordinary material sets on the usual decode path. The library
        // EXR decoder also accepts ZIP, PIZ and half-float files, and TIFF
        // sources need the same cache conversion for project reopen.
        let ordinary = decode_source(path, kind, convention, true);
        if ordinary.is_ok()
            || !path.extension().is_some_and(|ext| {
                ["exr", "tif", "tiff"]
                    .iter()
                    .any(|format| ext.eq_ignore_ascii_case(format))
            })
        {
            return ordinary.map(|upload| (path.to_owned(), upload));
        }
    }
    let path = texelith_io::prepare_material_set_map(path, channel, cache)
        .map_err(|error| error.to_string())?;
    let upload = decode_source(&path, kind, convention, true)?;
    Ok((path, upload))
}

/// Decode every map of an import. A set whose height map cannot be read
/// derives its height from the albedo instead, and reports the unreadable
/// file in the returned warnings.
fn decode_surface(
    paths: &SurfaceImport<PathBuf>,
    quota: SourceQuota,
    cache: Option<&Path>,
) -> Result<(DecodedSurface, Vec<String>), String> {
    let mut seen = HashSet::new();
    let mut bytes = 0;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let shared_alpha =
        matches!(paths, SurfaceImport::Set(m) if m.opacity.is_some() && m.opacity == m.albedo);
    let mut albedo = None;
    let decoded = paths.try_map(|channel, convention, path| {
        let kind = match channel {
            OutputPort::Albedo => ImportKind::Photo,
            OutputPort::Normal => ImportKind::Normal,
            // Named diffuse/albedo photos use the same transfer as a decal.
            // Numeric masks use the linear height decoder, including PNG16/EXR.
            OutputPort::Mask
                if match paths {
                    SurfaceImport::Set(maps) => maps.albedo.as_ref() == Some(path),
                    _ => crate::controls::detect_map(path).0 == Some(OutputPort::Albedo),
                } =>
            {
                ImportKind::Photo
            }
            _ => ImportKind::Height,
        };
        // The albedo slot is visited first. Keep its decoded pixels for embedded alpha.
        let decoded: Result<_, String> = if shared_alpha && channel == OutputPort::Mask {
            albedo.take().expect("shared alpha has an albedo slot")
        } else {
            let prepare_as = match paths {
                SurfaceImport::Set(_) => Some(channel),
                SurfaceImport::Map { library_map, .. } => *library_map,
                SurfaceImport::Group(_) => None,
            };
            let mut decoded = decode_map(path, kind, convention, prepare_as, cache);
            if let Err(error) = &decoded
                && channel == OutputPort::Height
                && let SurfaceImport::Set(maps) = paths
                && let Some(photo) = maps.albedo.as_ref().filter(|photo| *photo != path)
                && let Ok(derived) =
                    decode_map(photo, kind, convention, Some(OutputPort::Height), cache)
            {
                warnings.push(format!("{}: {error}", path.display()));
                decoded = Ok(derived);
            }
            decoded
        };
        if shared_alpha && channel == OutputPort::Albedo {
            albedo = Some(decoded.clone());
        }
        match decoded {
            Ok((path, upload)) => {
                if seen.insert(upload.descriptor.content_hash) {
                    let extent = upload.descriptor.extent;
                    bytes += u64::from(extent.width) * u64::from(extent.height) * 4;
                    if bytes > quota.max_bytes || seen.len() > quota.max_count {
                        return Err(crate::input_locale::labels::text("native-material-quota"));
                    }
                }
                Ok(Some((path, upload)))
            }
            Err(error) => {
                errors.push(format!("{}: {error}", path.display()));
                Ok(None)
            }
        }
    })?;
    if let SurfaceImport::Group(images) = &decoded {
        for image in images {
            if let Some((path, upload)) = &image.item
                && upload.descriptor != image.expected
            {
                errors.push(format!(
                    "{}: smart material asset identity changed",
                    path.display()
                ));
            }
        }
    }
    if errors.is_empty() {
        let decoded = decoded.try_map(|_, _, item| {
            item.clone()
                .ok_or_else(|| crate::input_locale::labels::text("native-material-missing-map"))
        })?;
        Ok((decoded, warnings))
    } else {
        Err(errors.join("\n"))
    }
}

enum Work {
    Load {
        token: ImportToken,
        path: PathBuf,
        kind: ImportKind,
        convention: NormalConvention,
    },
    LoadSurface {
        token: ImportToken,
        paths: SurfaceImport<PathBuf>,
        quota: SourceQuota,
        cache: Option<PathBuf>,
    },
    Present {
        bundle: CompletedMaterial,
        map: MapKind,
        heatmap: bool,
        /// Mark albedo outside the PBR range (the bundle also carries Metallic).
        validate: bool,
        save: Option<PathBuf>,
    },
    /// PBR range statistics of a lit viewport material (3D and GPU 2D views).
    Validate { material: Arc<CompletedMaterial> },
}
enum Event {
    Validated {
        generation: u64,
        result: Result<texelith_gpu::pbr::albedo_range::AlbedoRangeStats, String>,
    },
    Loaded {
        token: ImportToken,
        result: Result<TypedSourceUpload, String>,
    },
    SurfaceLoaded {
        token: ImportToken,
        result: Result<(DecodedSurface, Vec<String>), String>,
    },
    Presented {
        id: u64,
        generation: u64,
        quality: Quality,
        extent: Extent,
        map: MapKind,
        result: Result<presenter::Presentation, String>,
    },
}
struct Worker {
    send: Sender<Work>,
    recv: Receiver<Event>,
    stop: Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Worker {
    fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        generation: Arc<AtomicU64>,
    ) -> Result<Self, String> {
        let (send, receive) = bounded(1);
        let (events, recv) = bounded(1);
        let (stop, stopped) = bounded(1);
        let trace_import = std::env::var_os("TEXELITH_IMPORT_TIMINGS").is_some();
        let thread = std::thread::Builder::new()
            .name("texelith-material-presentation".into())
            .spawn(move || {
                loop {
                    let work = crossbeam_channel::select! {
                        recv(stopped) -> _ => break,
                        recv(receive) -> result => match result { Ok(work) => work, Err(_) => break },
                    };
                    let event = match work {
                        Work::Load { token, path, kind, convention } => {
                            let _cpu = crate::batch_jobs::memory::reserve();
                            let start = trace_import.then(Instant::now);
                            let result = presenter::decode(&path, kind, convention);
                            if let Some(start) = start {
                                eprintln!("import decode_ms={:.3}", start.elapsed().as_secs_f64() * 1000.);
                            }
                            Event::Loaded { token, result }
                        },
                        Work::LoadSurface { token, paths, quota, cache } => {
                            let _cpu = crate::batch_jobs::memory::reserve();
                            Event::SurfaceLoaded { token, result: decode_surface(&paths, quota, cache.as_deref()) }
                        }
                        Work::Validate { material } => Event::Validated {
                            generation: material.generation,
                            result: presenter::albedo_range_stats(&device, &queue, &material),
                        },
                        Work::Present { bundle, map, heatmap, validate, save } => {
                            let start = trace_import.then(Instant::now);
                            let id = bundle.request_id;
                            let captured = bundle.generation;
                            let quality = bundle.quality;
                            let extent = bundle.extent;
                            let result = if save.is_some() && generation.load(Ordering::Acquire) != captured {
                                Err("Save cancelled: document changed".into())
                            } else {
                                presenter::present_overlay(device.clone(), queue.clone(), bundle, map, presenter::Overlay { heatmap, validate }, save.as_deref(), Some(&generation))
                            };
                            if let Some(start) = start {
                                eprintln!("import presenter request={id} present_ms={:.3}", start.elapsed().as_secs_f64() * 1000.);
                            }
                            Event::Presented { id, generation: captured, quality, extent, map, result }
                        }
                    };
                    crossbeam_channel::select! {
                        recv(stopped) -> _ => break,
                        send(events, event) -> result => if result.is_err() { break },
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            send,
            recv,
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub(crate) struct MaterialIntegration {
    slot_revision: u64,
    requested_mesh_maps: Option<texelith_core::MeshMapKey>,
    inspectors: inspector_runtime::Auxiliary,
    gpu: Arc<GpuWorker>,
    worker: Worker,
    generation: Arc<AtomicU64>,
    next: u64,
    seen: u64,
    seen_gesture: Option<GestureId>,
    seen_stroke: Option<texelith_core::StrokeId>,
    seen_output: Option<OutputRef>,
    active: Option<(u64, u64, MapKind)>,
    ready: bool,
    solid_document_id: Option<u64>,
    source_hash: Option<[u8; 32]>,
    pending_upload: Option<PendingUpload>,
    latest_import: Option<ImportToken>,
    loading_layer_photo: Option<LayerPhotoKind>,
    loading_surface: bool,
    pending_load: Option<Work>,
    decoded: Option<(ImportToken, TypedSourceUpload)>,
    surface: Option<(ImportToken, SurfaceInstall)>,
    convention: NormalConvention,
    heatmap: bool,
    seen_heatmap: bool,
    seen_validate: bool,
    /// A `Work::Validate` is with the presentation worker.
    validating: bool,
    presenting: bool,
    save: Option<(PathBuf, MapKind, u64)>,
    saving: bool,
    texture: Option<egui::TextureHandle>,
    image: Option<egui::ColorImage>,
    map: Option<MapKind>,
    pub last_nonconstant: bool,
    pub status: String,
    pub save_status: String,
    pub error: Option<String>,
    pub publications: u64,
    pub last_id: u64,
    displayed: Option<(u64, Quality, Extent)>,
    metrics: Option<SeamMetrics>,
    #[cfg(any(test, feature = "harness"))]
    started: Instant,
}
impl MaterialIntegration {
    pub fn new(
        gpu: Arc<GpuWorker>,
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
    ) -> Result<Self, String> {
        // The separate presenter is serialized with material work. Its staging buffer,
        // heatmap, scratch and managed display are withheld from the SAME 1 GiB ledger.
        gpu.set_resource_reservations(ResourceReservations {
            viewport_bytes: PRESENTATION_RESERVATION,
            readback_bytes: 0,
        })
        .map_err(|e| e.to_string())?;
        let generation = Arc::new(AtomicU64::new(0));
        let inspectors =
            inspector_runtime::Auxiliary::new(device.clone(), queue.clone(), generation.clone())?;
        let worker = Worker::new(device, queue, generation.clone())?;
        Ok(Self {
            slot_revision: 0,
            requested_mesh_maps: None,
            inspectors,
            gpu,
            worker,
            generation,
            next: 0,
            seen: 0,
            seen_gesture: None,
            seen_stroke: None,
            seen_output: None,
            active: None,
            ready: false,
            solid_document_id: None,
            source_hash: None,
            pending_upload: None,
            latest_import: None,
            loading_layer_photo: None,
            loading_surface: false,
            pending_load: None,
            decoded: None,
            surface: None,
            convention: NormalConvention::OpenGl,
            heatmap: false,
            seen_heatmap: false,
            seen_validate: false,
            validating: false,
            presenting: false,
            save: None,
            saving: false,
            texture: None,
            image: None,
            map: None,
            last_nonconstant: false,
            status: String::new(),
            save_status: String::new(),
            error: None,
            publications: 0,
            last_id: 0,
            displayed: None,
            metrics: None,
            #[cfg(any(test, feature = "harness"))]
            started: Instant::now(),
        })
    }
    pub(crate) fn viewport_mut<'a>(&self, c: &'a mut Controls) -> &'a mut crate::compare::Viewport {
        c.doc_mut()
            .gpu_viewport
            .get_or_insert_with(|| Box::new(crate::compare::Viewport::new(self.gpu.clone())))
    }

    pub(crate) fn with_viewport<R>(
        &self,
        c: &mut Controls,
        operation: impl FnOnce(&mut crate::compare::Viewport, &mut Controls) -> R,
    ) -> R {
        let active = c.active;
        self.viewport_mut(c);
        let mut viewport = c
            .doc_mut()
            .gpu_viewport
            .take()
            .expect("initialized viewport");
        let result = operation(&mut viewport, c);
        if c.active != active {
            viewport.suspended();
        }
        c.docs[active as usize].gpu_viewport = Some(viewport);
        result
    }

    pub fn tick(&mut self, c: &mut Controls) {
        if self.slot_revision != c.slot_revision {
            self.slot_revision = c.slot_revision;
            self.gpu
                .pin_sources(ImportToken(u64::MAX), c.inactive_source_hashes());
            self.inspectors.document_switched();
            self.source_hash = None;
            self.ready = c.session.has_document();
            self.seen_output = None;
            self.heatmap = c.heatmap;
            self.seen = 0;
            self.active = None;
            self.error = None;
            self.image = None;
            self.texture = None;
            self.displayed = None;
            self.metrics = None;
            self.save_status.clear();
            self.status.clear();
            self.solid_document_id = None;
        }
        if self.solid_document_id != Some(c.projects.document_id)
            && c.session()
                .layer_document()
                .and_then(|doc| doc.base_solid())
                .is_some()
        {
            self.solid_document_id = Some(c.projects.document_id);
            self.finish_import(c);
            self.source_hash = None;
            self.texture = None;
            self.image = None;
        }
        self.with_viewport(c, |viewport, c| viewport.tick_assets(c));
        let active = c.active;
        let doc = c.doc_mut();
        if active == crate::controls::DocumentFamily::Mix
            && doc.session.model_binding().is_none()
            && self.requested_mesh_maps.take().is_some()
        {
            self.gpu.cancel_model_bake();
        }
        if let (Some(binding), Some(loaded)) =
            (doc.session.model_binding(), doc.projects.model.as_ref())
        {
            let key = binding.map_key();
            if std::mem::take(&mut doc.workspace.mix.model.cancel_bake) {
                self.gpu.cancel_model_bake();
            }
            let retry = std::mem::take(&mut doc.workspace.mix.model.retry_bake);
            if self.requested_mesh_maps != Some(key) || retry {
                match self
                    .gpu
                    .bake_model_maps(key, loaded.geometry.clone(), loaded.imports.clone())
                {
                    Ok(()) => self.requested_mesh_maps = Some(key),
                    Err(error) => doc.projects.feedback = error.to_string(),
                }
            }
            doc.workspace.mix.model.bake_status = self.gpu.model_bake_status();
        }
        self.inspectors.poll(c);
        self.generation.store(
            c.session().snapshot().map_or(0, |s| s.generation),
            Ordering::Release,
        );
        if let Some(id) = self
            .inspectors
            .cancel_stale(self.generation.load(Ordering::Acquire))
            && self.active.is_some_and(|(active, _, _)| active == id)
        {
            self.active = None;
        }
        for effect in c.take_effects() {
            let layer_photo = LayerPhotoKind::from_effect(&effect);
            match effect {
                Effect::LoadImage { token, source }
                | Effect::LoadDecalImage { token, source }
                | Effect::LoadLayerPhoto { token, source } => {
                    self.clear_import();
                    self.latest_import = Some(token);
                    self.loading_layer_photo = layer_photo;
                    if let Some(path) = c.take_path(source) {
                        self.pending_load = Some(Work::Load {
                            token,
                            path,
                            kind: if layer_photo.is_some() {
                                ImportKind::Photo
                            } else {
                                c.workspace.material.import_kind
                            },
                            convention: c.workspace.material.normal_convention,
                        });
                        self.convention = c.workspace.material.normal_convention;
                        self.error = None;
                        self.status = "Loading... previous material retained".into();
                    } else {
                        self.fail_import(c, token, "Missing image path".into());
                    }
                }
                Effect::LoadGroupAssets { token, files } => {
                    let images = files
                        .into_iter()
                        .map(|(id, file)| {
                            let item = c.take_path(file.source).ok_or_else(|| {
                                crate::input_locale::labels::text("native-material-missing-map")
                            })?;
                            Ok(GroupImage {
                                id,
                                expected: file.expected,
                                convention: file.convention,
                                item,
                            })
                        })
                        .collect::<Result<Vec<_>, String>>();
                    self.load_surface(c, token, images.map(SurfaceImport::Group));
                }
                Effect::LoadMaterialSet { token, files } => {
                    let paths = files
                        .try_map(|_, source| {
                            Ok::<_, std::convert::Infallible>(c.take_path(source.clone()))
                        })
                        .unwrap();
                    let paths = paths
                        .try_map(|_, path| {
                            path.clone().ok_or_else(|| {
                                crate::input_locale::labels::text("native-material-missing-map")
                            })
                        })
                        .map(|paths| SurfaceImport::Set(Box::new(paths)));
                    self.load_surface(c, token, paths);
                }
                Effect::LoadMaterialMap {
                    token,
                    source,
                    channel,
                    convention,
                } => {
                    let library_map = c
                        .library
                        .mask_map_import
                        .filter(|&(pending, _)| pending == token)
                        .and_then(|_| c.library.mask_map_import.take())
                        .map(|(_, port)| port);
                    let paths = c
                        .take_path(source)
                        .map(|item| SurfaceImport::Map {
                            channel,
                            convention,
                            library_map,
                            item,
                        })
                        .ok_or_else(|| {
                            crate::input_locale::labels::text("native-material-missing-map")
                        });
                    self.load_surface(c, token, paths);
                }
                Effect::SavePng {
                    destination,
                    map,
                    generation,
                    ..
                } => {
                    if let Some(path) = c.take_path(destination) {
                        if self.save.is_none() && !self.saving {
                            self.save = Some((path, map, generation));
                            self.save_status = "Saving full-resolution PNG...".into();
                        } else {
                            self.save_status = "A PNG save is already running".into();
                        }
                    }
                }
                Effect::InspectSeams { enabled } => {
                    self.heatmap = enabled;
                    c.heatmap = enabled;
                }
                Effect::OpenProject { .. } => {
                    self.clear_import();
                }
                Effect::SendToMix
                | Effect::LoadModel { .. }
                | Effect::CancelExport { .. }
                | Effect::SaveExportPreset { .. }
                | Effect::SaveProject { .. } => {}
                Effect::Export { .. } => {
                    self.status =
                        "Material export requires the application export coordinator.".into()
                }
            }
        }
        while let Ok(event) = self.worker.recv.try_recv() {
            match event {
                Event::Loaded { token, result } if self.latest_import == Some(token) => {
                    match result {
                        Ok(upload) => self.decoded = Some((token, upload)),
                        Err(error) => self.fail_import(c, token, error),
                    }
                }
                Event::Loaded { .. } => {}
                Event::SurfaceLoaded { token, result } if self.latest_import == Some(token) => {
                    match result {
                        Ok((decoded, warnings)) => {
                            let uploads = decoded.items().cloned().collect();
                            let hashes = decoded
                                .items()
                                .map(|(_, u)| u.descriptor.content_hash)
                                .collect();
                            let result = decoded
                                .try_map(|_, _, (path, upload)| {
                                    Ok::<_, std::convert::Infallible>((
                                        path.clone(),
                                        upload.descriptor.clone(),
                                    ))
                                })
                                .unwrap();
                            self.gpu.pin_sources(token, hashes);
                            self.surface = Some((
                                token,
                                SurfaceInstall {
                                    result,
                                    uploads,
                                    uploading_path: None,
                                    warnings,
                                },
                            ));
                        }
                        Err(error) => self.fail_surface(c, token, error),
                    }
                }
                Event::SurfaceLoaded { .. } => {}
                Event::Validated { generation, result } => {
                    self.validating = false;
                    if let Ok(stats) = result {
                        c.validation = Some(super::Validation { generation, stats });
                    }
                }
                Event::Presented {
                    id,
                    generation,
                    quality,
                    extent,
                    map,
                    result,
                } => {
                    self.presenting = false;
                    self.active = None;
                    match result {
                        Ok(p) => {
                            let was_save = p.saved.is_some();
                            if let Some(path) = p.saved {
                                self.save_status = format!("Saved {}", path.display());
                            }
                            if !was_save
                                && c.session().snapshot().is_some_and(|s| {
                                    s.graph.selected_output_ref().port.map_kind() == map
                                        && self.seen_output == Some(s.graph.selected_output_ref())
                                        && ((s.generation == generation
                                            && self.seen == c.render_revision)
                                            // Finish samples of the same held gesture. Requiring
                                            // the newest generation starves a continuously moving slider.
                                            || (self.seen_gesture.is_some()
                                                && self.seen_gesture == c.session().history().active_gesture)
                                            || (self.seen_stroke.is_some()
                                                && self.seen_stroke == c.session().history().active_stroke))
                                })
                                && self.latest_import.is_none()
                                && !c.project_busy()
                                && !crate::compare::active(c)
                                && self.seen_heatmap == self.heatmap
                                && self.seen_validate == c.validate
                            {
                                let validated = p.validation.is_some();
                                if let Some(stats) = p.validation {
                                    c.validation = Some(super::Validation { generation, stats });
                                }
                                self.last_nonconstant = p.nonconstant;
                                if !self.heatmap && !validated {
                                    c.cache_map_thumbnail(map, generation, &p.image);
                                }
                                self.image = Some(p.image);
                                self.texture = None;
                                self.metrics = p.metrics;
                                self.map = Some(map);
                                self.publications += 1;
                                self.last_id = id;
                                self.displayed = Some((generation, quality, extent));
                                c.note_inspector_evaluation(true);
                                self.status = format!("{} | ready", super::map_label(map));
                            } else if !was_save {
                                // A transient import/project/view change can invalidate a
                                // completion without changing the parameter revision.
                                self.seen = 0;
                            }
                            if was_save {
                                self.seen = 0;
                            }
                        }
                        Err(e) => {
                            self.status = e.clone();
                            self.error = Some(e);
                        }
                    }
                    self.saving = false;
                }
            }
        }
        while let Some(event) = self.gpu.try_event() {
            match event {
                WorkerEvent::SourceReady { content_hash } if c.ack_project_upload(content_hash) => {
                    self.source_hash = Some(content_hash);
                    self.ready = true;
                    self.active = None;
                    self.seen = 0;
                    self.error = None;
                }
                WorkerEvent::SourceReady { content_hash }
                    if self
                        .pending_upload
                        .as_ref()
                        .is_some_and(|p| p.source.content_hash == content_hash) =>
                {
                    let pending = self.pending_upload.take().unwrap();
                    if self.latest_import == Some(pending.token) {
                        if self
                            .surface
                            .as_ref()
                            .is_some_and(|(token, _)| *token == pending.token)
                        {
                            let (_, install) = self.surface.as_mut().unwrap();
                            install.uploading_path = None;
                            if install.uploads.is_empty() {
                                let (_, install) = self.surface.take().unwrap();
                                let result =
                                    c.complete_material_surface(pending.token, install.result);
                                match result {
                                    Ok(()) => {
                                        self.finish_import(c);
                                        if !install.warnings.is_empty() {
                                            Self::warn_derived_height(c, &install.warnings);
                                        }
                                    }
                                    Err(error) => self.fail_surface(c, pending.token, error),
                                }
                                self.gpu.unpin_sources(pending.token);
                            }
                            continue;
                        }
                        let result = if let Some(kind) = pending.layer_photo {
                            c.complete_layer_photo(kind, pending.token, pending.source)
                        } else {
                            c.complete_typed_import(
                                pending.token,
                                pending.source,
                                pending.convention,
                            )
                        };
                        match result {
                            Ok(()) => {
                                if pending.layer_photo.is_none() {
                                    self.source_hash = Some(content_hash);
                                }
                                self.finish_import(c);
                            }
                            Err(e) => self.fail_import(c, pending.token, e),
                        }
                    }
                }
                WorkerEvent::SourceReady { content_hash }
                    if self.source_hash == Some(content_hash) =>
                {
                    self.ready = true;
                    self.active = None;
                    self.seen = 0;
                }
                WorkerEvent::SourceReady { .. } => {}
                other if c.project_upload_pending() => {
                    c.fail_project_upload(format!("{other:?}"));
                }
                other if self.pending_upload.is_some() => {
                    let pending = self.pending_upload.take().unwrap();
                    if let Some((token, install)) = &self.surface
                        && *token == pending.token
                        && let Some(path) = &install.uploading_path
                    {
                        self.fail_surface(
                            c,
                            pending.token,
                            format!("{}: {other:?}", path.display()),
                        );
                    } else {
                        self.fail_import(c, pending.token, format!("{other:?}"));
                    }
                }
                other => {
                    if c.gpu_viewport().is_some_and(|viewport| viewport.busy()) {
                        self.viewport_mut(c).fail(format!("{other:?}"));
                    }
                    self.inspectors.failed(c);
                    c.note_inspector_evaluation(false);
                    self.status = format!(
                        "Material evaluation failed: {other:?}. Previous preview retained."
                    );
                    self.error = Some(self.status.clone());
                    self.active = None;
                    self.saving = false;
                }
            }
        }
        if (!crate::compare::active(c) || self.active.is_some())
            && let Some(bundle) = self.gpu.try_latest_material()
        {
            let bundle = self.inspectors.receive(bundle);
            if let Some(bundle) = bundle {
                let id = bundle.request_id;
                if let Some((expected, _, map)) = self.active
                    && id == expected
                {
                    let save = if self.saving {
                        self.save.take().map(|s| s.0)
                    } else {
                        None
                    };
                    match self.worker.send.try_send(Work::Present {
                        bundle,
                        map,
                        heatmap: self.heatmap && !self.saving,
                        validate: c.validate && map == MapKind::Albedo && !self.saving,
                        save,
                    }) {
                        Ok(()) => self.presenting = true,
                        Err(_) => {
                            self.active = None;
                            self.status = "Presentation busy; retrying".into();
                            self.seen = 0;
                        }
                    }
                } else {
                    drop(bundle);
                    self.active = None;
                }
            } else {
                self.active = None;
            }
        }
        if !self.presenting
            && self.active.is_none()
            && self.pending_upload.is_none()
            && !c.project_upload_pending()
            && let Some(load) = self.pending_load.take()
        {
            match self.worker.send.try_send(load) {
                Ok(()) => {}
                Err(crossbeam_channel::TrySendError::Full(w)) => self.pending_load = Some(w),
                Err(_) => {
                    if let Some(token) = self.latest_import {
                        if self.loading_surface {
                            self.fail_surface(c, token, "Import worker closed".into());
                        } else {
                            self.fail_import(c, token, "Import worker closed".into());
                        }
                    }
                }
            }
        }
        if self.latest_import.is_none() && self.pending_upload.is_none() {
            c.start_project_upload(&self.gpu);
        }
        if self.pending_upload.is_none()
            && !c.project_upload_pending()
            && let Some((token, upload)) = self.decoded.take()
        {
            self.loaded(c, token, Ok(upload));
        }
        if self.pending_upload.is_none() && !c.project_upload_pending() {
            self.upload_surface(c);
        }
        if !self.ready
            || c.project_busy()
            || self.pending_upload.is_some()
            || self.presenting
            || self.active.is_some()
            || self.latest_import.is_some()
            || self.inspectors.busy()
        {
            return;
        }
        if c.model_preview_waits_for_bake() {
            return;
        }
        if crate::compare::active(c) && self.save.is_none() {
            // Update foreground intent first, then use idle compute time for
            // picker/thumbnail work. Map selection is never needed to fill cards.
            self.with_viewport(c, |viewport, c| viewport.tick(c));
            if c.validate
                && !self.validating
                && let Some(material) = c.gpu_viewport().and_then(|v| v.latest_material())
                && material.outputs.contains_key(&MapKind::Albedo)
                && c.validation
                    .is_none_or(|v| v.generation != material.generation)
                && self
                    .worker
                    .send
                    .try_send(Work::Validate { material })
                    .is_ok()
            {
                self.validating = true;
            }
            if !c.gpu_viewport().is_some_and(|viewport| viewport.busy()) {
                self.active = self.inspectors.request(c, &self.gpu, &mut self.next);
                if self.active.is_some() {
                    return;
                }
            }
            return;
        }
        if c.gpu_viewport().is_some_and(|viewport| viewport.busy()) {
            self.seen = 0;
        }
        self.viewport_mut(c).suspended();
        let Some(snapshot) = c.session().snapshot() else {
            return;
        };
        let selected = snapshot.graph.selected_output_ref().port.map_kind();
        let saving = self.save.is_some();
        if !saving
            && self.seen == c.render_revision
            && self.seen_heatmap == self.heatmap
            && self.seen_validate == c.validate
        {
            self.active = self.inspectors.request(c, &self.gpu, &mut self.next);
            return;
        }
        let map = self.save.as_ref().map_or(selected, |s| s.1);
        if self
            .save
            .as_ref()
            .is_some_and(|s| s.2 != snapshot.generation)
        {
            self.save = None;
            self.save_status = "Save cancelled: document changed".into();
            return;
        }
        self.next += 1;
        let quality = if saving {
            Quality::Full
        } else {
            c.render_quality
        };
        let validate = c.validate;
        let metallic = (validate && map == MapKind::Albedo && !saving)
            .then(|| {
                snapshot
                    .graph
                    .material_outputs()?
                    .get(&MapKind::Metallic)
                    .copied()
            })
            .flatten();
        match super::request(snapshot, map, self.next, quality)
            .map(|mut request| {
                // The validator reads metallic beside the albedo it marks.
                if let Some(output) = metallic {
                    request.outputs.insert(MapKind::Metallic, output);
                }
                request
            })
            .and_then(|r| self.gpu.request_material(r).map_err(|e| e.to_string()))
        {
            Ok(()) => {
                self.active = Some((self.next, c.session().snapshot().unwrap().generation, map));
                self.saving = saving;
                self.seen = c.render_revision;
                let history = c.session().history();
                self.seen_gesture = history.active_gesture;
                self.seen_stroke = history.active_stroke;
                self.seen_output =
                    Some(c.session().snapshot().unwrap().graph.selected_output_ref());
                self.seen_heatmap = self.heatmap;
                self.seen_validate = validate;
                self.error = None;
                self.status = format!("Computing {}...", super::map_label(map));
            }
            Err(e) => {
                self.status = e;
                self.seen = c.render_revision;
                self.seen_heatmap = self.heatmap;
                self.seen_validate = validate;
                self.save = None;
            }
        }
    }
    fn clear_import(&mut self) {
        if let Some((token, _)) = self.surface.take() {
            self.gpu.unpin_sources(token);
        }
        self.latest_import = None;
        self.pending_load = None;
        self.decoded = None;
        self.loading_surface = false;
    }

    fn load_surface(
        &mut self,
        c: &mut Controls,
        token: ImportToken,
        paths: Result<SurfaceImport<PathBuf>, String>,
    ) {
        self.clear_import();
        self.latest_import = Some(token);
        self.loading_layer_photo = None;
        self.loading_surface = true;
        self.error = None;
        match paths {
            Ok(paths) => {
                self.pending_load = Some(Work::LoadSurface {
                    token,
                    paths,
                    quota: self.gpu.source_quota(),
                    cache: c.library.cache_root(),
                });
                self.status = crate::input_locale::labels::text("native-material-loading");
            }
            Err(error) => self.fail_surface(c, token, error),
        }
    }

    fn upload_surface(&mut self, c: &mut Controls) {
        let Some((token, install)) = self.surface.as_mut() else {
            return;
        };
        let Some((path, upload)) = install.uploads.pop_front() else {
            return;
        };
        let token = *token;
        match self.gpu.install_typed_source(upload.clone()) {
            Ok(()) => {
                install.uploading_path = Some(path);
                if matches!(
                    install.result,
                    SurfaceImport::Map {
                        channel: OutputPort::Mask,
                        ..
                    } | SurfaceImport::Group(_)
                ) {
                    c.workspace.remember_mask_image(&upload);
                }
                self.pending_upload = Some(PendingUpload {
                    token,
                    source: upload.descriptor,
                    convention: NormalConvention::OpenGl,
                    layer_photo: None,
                });
                self.status = crate::input_locale::labels::text("native-material-uploading");
            }
            Err(e) if e.0 == "source upload Busy" => install.uploads.push_front((path, upload)),
            Err(e) => self.fail_surface(c, token, format!("{}: {e}", path.display())),
        }
    }

    fn finish_import(&mut self, c: &Controls) {
        self.ready = true;
        self.clear_import();
        self.active = None;
        self.seen = 0;
        self.error = None;
        self.generation.store(
            c.session().snapshot().unwrap().generation,
            Ordering::Release,
        );
        self.status = "Preparing material...".into();
    }

    /// Report in the status bar that a set's height came from its albedo.
    fn warn_derived_height(c: &mut Controls, warnings: &[String]) {
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("error", warnings.join("; "));
        let message = crate::workspace::labels::format("material-height-derived", Some(&args));
        c.messages.toast = Some((message, Instant::now()));
    }

    fn fail_surface(&mut self, c: &mut Controls, token: ImportToken, error: String) {
        if self.latest_import == Some(token) {
            let failed = c.fail_import(token);
            self.clear_import();
            if failed {
                let mut args = fluent_bundle::FluentArgs::new();
                args.set("error", error);
                self.status =
                    crate::workspace::labels::format("material-import-failed", Some(&args));
                self.error = Some(self.status.clone());
                c.messages.command.clone_from(&self.status);
            }
        }
    }
    fn loaded(
        &mut self,
        c: &mut Controls,
        token: ImportToken,
        result: Result<TypedSourceUpload, String>,
    ) {
        if self.latest_import != Some(token) {
            return;
        }
        match result {
            Ok(upload) => match self.gpu.install_typed_source(upload.clone()) {
                Ok(()) => {
                    // Admission only queues work. Keep the document/history
                    // and previous source until the matching GPU acknowledgement.
                    self.pending_upload = Some(PendingUpload {
                        token,
                        source: upload.descriptor,
                        convention: self.convention,
                        layer_photo: self.loading_layer_photo,
                    });
                    self.status = "Uploading... previous material retained".into();
                }
                Err(e) if e.0 == "source upload Busy" => {
                    self.decoded = Some((token, upload));
                }
                Err(e) => self.fail_import(c, token, e.to_string()),
            },
            Err(e) => self.fail_import(c, token, e),
        }
    }
    fn fail_import(&mut self, c: &mut Controls, token: ImportToken, error: String) {
        // A newer queued import supersedes this result without consuming its token.
        if self.latest_import == Some(token) {
            self.latest_import = None;
            if c.fail_import(token) {
                self.status = format!("Import failed: {error}. Previous material retained.");
                if matches!(self.loading_layer_photo, Some(LayerPhotoKind::Material)) {
                    c.messages.command.clone_from(&self.status);
                }
            }
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, c: &mut Controls) {
        c.workspace.status.clone_from(&self.status);
        c.workspace.busy = self.active.is_some() || self.presenting || self.latest_import.is_some();
        if !self.save_status.is_empty() {
            c.workspace.status.clone_from(&self.save_status);
        }
        if c.empty_mix() {
            return;
        }
        if c.session().snapshot().is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(crate::theme::LG);
                if ui
                    .button(crate::input_locale::labels::text("native-open-image"))
                    .clicked()
                {
                    c.browse_image();
                }
                ui.weak(crate::input_locale::labels::text("native-drop-hint"));
            });
            return;
        }
        let selected = c
            .session()
            .snapshot()
            .map(|s| s.graph.selected_output_ref().port.map_kind());
        if let Some(map) = selected
            && c.session()
                .view_state()
                .maps
                .get(&map)
                .is_some_and(|state| !state.visible)
        {
            ui.label(crate::workspace::labels::text("map-hidden"));
            let size = ui.available_size().max(egui::vec2(1.0, 1.0));
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, 0.0, crate::workspace::neutral_preview(map));
            return;
        }
        if let Some(m) = self.metrics {
            c.workspace.status = format!(
                "Seam RMS {:.5} | interior {:.5} | ratio {:.3}",
                m.boundary_rms, m.interior_rms, m.ratio
            );
        }
        if self.texture.is_none()
            && let Some(image) = self.image.take()
        {
            self.texture = Some(ui.ctx().load_texture(
                "material-2d",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        if let Some(texture) = &self.texture {
            let tiles = c.session().view_state().tiles.count as usize;
            let available = ui.available_size().max(egui::vec2(1.0, 1.0));
            let size = texture.size_vec2();
            let scale = (available.x / size.x).min(available.y / size.y);
            let fitted = size * scale;
            let canvas = egui::Rect::from_min_size(ui.cursor().min, available);
            let bounds = c.map_canvas_rect(egui::Rect::from_center_size(canvas.center(), fitted));
            let full = bounds.size();
            let top = bounds.min;
            let painter = ui.painter().with_clip_rect(canvas);
            for y in 0..tiles {
                for x in 0..tiles {
                    let cell = full / tiles as f32;
                    let rect = egui::Rect::from_min_size(
                        top + egui::vec2(x as f32 * cell.x, y as f32 * cell.y),
                        cell,
                    );
                    painter.image(
                        texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
            }
            ui.allocate_space(available);
            c.viewport_gestures(ui, egui::Rect::from_min_size(top, full));
        }
    }
    pub(crate) fn viewport_can_sleep(&self, c: &Controls) -> bool {
        crate::compare::active(c)
            && c.gpu_viewport()
                .is_none_or(|viewport| !viewport.needs_frame(c))
            && self.active.is_none()
            && !self.presenting
            && !self.inspectors.busy()
            && self.latest_import.is_none()
            && self.pending_load.is_none()
            && self.pending_upload.is_none()
            && self.save.is_none()
            && !c.project_busy()
            && !c.batch.status.busy
            && !c.export_busy()
    }
    pub(crate) fn import_upload_pending(&self) -> bool {
        self.pending_upload.is_some() || self.loading_surface
    }
    #[cfg(any(test, feature = "harness"))]
    pub fn full_visible(&self) -> bool {
        self.texture.is_some()
            && self
                .displayed
                .is_some_and(|(_, quality, _)| quality == Quality::Full)
            && self.active.is_none()
            && !self.presenting
            && self.ready
    }
    #[cfg(any(test, feature = "harness"))]
    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({"material_demo":true,"publications":self.publications,"last_request_id":self.last_id,"displayed":self.displayed.map(|(generation, quality, extent)| serde_json::json!({"generation":generation,"quality":format!("{quality:?}"),"extent":extent})),"status":self.status,"error":self.error,"presentation_reservation_bytes":PRESENTATION_RESERVATION,"elapsed_seconds":self.started.elapsed().as_secs_f64()})
    }
}
