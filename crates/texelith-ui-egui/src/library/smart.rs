use super::{hex, shaded_tile, write_thumbnail};
use crate::{
    command_adapter::UiAction, controls::Controls, material_ui::ImportKind, workspace::labels::text,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use texelith_core::{
    AssetId, AssetRef, CommandRequest, ImportToken, InputInterpretation, LayerId, MapKind, NodeId,
    NormalConvention, SmartMaterial, SourceDescriptor,
};

pub(super) const SUFFIX: &str = ".texelith-smart";
pub(super) const FOLDER: &str = "Smart materials";

/// Asset-free packages in their library display order.
pub(crate) const BUILTINS: [Builtin; 6] = [
    Builtin {
        id: "dust-in-cavities",
        label: "smart-dust-in-cavities",
        json: include_str!("../../assets/smart/dust-in-cavities.json"),
        png: include_bytes!("../../assets/smart/dust-in-cavities.png"),
    },
    Builtin {
        id: "edge-wear",
        label: "smart-edge-wear",
        json: include_str!("../../assets/smart/edge-wear.json"),
        png: include_bytes!("../../assets/smart/edge-wear.png"),
    },
    Builtin {
        id: "rust-patches",
        label: "smart-rust-patches",
        json: include_str!("../../assets/smart/rust-patches.json"),
        png: include_bytes!("../../assets/smart/rust-patches.png"),
    },
    Builtin {
        id: "moss-in-crevices",
        label: "smart-moss-in-crevices",
        json: include_str!("../../assets/smart/moss-in-crevices.json"),
        png: include_bytes!("../../assets/smart/moss-in-crevices.png"),
    },
    Builtin {
        id: "grime-streaks",
        label: "smart-grime-streaks",
        json: include_str!("../../assets/smart/grime-streaks.json"),
        png: include_bytes!("../../assets/smart/grime-streaks.png"),
    },
    Builtin {
        id: "wet-puddles",
        label: "smart-wet-puddles",
        json: include_str!("../../assets/smart/wet-puddles.json"),
        png: include_bytes!("../../assets/smart/wet-puddles.png"),
    },
];

pub(crate) struct Builtin {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    json: &'static str,
    png: &'static [u8],
}

impl Builtin {
    fn load(&self) -> Result<SmartMaterial, String> {
        let manifest =
            load_manifest(texelith_io::project_io::parse_json(self.json.as_bytes()).map_err(err)?)?;
        if !manifest.assets.is_empty() {
            return Err("Built-in smart materials must be asset-free".into());
        }
        Ok(manifest)
    }

    pub(crate) fn thumbnail(&self) -> Result<egui::ColorImage, texelith_io::IoError> {
        let image = texelith_io::decode_bytes(self.png, texelith_io::ColorIntent::PhotoSrgb)?;
        Ok(egui::ColorImage::from_rgba_unmultiplied(
            [image.width as usize, image.height as usize],
            &image.rgba8,
        ))
    }
}

fn builtin_manifests() -> &'static [Result<SmartMaterial, String>; BUILTINS.len()] {
    static MANIFESTS: std::sync::OnceLock<[Result<SmartMaterial, String>; BUILTINS.len()]> =
        std::sync::OnceLock::new();
    MANIFESTS.get_or_init(|| BUILTINS.map(|builtin| builtin.load()))
}

pub(crate) fn builtin_index(id: &str) -> Option<usize> {
    BUILTINS.iter().position(|builtin| builtin.id == id)
}

pub(crate) fn builtin_manifest(index: usize) -> Result<&'static SmartMaterial, &'static str> {
    builtin_manifests()[index].as_ref().map_err(String::as_str)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn load_manifest(value: serde_json::Value) -> Result<SmartMaterial, String> {
    let manifest: SmartMaterial = serde_json::from_value(value).map_err(err)?;
    manifest.validate().map_err(err)?;
    Ok(manifest)
}

/// Resolve the actual file before opening it, including directory symlinks.
pub(super) fn package_file(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = fs::canonicalize(root.join(relative)).map_err(err)?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!("Invalid package file: {relative}"));
    }
    Ok(path)
}

