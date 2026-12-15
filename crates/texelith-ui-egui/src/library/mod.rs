//! The Mix library (K27): saved Texelith projects, PBR set folders, solids,
//! and smart materials.
//!
//! A library project is added *baked*: its final maps are evaluated once into
//! `<library>/.cache/<digest>/` and installed as an imported set whose
//! provenance names the source project and its content digest. A refresh
//! that finds a different digest offers "Update", which bakes again and
//! replaces every map in one undo step. Nesting a live document inside
//! another is deliberately avoided: evaluation cost stays flat and the set
//! reuses the asset, relink, save and GPU pinning paths of imported sets.
mod bake;
pub(crate) mod flatten;
pub(crate) mod manage;
pub(crate) mod masks;
mod scan;
pub(crate) mod smart;
pub(crate) mod templates;
#[cfg(test)]
mod tests;

pub(crate) use bake::Baker;
#[cfg(test)]
pub(crate) use bake::baked_maps;

use crate::{command_adapter::UiAction, controls::Controls, workspace::labels::text};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
};
use texelith_core::{
    CommandRequest, LayerId, MapKind, NodeId, OutputPort, SolidValues, SurfaceMaps,
    SurfaceProvenance,
};

pub(crate) const PROJECT_SUFFIX: &str = ".texelith";
const LEGACY_PROJECT_SUFFIX: &str = ".texelith.json";
pub(crate) const THUMB_SUFFIX: &str = ".texelith.thumb.png";
/// Edge of a written thumbnail in pixels.
pub(crate) const THUMB_SIZE: usize = 256;
const CACHE_FOLDER: &str = ".cache";
/// Written last into a finished bake folder; a folder without it is ignored.
const BAKE_MARKER: &str = "bake.json";
const RECENT_LIMIT: usize = 12;

/// Built-in solids: linear albedo, roughness, metallic, height.
pub(crate) const SOLIDS: [(&str, SolidValues); 7] = [
    ("library-solid-white", solid([0.80, 0.80, 0.78], 0.60, 0.0)),
    (
        "library-solid-charcoal",
        solid([0.035, 0.035, 0.04], 0.55, 0.0),
    ),
    ("library-solid-clay", solid([0.48, 0.22, 0.13], 0.80, 0.0)),
    (
        "library-solid-plastic",
        solid([0.06, 0.20, 0.55], 0.30, 0.0),
    ),
    ("library-solid-steel", solid([0.55, 0.56, 0.57], 0.32, 1.0)),
    ("library-solid-brass", solid([0.89, 0.66, 0.30], 0.28, 1.0)),
    ("library-solid-copper", solid([0.93, 0.58, 0.46], 0.36, 1.0)),
];

const fn solid(albedo: [f32; 3], roughness: f32, metallic: f32) -> SolidValues {
    SolidValues {
        albedo,
        roughness,
        metallic,
        height: 0.5,
    }
}

/// App preferences, including library folders, recent projects and viewport display.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub folders: Vec<PathBuf>,
    pub recursive: bool,
    pub recent: Vec<PathBuf>,
    pub hidden: std::collections::BTreeSet<String>,
    pub show_hidden: bool,
    pub renamed_projects: std::collections::BTreeMap<String, PathBuf>,
    pub normal_conventions: std::collections::BTreeMap<String, texelith_core::NormalConvention>,
    pub skip_start_screen: bool,
    pub ui_scale: UiScale,
    pub turkish: Option<bool>,
    pub viewport: crate::compare::display_settings::DisplaySettings,
    /// Last output folder chosen in the Pack module.
    pub pack_output: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum UiScale {
    #[default]
    Normal,
    Large,
    ExtraLarge,
}

impl UiScale {
    pub(crate) const ALL: [(Self, &str, f32); 3] = [
        (Self::Normal, "100%", 1.),
        (Self::Large, "125%", 1.25),
        (Self::ExtraLarge, "150%", 1.5),
    ];