pub(super) fn verify(
    path: &Path,
    source: &SourceDescriptor,
    convention: NormalConvention,
) -> Result<(), String> {
    let kind = match source.interpretation {
        InputInterpretation::SrgbPhoto => ImportKind::Photo,
        InputInterpretation::LinearHeight => ImportKind::Height,
        InputInterpretation::LinearNormal => ImportKind::Normal,
    };
    let decoded = crate::material_ui::decode_source(path, kind, convention, true)?;
    if decoded.descriptor != *source {
        return Err(format!(
            "{}: smart material asset identity changed",
            path.display()
        ));
    }
    Ok(())
}

pub(crate) struct Loaded {
    manifest: SmartMaterial,
    paths: BTreeMap<AssetId, PathBuf>,
    pub(super) thumb: egui::ColorImage,
}

pub(super) fn load(folder: &Path) -> Result<Loaded, String> {
    let root = fs::canonicalize(folder).map_err(err)?;
    let value =
        texelith_io::project_io::read_json(&package_file(&root, "smart.json")?).map_err(err)?;
    let manifest = load_manifest(value)?;
    let sources = manifest.group.smart_sources();
    let mut paths = BTreeMap::new();
    for asset in &manifest.assets {
        let (source, convention) = sources
            .iter()
            .copied()
            .find(|(s, _)| {
                s.content_hash == asset.decoded_hash && s.interpretation == asset.interpretation
            })
            .ok_or("Missing group image")?;
        let path = package_file(&root, &asset.relative_path)?;
        verify(&path, source, convention)?;
        paths.insert(asset.id, path);
    }
    let thumb = super::read_image(
        &package_file(&root, "thumb.png")?,
        texelith_io::ColorIntent::PhotoSrgb,
    )
    .ok_or("Invalid smart material thumbnail")?;
    Ok(Loaded {
        manifest,
        paths,
        thumb: crate::workspace::thumbnail_sized(&thumb, super::THUMB_SIZE),
    })
}

pub(super) fn scan_item(path: PathBuf) -> super::scan::ScannedItem {
    let _memory = crate::batch_jobs::memory::reserve_background();
    let (name, warning, thumb) = match load(&path) {
        Ok(loaded) => (loaded.manifest.name, None, Some(loaded.thumb)),
        Err(error) => (
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Some(error),
            None,
        ),
    };
    super::scan::ScannedItem {
        name,
        path,
        kind: super::ItemKind::Smart { warning },
        thumb,
    }
}

pub(super) fn rename_manifest(folder: &Path, name: &str) -> Result<(), String> {
    use std::io::Write;

    let root = fs::canonicalize(folder).map_err(err)?;
    let path = package_file(&root, "smart.json")?;
    let mut manifest = load_manifest(texelith_io::project_io::read_json(&path).map_err(err)?)?;
    manifest.name = name.into();
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(err)?;
    let temp = root.join(".rename-smart.json");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(err)?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, &path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(err)
}

pub(crate) struct Save {
    root: PathBuf,
    manifest: SmartMaterial,
    sources: Vec<PathBuf>,
    albedo: egui::ColorImage,
    height: Option<egui::ColorImage>,
}

impl Save {
    fn write(mut self) -> Result<String, String> {
        self.manifest.validate().map_err(err)?;
        fs::create_dir_all(&self.root).map_err(err)?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stage = loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = self.root.join(format!(".smart-{}-{n}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(err(e)),
            }
        };
        let result = self.publish(&stage);
        if result.is_err() {
            let _ = fs::remove_dir_all(stage);
        }
        result
    }