    pub(crate) fn factor(self) -> f32 {
        Self::ALL[self as usize].2
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ItemKind {
    Smart {
        warning: Option<String>,
    },
    /// A saved project; `None` when its file could not be read.
    Project {
        digest: Option<[u8; 32]>,
    },
    /// A folder whose images form a PBR set by filename matching.
    Set(Box<crate::controls::MaterialSet>),
}

pub(crate) struct Item {
    pub name: String,
    pub path: PathBuf,
    pub kind: ItemKind,
    pub thumb: Option<egui::ColorImage>,
    pub texture: Option<egui::TextureHandle>,
    set_thumb_tried: bool,
}

impl Item {
    pub(crate) fn is_project(&self) -> bool {
        matches!(self.kind, ItemKind::Project { .. })
    }
}

/// What a finished bake turns into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BakePurpose {
    /// A new layer above `above` (the selected layer when queued).
    Add {
        above: Option<NodeId>,
    },
    Send {
        above: Option<NodeId>,
    },
    /// New maps for an existing project-linked layer.
    Update {
        node: NodeId,
    },
    MaskTexture {
        node: NodeId,
        item: Option<u64>,
        channel: OutputPort,
        revision: u64,
    },
    /// Only the cache folder, for a library thumbnail.
    Thumbnail,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BakeJob {
    pub source: PathBuf,
    pub purpose: BakePurpose,
}

/// The status bar line of the running bake.
#[derive(Clone, Debug, Default)]
pub(crate) struct BakeProgress {
    pub name: String,
    pub done: usize,
    pub total: usize,
    pub background: bool,
}

/// A finished bake: its cache folder and the maps with their provenance.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Baked {
    pub folder: PathBuf,
    pub maps: SurfaceMaps<PathBuf>,
}

/// How a project-linked layer relates to its source project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceState {
    Current,
    Changed,
    Missing,
}

pub(crate) struct LibraryState {
    pub(crate) flatten: flatten::State,
    pub(crate) smart: smart::State,
    /// The Quick ground template dialog (A-1).
    pub(crate) quick: templates::State,
    pub(crate) trim: templates::TrimState,
    /// `None` (tests, headless hosts) keeps settings in memory only.
    pub settings_path: Option<PathBuf>,
    /// Documents/Texelith/Library; also holds the bake cache.
    pub default_folder: Option<PathBuf>,
    pub settings: Settings,
    pub items: Vec<Item>,
    pub masks: Vec<PathBuf>,
    pub scanned: bool,
    scanning: Option<crossbeam_channel::Receiver<scan::ScanResult>>,
    rescan: bool,
    hashes: scan::FileHashes,
    set_thumbnail: Option<(
        PathBuf,
        crossbeam_channel::Receiver<Option<egui::ColorImage>>,
    )>,
    /// Latest digest of each source project, by [`path_key`].
    pub digests: HashMap<String, [u8; 32]>,
    pub queue: VecDeque<BakeJob>,
    pub running: Option<(BakeJob, BakeProgress)>,
    pub cancel: bool,
    pub feedback: String,
    pub management: Option<manage::Dialog>,
    pub mask_map_import: Option<(texelith_core::ImportToken, OutputPort)>,
    #[cfg(any(test, feature = "harness"))]
    pub delete_button: Option<egui::Rect>,
    /// Thumbnail bakes already tried this session, by project path.
    thumbnails_tried: std::collections::HashSet<PathBuf>,
    /// Window focus in the previous frame; regaining it rescans.
    pub focused: bool,
    #[cfg(test)]
    pub folder_picker: Option<PathBuf>,
}

impl LibraryState {
    pub(crate) fn new() -> Self {
        smart::initialize_builtins();
        Self {
            flatten: Default::default(),
            smart: smart::State::default(),
            quick: Default::default(),
            trim: Default::default(),
            settings_path: None,
            default_folder: (!cfg!(test))
                .then(|| crate::controls::default_export_folder("Library")),
            settings: Settings::default(),
            items: Vec::new(),
            masks: Vec::new(),
            scanned: false,
            scanning: None,
            rescan: false,
            hashes: Default::default(),
            set_thumbnail: None,
            digests: HashMap::new(),
            queue: VecDeque::new(),
            running: None,
            cancel: false,
            feedback: String::new(),
            management: None,
            mask_map_import: None,
            #[cfg(any(test, feature = "harness"))]
            delete_button: None,
            thumbnails_tried: Default::default(),
            focused: false,
            #[cfg(test)]
            folder_picker: None,
        }
    }