    fn publish(&mut self, stage: &Path) -> Result<String, String> {
        copy_assets(stage, &self.manifest.assets, &self.sources)?;
        let mut tile = shaded_tile(&self.albedo, self.height.as_ref());
        let [w, h] = tile.size;
        if w.max(h) < super::THUMB_SIZE {
            let scaled = |n: usize| (n * super::THUMB_SIZE).div_ceil(w.max(h));
            let size = [scaled(w), scaled(h)];
            let pixels = (0..size[0] * size[1])
                .map(|i| {
                    let x = (i % size[0]) * w / size[0];
                    let y = (i / size[0]) * h / size[1];
                    tile.pixels[y * w + x]
                })
                .collect();
            tile = egui::ColorImage::new(size, pixels);
        }
        write_thumbnail(&stage.join("thumb.png"), &tile)?;
        let base = self.manifest.name.clone();
        for index in 1u64.. {
            let name = if index == 1 {
                base.clone()
            } else {
                format!("{base} ({index})")
            };
            let folder = self.root.join(format!("{name}{SUFFIX}"));
            if folder.try_exists().map_err(err)? {
                continue;
            }
            self.manifest.name.clone_from(&name);
            let bytes = serde_json::to_vec_pretty(&self.manifest).map_err(err)?;
            fs::write(stage.join("smart.json"), bytes).map_err(err)?;
            // Verify the copied bytes with the same decoders as the library scan.
            load(stage)?;
            match fs::rename(stage, &folder) {
                Ok(()) => return Ok(name),
                Err(_) if folder.exists() => continue,
                Err(error) => return Err(err(error)),
            }
        }
        unreachable!()
    }
}

pub(super) fn copy_assets(
    stage: &Path,
    assets: &[AssetRef],
    sources: &[PathBuf],
) -> Result<(), String> {
    fs::create_dir(stage.join("assets")).map_err(err)?;
    for (asset, source) in assets.iter().zip(sources) {
        let destination = stage.join(&asset.relative_path);
        if !destination.exists() {
            fs::copy(source, destination).map_err(err)?;
        }
    }
    Ok(())
}

pub(crate) enum Job {
    MaskSave(Box<super::masks::Save>),
    MaskOpen(PathBuf, NodeId, u64, ImportToken),
    Save(Box<Save>),
    Open(PathBuf),
    /// Identify the maps of the Quick ground template's sets (A-1).
    QuickGround(Box<super::templates::Decode>),
}

pub(crate) enum Reply {
    MaskSaved,
    MaskOpened(Box<super::masks::Loaded>, NodeId, u64, ImportToken),
    Saved(String),
    Opened(Box<Loaded>),
    QuickGround(Box<super::templates::Decoded>),
}

impl Job {
    pub(crate) fn run(self) -> Result<Reply, String> {
        match self {
            Self::QuickGround(job) => job
                .run()
                .map(|decoded| Reply::QuickGround(Box::new(decoded))),
            Self::MaskSave(save) => save.write().map(|()| Reply::MaskSaved),
            Self::MaskOpen(path, node, revision, token) => super::masks::load(&path)
                .map(|loaded| Reply::MaskOpened(Box::new(loaded), node, revision, token)),
            Self::Save(save) => save.write().map(Reply::Saved),
            Self::Open(path) => load(&path).map(|package| Reply::Opened(Box::new(package))),
        }
    }
}

struct Apply {
    path: PathBuf,
    token: ImportToken,
    generation: u64,
    above: Option<NodeId>,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) naming: Option<(NodeId, u64, String)>,
    pub(crate) saved: Option<String>,
    builtin_textures: [Option<egui::TextureHandle>; BUILTINS.len()],
    pending: Option<crate::io_worker::IoRequest>,
    result: Option<crossbeam_channel::Receiver<Result<Reply, String>>>,
    apply: Option<Apply>,
}

impl State {
    pub(crate) fn busy(&self) -> bool {
        self.result.is_some()
    }