    /// The default folder first, then added folders, without duplicates.
    pub(crate) fn folders(&self) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in self.default_folder.iter().chain(&self.settings.folders) {
            if !folders.iter().any(|f| same_path(f, folder)) {
                folders.push(folder.clone());
            }
        }
        folders
    }

    /// Asset hashes from the last scan (empty while a scan holds them).
    pub(crate) fn file_hashes(&mut self) -> &mut scan::FileHashes {
        &mut self.hashes
    }

    pub(crate) fn cache_root(&self) -> Option<PathBuf> {
        self.default_folder.as_ref().map(|f| f.join(CACHE_FOLDER))
    }

    pub(crate) fn busy(&self) -> bool {
        self.running.as_ref().is_some_and(|(_, p)| !p.background)
            || self
                .queue
                .iter()
                .any(|job| job.purpose != BakePurpose::Thumbnail)
    }

    pub(crate) fn save_settings(&mut self) {
        let Some(path) = &self.settings_path else {
            return;
        };
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let json =
                    serde_json::to_vec_pretty(&self.settings).map_err(std::io::Error::other)?;
                std::fs::write(path, json)
            });
        if let Err(error) = result {
            self.feedback = error.to_string();
        }
    }
}

/// The settings file beside the user export presets.
pub(crate) fn settings_file() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
    };
    Some(base?.join("Texelith").join("library-v1.json"))
}

/// The absolute, resolved form used to compare and key project paths. The
/// Windows `\\?\` prefix of resolved paths is dropped so stored paths stay
/// readable and match paths typed or picked by the person.
pub(crate) fn normal_path(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => resolved,
    }
}

/// A comparison key: the normal path, case-folded where the file system is.
pub(crate) fn path_key(path: &Path) -> String {
    normalized_path_key(&normal_path(path))
}

pub(crate) fn normalized_path_key(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// Strip the project extension from a library title.
pub(crate) fn project_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let lower = name.to_ascii_lowercase();
    if let Some(suffix) = project_suffix(&lower) {
        name[..name.len() - suffix.len()].to_owned()
    } else {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

pub(crate) fn is_project_file(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| project_suffix(&name.to_string_lossy().to_ascii_lowercase()).is_some())
}

fn project_suffix(lower_name: &str) -> Option<&'static str> {
    [PROJECT_SUFFIX, LEGACY_PROJECT_SUFFIX]
        .into_iter()
        .find(|suffix| lower_name.ends_with(suffix))
}

/// Both project extensions share the `<name>.texelith.thumb.png` convention.
pub(crate) fn thumbnail_path(project: &Path) -> PathBuf {
    project.with_file_name(format!("{}{THUMB_SUFFIX}", project_name(project)))
}

pub(crate) fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// The digest of a project file and the assets it lists, in asset order.
/// Asset files are hashed through `hashes`, keyed by path, length and time,
/// so an unchanged library is not read again on every refresh.
pub(crate) fn project_digest(
    path: &Path,
    hashes: &mut scan::FileHashes,
) -> Result<[u8; 32], String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut assets: Vec<(u64, String)> = value["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a["id"].as_u64()?, a["relative_path"].as_str()?.to_owned())))
        .collect();
    assets.sort();
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut chunks = vec![SurfaceProvenance::digest([bytes.as_slice()])];
    for (_, relative) in assets {
        chunks.push(scan::file_hash(&folder.join(relative), hashes));
    }
    Ok(SurfaceProvenance::digest(
        chunks.iter().map(|c| c.as_slice()),
    ))
}

/// Albedo shaded by the height's slope, the cheap "lit" look of a material
/// tile. Both images must have the same size; height is read from red.
pub(crate) fn shaded_tile(
    albedo: &egui::ColorImage,
    height: Option<&egui::ColorImage>,
) -> egui::ColorImage {
    let [w, h] = albedo.size;
    let height = height.filter(|image| image.size == albedo.size);
    let sample = |x: usize, y: usize| -> f32 {
        height.map_or(0.5, |image| f32::from(image.pixels[y * w + x].r()) / 255.)
    };
    let pixels = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let dx = sample((x + 1) % w, y) - sample((x + w - 1) % w, y);
            let dy = sample(x, (y + 1) % h) - sample(x, (y + h - 1) % h);
            // Light from the upper left; a flat tile keeps its colour.
            let shade = (1.0 - 2.5 * (dx + dy)).clamp(0.6, 1.3);
            let c = albedo.pixels[y * w + x];
            let lit = |v: u8| (f32::from(v) * shade).round().clamp(0., 255.) as u8;
            egui::Color32::from_rgb(lit(c.r()), lit(c.g()), lit(c.b()))
        })
        .collect();
    egui::ColorImage::new([w, h], pixels)
}

pub(crate) fn write_thumbnail(path: &Path, image: &egui::ColorImage) -> Result<(), String> {
    let [w, h] = image.size;
    let rgb: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|c| [c.r(), c.g(), c.b()])
        .collect();
    let png = texelith_io::encoders::encode_png8(
        w as u32,
        h as u32,
        texelith_io::encoders::PngChannels::Rgb,
        texelith_io::encoders::PngColorIntent::Srgb,
        &rgb,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(path, png).map_err(|e| e.to_string())
}

pub(crate) fn read_image(
    path: &Path,
    intent: texelith_io::ColorIntent,
) -> Option<egui::ColorImage> {
    let image = texelith_io::decode_path(path, intent).ok()?;
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        &image.rgba8,
    ))
}

impl Controls {
    pub(crate) fn load_library_settings(&mut self, path: Option<PathBuf>) {
        self.library.settings = path
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        self.library.settings_path = path;
        self.library.scanned = false;
    }

    /// Scan the folders and recent projects in the background; a request
    /// while a scan runs is folded into one more scan afterwards.
    pub(crate) fn refresh_library(&mut self) {
        if self.library.scanning.is_some() {
            self.library.rescan = true;
            return;
        }
        let request = scan::ScanRequest {
            folders: self.library.folders(),
            recent: self.library.settings.recent.clone(),
            recursive: self.library.settings.recursive,
            cache: self.library.cache_root(),
            hashes: std::mem::take(&mut self.library.hashes),
        };
        let (send, receive) = crossbeam_channel::bounded(1);
        let spawned = std::thread::Builder::new()
            .name("texelith-library-scan".into())
            .spawn(move || {
                let _ = send.send(scan::scan(request));
            });
        match spawned {
            Ok(_) => self.library.scanning = Some(receive),
            Err(error) => self.library.feedback = error.to_string(),
        }
        self.library.scanned = true;
    }

    /// The status bar line while a requested bake runs; background
    /// thumbnail bakes stay silent.
    pub(crate) fn library_status(&self) -> Option<String> {
        if self.library.flatten.busy() {
            return Some(text("flatten-progress"));
        }
        let (_, progress) = self.library.running.as_ref()?;
        if progress.background {
            return None;
        }
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("name", progress.name.clone());
        args.set("done", progress.done.min(progress.total) as u64);
        args.set("total", progress.total as u64);
        Some(crate::workspace::labels::format(
            if progress.total == 0 {
                "library-baking"
            } else {
                "library-baking-progress"
            },
            Some(&args),
        ))
    }

    pub(crate) fn library_scanning(&self) -> bool {
        self.library.scanning.is_some() || self.library.smart.busy()
    }

    /// Apply a finished scan. Returns true when the items changed.
    pub(crate) fn poll_library(&mut self) -> bool {
        let Some(result) = self
            .library
            .scanning
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        else {
            return false;
        };
        self.library.scanning = None;
        self.apply_library_scan(result);
        if std::mem::take(&mut self.library.rescan) {
            self.refresh_library();
        }
        true
    }

    pub(crate) fn apply_library_scan(&mut self, result: scan::ScanResult) {
        self.library.masks = result.masks;
        self.library.hashes = result.hashes;
        for item in &result.items {
            if let ItemKind::Project {
                digest: Some(digest),
            } = item.kind
            {
                self.library.digests.insert(path_key(&item.path), digest);
            }
        }
        let mut old: HashMap<_, _> = std::mem::take(&mut self.library.items)
            .into_iter()
            .map(|item| (item.path.clone(), item))
            .collect();
        self.library.set_thumbnail = None;
        self.library.items = result
            .items
            .into_iter()
            .map(|scanned| {
                // Keep the uploaded texture of an unchanged thumbnail.
                let texture = old
                    .remove(&scanned.path)
                    .filter(|item| item.thumb == scanned.thumb)
                    .and_then(|item| item.texture);
                Item {
                    name: scanned.name,
                    path: scanned.path,
                    kind: scanned.kind,
                    thumb: scanned.thumb,
                    texture,
                    set_thumb_tried: false,
                }
            })
            .collect();
        self.queue_missing_thumbnails();
    }