    pub(super) fn queue(&mut self, job: Job) -> Result<(), String> {
        if self.busy() {
            return Err(text("smart-busy"));
        }
        self.saved = None;
        let (reply, result) = crossbeam_channel::bounded(1);
        self.pending = Some(crate::io_worker::IoRequest::Smart { job, reply });
        self.result = Some(result);
        Ok(())
    }
}

impl Controls {
    pub(crate) fn builtin_smart_texture(
        &mut self,
        ctx: &egui::Context,
        index: usize,
    ) -> Option<egui::TextureId> {
        let texture = &mut self.library.smart.builtin_textures[index];
        if texture.is_none() {
            let builtin = &BUILTINS[index];
            *texture = Some(ctx.load_texture(
                builtin.id,
                builtin.thumbnail().ok()?,
                egui::TextureOptions::LINEAR,
            ));
        }
        texture.as_ref().map(egui::TextureHandle::id)
    }

    pub(crate) fn insert_builtin_smart(
        &mut self,
        index: usize,
        above: Option<NodeId>,
    ) -> Result<(), String> {
        if self.library.smart.busy() {
            return Err(text("smart-busy"));
        }
        let mut manifest = builtin_manifest(index)?.clone();
        if self.session.model_binding().is_some() && BUILTINS[index].id == "edge-wear" {
            manifest.group.use_mesh_curvature();
        }
        // Built-ins were authored on the 2 m plane tile; keep their look in
        // metres on this surface (A-1).
        manifest
            .group
            .assume_world_scale(texelith_core::PLANE_TILE_METRES);
        let token = self.next_library_token();
        let above = above.or(self.session.view_state().selected_layer);
        self.insert_smart(manifest, BTreeMap::new(), token, above);
        if self.messages.command.is_empty() {
            self.library.smart.saved = None;
            Ok(())
        } else {
            Err(self.messages.command.clone())
        }
    }

    fn insert_smart(
        &mut self,
        mut manifest: SmartMaterial,
        paths: BTreeMap<AssetId, PathBuf>,
        token: ImportToken,
        above: Option<NodeId>,
    ) {
        // World-scale masks keep their feature sizes in metres on this
        // surface; packages saved before A-1 have none and stay unchanged.
        let model = self.session.model_binding().is_some();
        manifest
            .group
            .calibrate_world_scale(self.surface_tile_metres(), model);
        let files: BTreeMap<_, _> = paths
            .into_iter()
            .map(|(id, path)| (id, self.locator(path)))
            .collect();
        self.action(UiAction::Request(CommandRequest::InsertGroup {
            token,
            assets: manifest.assets,
            group: Box::new(manifest.group),
            above,
            files: files.clone(),
        }));
        if self.batch.interactive_import != Some(token) {
            for locator in files.into_values() {
                self.take_path(locator);
            }
            if self.messages.command.is_empty() {
                self.expand_inserted_group();
            }
        }
    }

    pub(crate) fn save_smart(&mut self, node: NodeId, name: &str) -> Result<(), String> {
        let name = name.trim();
        if !SmartMaterial::valid_name(name) {
            return Err(text("smart-invalid-name"));
        }
        let root = self
            .library
            .default_folder
            .as_ref()
            .ok_or_else(|| text("library-no-folder"))?
            .join(FOLDER);
        let mut group = self
            .session
            .layer_document()
            .and_then(|doc| doc.layers.layer(LayerId(node.0)))
            .filter(|layer| layer.is_group())
            .ok_or("Missing layer group")?
            .clone();
        group.detach_provenance();
        let detached_masks = group.detach_external_mask_targets();
        let mut assets: Vec<AssetRef> = Vec::new();
        let mut sources = Vec::new();
        for (source, _) in group.smart_sources() {
            if assets.iter().any(|a| {
                a.decoded_hash == source.content_hash && a.interpretation == source.interpretation
            }) {
                continue;
            }
            let path = self
                .project_source_path(source)
                .ok_or("Missing linked image path")?
                .to_owned();
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .ok_or("Missing image extension")?;
            assets.push(AssetRef {
                id: assets.len() as u64 + 1,
                relative_path: format!(
                    "assets/{}.{}",
                    hex(&source.content_hash),
                    ext.to_lowercase()
                ),
                decoded_hash: source.content_hash,
                interpretation: source.interpretation,
            });
            sources.push(path);
        }
        let snapshot = self.session.snapshot().ok_or("Missing material")?;
        let preview = |map| {
            self.workspace
                .library_previews
                .get(&map)
                .filter(|_| self.thumbnail_generation(map) == Some(snapshot.generation))
                .cloned()
                .ok_or_else(|| text("thumbnail-pending"))
        };
        let albedo = preview(MapKind::Albedo)?;
        let height = snapshot
            .graph
            .material_outputs()
            .is_some_and(|outputs| outputs.contains_key(&MapKind::Height))
            .then(|| preview(MapKind::Height))
            .transpose()?;
        self.library.smart.queue(Job::Save(Box::new(Save {
            root,
            manifest: SmartMaterial {
                format: SmartMaterial::FORMAT.into(),
                version: 1,
                name: name.into(),
                group,
                assets,
            },
            sources,
            albedo,
            height,
        })))?;
        if detached_masks {
            self.messages.command = text("mask-external-save");
        }
        Ok(())
    }

    pub(super) fn open_smart(&mut self, path: PathBuf, above: Option<NodeId>) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        if let Err(e) = self.library.smart.queue(Job::Open(path.clone())) {
            self.library.feedback = e;
            return;
        }
        self.library.smart.apply = Some(Apply {
            path,
            generation: snapshot.generation,
            token: self.next_library_token(),
            above: above.or(self.session.view_state().selected_layer),
        });
    }

    pub(crate) fn pump_smart_io(&mut self, io: &crate::io_worker::IoWorker) {
        use crossbeam_channel::{TryRecvError, TrySendError};
        if let Some(job) = self.library.smart.pending.take() {
            match io.requests.try_send(job) {
                Err(TrySendError::Full(job)) => self.library.smart.pending = Some(job),
                Err(TrySendError::Disconnected(_)) | Ok(()) => {}
            }
        }
        let Some(receiver) = &self.library.smart.result else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Smart material I/O worker closed".into()),
        };
        self.library.smart.result = None;
        let apply = self.library.smart.apply.take();
        match result {
            Ok(Reply::MaskSaved) => {
                self.messages.command.clear();
                self.refresh_library();
            }
            Ok(Reply::QuickGround(decoded)) => self.finish_quick_ground(*decoded),
            Ok(Reply::MaskOpened(loaded, node, revision, token)) => {
                if self.session.document_revision() == revision && self.next_import == token.0 {
                    self.apply_loaded_mask(node, token, *loaded);
                } else {
                    self.messages.command = text("preset-changed");
                }
            }
            Ok(Reply::Saved(name)) => {
                self.library.feedback.clear();
                self.library.smart.saved = Some(format!("{}: {name}", text("smart-saved")));
                self.refresh_library();
            }
            Ok(Reply::Opened(loaded)) => {
                let Some(apply) = apply else { return };
                if self.next_import != apply.token.0
                    || !self
                        .session
                        .snapshot()
                        .is_some_and(|s| s.generation == apply.generation)
                {
                    self.library.feedback = "Material changed while opening smart material".into();
                    return;
                }
                self.insert_smart(loaded.manifest, loaded.paths, apply.token, apply.above);
                self.library
                    .feedback
                    .clone_from(&self.docs[self.active as usize].messages.command);
            }
            Err(error) => {
                if let Some(apply) = apply
                    && let Some(item) = self
                        .library
                        .items
                        .iter_mut()
                        .find(|item| item.path == apply.path)
                {
                    item.kind = super::ItemKind::Smart {
                        warning: Some(error.clone()),
                    };
                }
                self.messages.command.clone_from(&error);
                self.library.feedback = error;
            }
        }
    }
}

pub(super) fn initialize_builtins() {
    builtin_manifests();
}