    pub(crate) fn poll_set_thumbnail(&mut self) {
        let Some((path, receiver)) = &self.library.set_thumbnail else {
            return;
        };
        let thumb = match receiver.try_recv() {
            Ok(thumb) => thumb,
            Err(crossbeam_channel::TryRecvError::Disconnected) => None,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
        };
        if let Some(item) = self
            .library
            .items
            .iter_mut()
            .find(|item| &item.path == path)
        {
            item.thumb = thumb;
        }
        self.library.set_thumbnail = None;
    }

    pub(crate) fn request_set_thumbnail(&mut self, ctx: &egui::Context, index: usize) {
        let item = &mut self.library.items[index];
        let ItemKind::Set(set) = &item.kind else {
            return;
        };
        if item.set_thumb_tried || self.library.set_thumbnail.is_some() {
            return;
        }
        item.set_thumb_tried = true;
        let sources = set
            .thumbnail_sources()
            .map(|path| path.map(Path::to_path_buf));
        let (send, receive) = crossbeam_channel::bounded(1);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("texelith-set-thumbnail".into())
            .spawn(move || {
                let _memory = crate::batch_jobs::memory::reserve_background();
                let thumb = sources.iter().flatten().find_map(|path| {
                    let thumb =
                        texelith_io::material_set_thumbnail(path, THUMB_SIZE as u32).ok()?;
                    Some(egui::ColorImage::from_rgba_unmultiplied(
                        [thumb.width as usize, thumb.height as usize],
                        &thumb.rgba8,
                    ))
                });
                let _ = send.send(thumb);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.library.set_thumbnail = Some((item.path.clone(), receive));
        }
    }

    /// Projects without a thumbnail get one from a background bake, one at
    /// a time and only once per session.
    fn queue_missing_thumbnails(&mut self) {
        if self.library.cache_root().is_none() {
            return;
        }
        let missing: Vec<PathBuf> = self
            .library
            .items
            .iter()
            .filter(|item| {
                item.thumb.is_none() && matches!(item.kind, ItemKind::Project { digest: Some(_) })
            })
            .map(|item| item.path.clone())
            .collect();
        for path in missing {
            if self.library.thumbnails_tried.insert(normal_path(&path)) {
                self.library.queue.push_back(BakeJob {
                    source: path,
                    purpose: BakePurpose::Thumbnail,
                });
            }
        }
    }

    pub(crate) fn add_library_folder(&mut self, folder: PathBuf) {
        if !self.library.folders().iter().any(|f| same_path(f, &folder)) {
            self.library.settings.folders.push(folder);
            self.library.save_settings();
        }
        self.refresh_library();
    }

    pub(crate) fn remove_library_folder(&mut self, folder: &Path) {
        self.library
            .settings
            .folders
            .retain(|f| !same_path(f, folder));
        self.library.save_settings();
        self.refresh_library();
    }

    pub(crate) fn set_library_recursive(&mut self, recursive: bool) {
        if self.library.settings.recursive != recursive {
            self.library.settings.recursive = recursive;
            self.library.save_settings();
            self.refresh_library();
        }
    }

    /// Opened and saved projects lead the recent list.
    pub(crate) fn remember_recent_project(&mut self, path: &Path) {
        let path = normal_path(path);
        let recent = &mut self.library.settings.recent;
        recent.retain(|p| !same_path(p, &path));
        recent.insert(0, path);
        recent.truncate(RECENT_LIMIT);
        self.library.save_settings();
        self.library.scanned = false;
    }

    /// Click or drop of a library item: a project is baked and added above
    /// `above` (the selected layer by default); a set folder is added at once.
    pub(crate) fn add_library_item(&mut self, index: usize, above: Option<NodeId>) {
        let Some(item) = self.library.items.get(index) else {
            return;
        };
        match &item.kind {
            ItemKind::Smart { warning: None } => self.open_smart(item.path.clone(), above),
            ItemKind::Smart { warning: Some(_) } => {}
            ItemKind::Project { .. } => {
                let job = BakeJob {
                    source: item.path.clone(),
                    purpose: BakePurpose::Add {
                        above: above.or(self.session.view_state().selected_layer),
                    },
                };
                self.queue_bake(job);
            }
            ItemKind::Set(set) => {
                let mut maps = set.selected(self.material_set_extent()).1.clone();
                if let Some((_, convention)) = &mut maps.normal
                    && let Some(saved) = self
                        .library
                        .settings
                        .normal_conventions
                        .get(&normalized_path_key(&item.path))
                {
                    *convention = *saved;
                }
                if let Some(above) = above {
                    self.select_layer_if_present(above);
                }
                self.request_material_set(maps);
            }
        }
    }

    pub(crate) fn add_library_solid(&mut self, values: SolidValues, above: Option<NodeId>) {
        if let Some(above) = above {
            self.select_layer_if_present(above);
        }
        self.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values,
        }));
    }

    pub(crate) fn add_library_mask_texture(
        &mut self,
        index: usize,
        node: NodeId,
        item: Option<u64>,
        channel: OutputPort,
    ) {
        let Some(asset) = self.library.items.get(index) else {
            return;
        };
        match &asset.kind {
            ItemKind::Project { .. } => self.queue_bake(BakeJob {
                source: asset.path.clone(),
                purpose: BakePurpose::MaskTexture {
                    node,
                    item,
                    channel,
                    revision: self.session.document_revision(),
                },
            }),
            ItemKind::Set(set) => {
                let maps = set.selected(self.material_set_extent()).1.clone();
                self.install_library_mask_texture(node, item, channel, &maps)
            }
            ItemKind::Smart { .. } => {}
        }
    }

    fn install_library_mask_texture(
        &mut self,
        node: NodeId,
        item: Option<u64>,
        channel: OutputPort,
        maps: &SurfaceMaps<PathBuf>,
    ) {
        if let Some((_, path)) = maps.iter().find(|(port, _)| *port == channel) {
            self.request_mask_texture(node, item, path.clone(), true);
            self.library.mask_map_import =
                self.batch.interactive_import.map(|token| (token, channel));
        } else {
            self.messages.command = crate::workspace::labels::text("mask-library-map-missing");
        }
    }

    pub(crate) fn select_layer_if_present(&mut self, node: NodeId) {
        let present = self
            .session
            .layer_document()
            .is_some_and(|doc| doc.layers.layer(LayerId(node.0)).is_some());
        if present && self.session.view_state().selected_layer != Some(node) {
            self.action(UiAction::Request(CommandRequest::SelectLayer {
                node: Some(node),
            }));
        }
    }

    pub(crate) fn queue_bake(&mut self, job: BakeJob) {
        let duplicate = self
            .library
            .running
            .as_ref()
            .is_some_and(|(j, _)| *j == job)
            || self.library.queue.contains(&job);
        if duplicate {
            return;
        }
        if job.purpose == BakePurpose::Thumbnail {
            self.library.queue.push_back(job);
        } else {
            // The person's request goes before background thumbnails.
            let at = self
                .library
                .queue
                .iter()
                .position(|j| j.purpose == BakePurpose::Thumbnail)
                .unwrap_or(self.library.queue.len());
            self.library.queue.insert(at, job);
        }
        self.library.feedback.clear();
    }

    /// Stop the running bake and drop queued ones; nothing is left behind.
    pub(crate) fn cancel_library_bakes(&mut self) {
        self.library
            .queue
            .retain(|job| job.purpose == BakePurpose::Thumbnail);
        if self
            .library
            .running
            .as_ref()
            .is_some_and(|(_, progress)| !progress.background)
        {
            self.library.cancel = true;
        }
    }

    /// Install a finished bake according to its purpose.
    pub(crate) fn finish_library_bake(&mut self, job: BakeJob, result: Result<Baked, String>) {
        let baked = match result {
            Ok(baked) => baked,
            Err(error) => {
                if job.purpose != BakePurpose::Thumbnail {
                    let mut args = fluent_bundle::FluentArgs::new();
                    args.set("name", project_name(&job.source));
                    args.set("error", error);
                    self.library.feedback =
                        crate::workspace::labels::format("library-bake-failed", Some(&args));
                    self.docs[self.active as usize]
                        .messages
                        .command
                        .clone_from(&self.library.feedback);
                }
                return;
            }
        };
        if let Some(provenance) = &baked.maps.provenance {
            self.library
                .digests
                .insert(path_key(&job.source), provenance.digest);
        }
        match job.purpose {
            BakePurpose::Add { above } | BakePurpose::Send { above } => {
                if let Some(above) = above {
                    self.select_layer_if_present(above);
                } else if matches!(job.purpose, BakePurpose::Send { .. }) {
                    self.action(UiAction::Request(CommandRequest::SelectLayer {
                        node: None,
                    }));
                }
                self.request_material_set(baked.maps);
                if matches!(job.purpose, BakePurpose::Send { .. }) {
                    self.projects.covering_import = self.batch.interactive_import;
                }
            }
            BakePurpose::Update { node } => {
                self.request_material_update(node, baked.maps);
                self.projects.updated_import = self.batch.interactive_import;
            }
            BakePurpose::MaskTexture {
                node,
                item,
                channel,
                revision,
            } => {
                if self.active == crate::controls::DocumentFamily::Mix
                    && self.session.document_revision() == revision
                {
                    self.install_library_mask_texture(node, item, channel, &baked.maps);
                }
            }
            BakePurpose::Thumbnail => {}
        }
        self.write_cached_thumbnail(&job.source, &baked.folder);
    }

    /// A thumbnail from the baked albedo and height when the project has none.
    fn write_cached_thumbnail(&mut self, project: &Path, folder: &Path) {
        let target = folder.join("thumb.png");
        if thumbnail_path(project).exists() || target.exists() {
            return;
        }
        let Some(albedo) = read_image(
            &folder.join("albedo.png"),
            texelith_io::ColorIntent::PhotoSrgb,
        ) else {
            return;
        };
        let height = read_image(
            &folder.join("height.png"),
            texelith_io::ColorIntent::LinearHeight,
        );
        let albedo = crate::workspace::thumbnail_sized(&albedo, THUMB_SIZE);
        let height = height.map(|h| crate::workspace::thumbnail_sized(&h, THUMB_SIZE));
        let tile = shaded_tile(&albedo, height.as_ref());
        if write_thumbnail(&target, &tile).is_ok()
            && let Some(item) = self
                .library
                .items
                .iter_mut()
                .find(|item| same_path(&item.path, project))
        {
            item.thumb = Some(tile);
            item.texture = None;
        }
    }

    pub(crate) fn request_material_update(&mut self, node: NodeId, maps: SurfaceMaps<PathBuf>) {
        let token = self.next_library_token();
        let files = maps
            .try_map(|_, path| Ok::<_, std::convert::Infallible>(self.locator(path.clone())))
            .unwrap();
        self.action(UiAction::Request(CommandRequest::UpdateMaterialSet {
            node,
            token,
            files: Box::new(files.clone()),
        }));
        if self.batch.interactive_import != Some(token) {
            for (_, locator) in files.iter() {
                self.take_path(locator.clone());
            }
        }
    }

    fn next_library_token(&mut self) -> texelith_core::ImportToken {
        self.next_import = self
            .next_import
            .checked_add(1)
            .expect("import IDs exhausted");
        texelith_core::ImportToken(self.next_import)
    }

    /// The source project of a provenance on this machine: next to the open
    /// project by its relative path first, then by the recorded path.
    pub(crate) fn resolve_provenance(&self, provenance: &SurfaceProvenance) -> Option<PathBuf> {
        if provenance.flattened_from.is_some() {
            return None;
        }
        let relative = provenance
            .relative_path
            .as_ref()
            .and_then(|relative| Some(self.projects.path.as_ref()?.parent()?.join(relative)));
        relative
            .into_iter()
            .chain(std::iter::once(PathBuf::from(&provenance.path)))
            .find_map(|path| self.library.project_at(path))
    }

    pub(crate) fn layer_provenance(&self, node: NodeId) -> Option<&SurfaceProvenance> {
        self.session
            .layer_document()?
            .layers
            .layer(LayerId(node.0))?
            .provenance()
    }

    pub(crate) fn layer_source_state(&self, node: NodeId) -> Option<SourceState> {
        let provenance = self.layer_provenance(node)?;
        if provenance.flattened_from.is_some() {
            return None;
        }
        let Some(path) = self.resolve_provenance(provenance) else {
            return Some(SourceState::Missing);
        };
        Some(match self.library.digests.get(&path_key(&path)) {
            Some(digest) if *digest != provenance.digest => SourceState::Changed,
            _ => SourceState::Current,
        })
    }

    /// Bake the source project again and replace this layer's maps.
    pub(crate) fn update_layer_from_project(&mut self, node: NodeId) {
        let Some(path) = self
            .layer_provenance(node)
            .and_then(|p| self.resolve_provenance(p))
        else {
            return;
        };
        self.queue_bake(BakeJob {
            source: path,
            purpose: BakePurpose::Update { node },
        });
    }

    /// The source project's name for a project-linked layer row.
    pub(crate) fn layer_source_name(&self, node: NodeId) -> Option<String> {
        self.layer_provenance(node).map(|p| {
            p.flattened_from.as_ref().map_or_else(
                || {
                    self.resolve_provenance(p)
                        .as_deref()
                        .map_or_else(|| project_name(Path::new(&p.path)), project_name)
                },
                |name| {
                    let mut args = fluent_bundle::FluentArgs::new();
                    args.set("name", name.as_str());
                    crate::workspace::labels::format("flattened-from", Some(&args))
                },
            )
        })
    }

    /// Write `<name>.texelith.thumb.png` next to a saved project from the
    /// albedo and height previews, and list the project as recent.
    pub(crate) fn library_project_saved(&mut self, path: &Path) {
        self.remember_recent_project(path);
        if let Some(albedo) = self.workspace.library_previews.get(&MapKind::Albedo) {
            let height = self.workspace.library_previews.get(&MapKind::Height);
            let tile = shaded_tile(albedo, height);
            if let Err(error) = write_thumbnail(&thumbnail_path(path), &tile) {
                self.library.feedback = error;
            }
        }
        self.refresh_library();
    }

    /// "Save to library": a copy of the document in the library folder; the
    /// open document keeps its own file.
    pub(crate) fn save_to_library(&mut self) -> Result<(), String> {
        let target = self.library_copy_path()?;
        self.save_project_copy_to(target)
    }

    pub(crate) fn can_send_to_mix(&self) -> bool {
        use texelith_core::WorkspaceMode::{Generate, Tile};
        self.material_mode
            && self.active == crate::controls::DocumentFamily::Material
            && matches!(self.session.view_state().workspace, Generate | Tile)
            && self.session.has_document()
            && !self.document_busy()
    }

    pub(crate) fn send_to_mix(&mut self) {
        self.action(UiAction::Request(CommandRequest::SendToMix {}));
    }

    pub(crate) fn save_mix_copy(&mut self) {
        if !self.can_send_to_mix() {
            return;
        }
        let target = self
            .projects
            .send_copy
            .clone()
            .map_or_else(|| self.library_copy_path(), Ok);
        match target.and_then(|path| {
            self.save_project_copy_to(path.clone())?;
            self.projects.send_copy = Some(path);
            Ok(())
        }) {
            Ok(()) => self.projects.sending_copy = true,
            Err(error) => self.messages.command = error,
        }
    }

    /// Called only after the Material worker commits the reserved project copy.
    pub(crate) fn send_saved_copy(&mut self, path: PathBuf) {
        self.activate_document(crate::controls::DocumentFamily::Mix);
        if self.session.has_document() {
            self.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: texelith_core::WorkspaceMode::Mix,
            }));
        } else {
            self.start_mix(None, 2048);
        }
        let linked = self.session.layer_document().and_then(|doc| {
            doc.layers.walk().find_map(|layer| {
                let source = self.resolve_provenance(layer.provenance()?)?;
                same_path(&source, &path).then_some(layer.id.node())
            })
        });
        if let Some(node) = linked {
            self.select_layer_if_present(node);
            self.update_layer_from_project(node);
        } else {
            self.queue_bake(BakeJob {
                source: path,
                purpose: BakePurpose::Send {
                    above: self.session.view_state().selected_layer,
                },
            });
        }
    }

    fn library_copy_path(&self) -> Result<PathBuf, String> {
        let folder = self
            .library
            .default_folder
            .clone()
            .ok_or_else(|| text("library-no-folder"))?;
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let name = self
            .projects
            .path
            .as_deref()
            .map(project_name)
            .unwrap_or_else(|| "Material".into());
        let mut target = folder.join(format!("{name}{PROJECT_SUFFIX}"));
        let mut n = 2;
        while target.exists()
            && !self
                .projects
                .path
                .as_ref()
                .is_some_and(|p| same_path(p, &target))
        {
            target = folder.join(format!("{name} {n}{PROJECT_SUFFIX}"));
            n += 1;
        }
        Ok(target)
    }
}
