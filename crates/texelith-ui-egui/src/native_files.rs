use super::*;
use crate::input_locale::labels::text;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use texelith_core::{NodeId, NormalConvention, OutputPort, SurfaceMaps};

const CHANNELS: [OutputPort; 7] = [
    OutputPort::Albedo,
    OutputPort::Normal,
    OutputPort::Height,
    OutputPort::Roughness,
    OutputPort::Metallic,
    OutputPort::Ao,
    OutputPort::Mask,
];

#[derive(Debug)]
pub(crate) struct MaterialSetPicker {
    rows: Vec<(PathBuf, Option<OutputPort>)>,
    alpha: std::collections::HashMap<PathBuf, bool>,
    require_opacity: bool,
    convention: NormalConvention,
}

pub(crate) use texelith_io::detect_map;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MaterialSet {
    variants: BTreeMap<u32, SurfaceMaps<PathBuf>>,
    preview: Option<PathBuf>,
}

impl MaterialSet {
    pub(crate) fn detect(mut paths: Vec<PathBuf>) -> Option<Self> {
        paths.retain(|path| is_material_map(path));
        paths.sort();
        let preview = paths
            .iter()
            .find(|path| texelith_io::material_map_name(path).preview)
            .cloned();
        let mut sizes: BTreeSet<u32> = paths
            .iter()
            .map(|path| texelith_io::material_map_name(path))
            .filter(|hint| hint.channel.is_some())
            .filter_map(|hint| hint.resolution)
            .collect();
        if sizes.is_empty() {
            sizes.insert(0);
        }
        let mut alpha = HashMap::new();
        let variants: BTreeMap<_, _> = sizes
            .into_iter()
            .filter_map(|size| {
                let mut picker = MaterialSetPicker::new(paths.clone(), size);
                std::mem::swap(&mut picker.alpha, &mut alpha);
                let maps = picker.maps();
                alpha = picker.alpha;
                let maps = maps?;
                (maps.iter().count() >= 2).then_some((size, maps))
            })
            .collect();
        (!variants.is_empty()).then_some(Self { variants, preview })
    }

    pub(crate) fn selected(&self, extent: u32) -> (u32, &SurfaceMaps<PathBuf>) {
        self.variants
            .range(..=extent)
            .next_back()
            .or_else(|| self.variants.first_key_value())
            .map(|(&size, maps)| (size, maps))
            .expect("detected set has a variant")
    }

    pub(crate) fn thumbnail_sources(&self) -> [Option<&Path>; 2] {
        [
            self.preview.as_deref(),
            self.selected(0).1.albedo.as_deref(),
        ]
    }
}

pub(crate) fn detect_material_set(
    paths: Vec<PathBuf>,
    extent: u32,
) -> Option<SurfaceMaps<PathBuf>> {
    MaterialSet::detect(paths).map(|set| set.selected(extent).1.clone())
}

pub(crate) fn is_material_map(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "exr" | "tif" | "tiff"
            )
        })
}

fn channel_label(channel: Option<OutputPort>) -> String {
    if channel == Some(OutputPort::Mask) {
        return text("atlas-opacity");
    }
    channel.map_or_else(
        || text("native-material-ignore"),
        |port| crate::material_ui::labels::text(crate::material_ui::map_label(port.map_kind())),
    )
}

impl MaterialSetPicker {
    fn new(paths: Vec<PathBuf>, extent: u32) -> Self {
        let hints: Vec<_> = paths
            .iter()
            .map(|path| texelith_io::material_map_name(path))
            .collect();
        let sizes = hints
            .iter()
            .filter(|hint| hint.channel.is_some())
            .filter_map(|hint| hint.resolution);
        let chosen = sizes
            .clone()
            .filter(|&size| size <= extent)
            .max()
            .or_else(|| sizes.min());
        let mut selected = HashMap::new();
        for (index, hint) in hints.iter().enumerate() {
            let Some(channel) = hint.channel else {
                continue;
            };
            // Use the selected tier first. Fill gaps from the other sizes
            // using the same highest-fitting / smallest-oversize rule.
            let distance = match hint.resolution {
                None => (0, 0),
                Some(size) if Some(size) == chosen => (0, 0),
                Some(size) if size <= extent => (1, extent - size),
                Some(size) => (2, size - extent),
            };
            let rank = (distance, hint.priority, hint.resolution.is_none(), index);
            let slot = selected.entry(channel.map_kind()).or_insert(rank);
            *slot = (*slot).min(rank);
        }
        let mut convention = NormalConvention::OpenGl;
        let rows = paths
            .into_iter()
            .zip(hints)
            .enumerate()
            .map(|(index, (path, hint))| {
                let channel = hint.channel.filter(|port| {
                    selected
                        .get(&port.map_kind())
                        .is_some_and(|rank| rank.3 == index)
                });
                if channel == Some(OutputPort::Normal) {
                    convention = hint.convention.unwrap_or(NormalConvention::OpenGl);
                }
                (path, channel)
            })
            .collect();
        Self {
            rows,
            convention,
            alpha: Default::default(),
            require_opacity: false,
        }
    }

    fn maps(&mut self) -> Option<SurfaceMaps<PathBuf>> {
        let mut maps = SurfaceMaps::default();
        let mut used = std::collections::HashSet::new();
        for (path, channel) in &self.rows {
            let Some(channel) = channel else { continue };
            if !used.insert(channel.map_kind()) {
                return None;
            }
            match channel {
                OutputPort::Albedo => maps.albedo = Some(path.clone()),
                OutputPort::Normal => maps.normal = Some((path.clone(), self.convention)),
                OutputPort::Height => maps.height = Some(path.clone()),
                OutputPort::Roughness => maps.roughness = Some(path.clone()),
                OutputPort::Metallic => maps.metallic = Some(path.clone()),
                OutputPort::Mask => maps.opacity = Some(path.clone()),
                OutputPort::Ao => maps.ao = Some(path.clone()),
                _ => unreachable!("material set channel"),
            }
        }
        if maps.opacity.is_none()
            && let Some(path) = &maps.albedo
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            && *self
                .alpha
                .entry(path.clone())
                .or_insert_with(|| texelith_io::material_set_has_alpha(path).unwrap_or(false))
        {
            maps.opacity = Some(path.clone());
        }
        let valid = maps.iter().any(|(port, _)| port != OutputPort::Mask)
            && (!self.require_opacity || maps.opacity.is_some());
        valid.then_some(maps)
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub enabled: bool,
    material_set: Option<MaterialSetPicker>,
    #[cfg(test)]
    pub(crate) set_picker_paths: Vec<PathBuf>,
    #[cfg(test)]
    pub(crate) map_picker_path: Option<PathBuf>,
}

pub(crate) fn default_export_folder(name: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    let documents = std::env::var_os("XDG_DOCUMENTS_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("Documents"));
    documents.join("Texelith").join(name)
}

pub(crate) fn absolute_destination(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err(text("native-folder-required"));
    }
    let path = std::path::absolute(path).map_err(|e| format!("Folder path is invalid: {e}"))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Choose a named material folder inside the drive or share root")?;
    texelith_io::export_transactions::validate_file_names(&[name])
        .map_err(|e| format!("Material folder: {e}"))?;
    Ok(path)
}

impl Controls {
    pub(crate) fn material_set_extent(&self) -> u32 {
        self.session
            .snapshot()
            .and_then(|snapshot| {
                let albedo = snapshot
                    .graph
                    .material_outputs()?
                    .get(&texelith_core::MapKind::Albedo)?;
                snapshot.graph.material_output_extent(*albedo).ok()
            })
            .map_or(2048, |extent| extent.width.max(extent.height))
    }

    pub(crate) fn browse_material_set(&mut self) {
        #[cfg(test)]
        if !self.native_files.set_picker_paths.is_empty() {
            let paths = std::mem::take(&mut self.native_files.set_picker_paths);
            self.native_files.material_set =
                Some(MaterialSetPicker::new(paths, self.material_set_extent()));
            return;
        }
        if self.native_files.enabled
            && let Some(paths) = rfd::FileDialog::new()
                .set_title(text("native-material-set"))
                .add_filter(
                    "PNG / JPEG / EXR / TIFF",
                    &["png", "jpg", "jpeg", "exr", "tif", "tiff"],
                )
                .pick_files()
        {
            self.native_files.material_set =
                Some(MaterialSetPicker::new(paths, self.material_set_extent()));
        }
    }

    pub(crate) fn browse_atlas(&mut self) {
        #[cfg(test)]
        let paths = std::mem::take(&mut self.native_files.set_picker_paths);
        #[cfg(not(test))]
        let paths = Vec::new();
        let mut picker = MaterialSetPicker::new(paths, self.material_set_extent());
        picker.require_opacity = true;
        self.native_files.material_set = Some(picker);
    }

    pub(crate) fn browse_material_map(&mut self, node: NodeId, channel: OutputPort) {
        #[cfg(test)]
        if let Some(path) = self.native_files.map_picker_path.take() {
            self.replace_material_map(node, channel, path);
            return;
        }
        if self.native_files.enabled {
            let dialog = rfd::FileDialog::new().set_title(text("native-material-map"));
            let dialog = match channel {
                OutputPort::Albedo | OutputPort::Normal => {
                    dialog.add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                }
                _ => dialog.add_filter("PNG / JPEG / EXR", &["png", "jpg", "jpeg", "exr"]),
            };
            if let Some(path) = dialog.pick_file() {
                self.replace_material_map(node, channel, path);
            }
        }
    }

    pub(crate) fn offer_dropped_material_set(&mut self, paths: &[PathBuf]) -> bool {
        if !self.material_mode
            || self.input.pending.is_some()
            || self.project_busy()
            || self.native_files.material_set.is_some()
            || paths.len() < 2
            || !paths.iter().all(|path| is_material_map(path))
            || !self
                .session
                .availability()
                .iter()
                .any(|c| c.id == CommandId::AddMaterialSet && c.enabled)
        {
            return false;
        }
        let picker = MaterialSetPicker::new(paths.to_vec(), self.material_set_extent());
        if picker
            .rows
            .iter()
            .filter(|(_, channel)| channel.is_some())
            .count()
            < 2
        {
            return false;
        }
        self.native_files.material_set = Some(picker);
        true
    }

    pub(crate) fn show_material_set_picker(&mut self, ctx: &egui::Context) {
        let extent = self.material_set_extent();
        let Some(picker) = self.native_files.material_set.as_mut() else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("confirm-material-set")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading(text(if picker.require_opacity {
                "atlas-title"
            } else {
                "native-material-set"
            }));
            if picker.require_opacity && self.native_files.enabled {
                ui.horizontal(|ui| {
                    let files = if ui.button(text("atlas-files")).clicked() {
                        rfd::FileDialog::new()
                            .add_filter(
                                "PNG / JPEG / EXR / TIFF",
                                &["png", "jpg", "jpeg", "exr", "tif", "tiff"],
                            )
                            .pick_files()
                    } else if ui.button(text("atlas-folder")).clicked() {
                        rfd::FileDialog::new().pick_folder().and_then(|folder| {
                            match std::fs::read_dir(folder) {
                                Ok(entries) => {
                                    let mut paths: Vec<_> = entries
                                        .filter_map(Result::ok)
                                        .map(|entry| entry.path())
                                        .filter(|p| p.is_file() && is_material_map(p))
                                        .collect();
                                    paths.sort();
                                    Some(paths)
                                }
                                Err(e) => {
                                    self.docs[self.active as usize].messages.command =
                                        e.to_string();
                                    None
                                }
                            }
                        })
                    } else {
                        None
                    };
                    if let Some(paths) = files {
                        *picker = MaterialSetPicker::new(paths, extent);
                        picker.require_opacity = true;
                    }
                });
            }
            egui::ScrollArea::vertical()
                .max_height(250.0)
                .show(ui, |ui| {
                    for (i, (path, channel)) in picker.rows.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(i)
                                .width(118.0)
                                .selected_text(channel_label(*channel))
                                .show_ui(ui, |ui| {
                                    for choice in std::iter::once(None).chain(CHANNELS.map(Some)) {
                                        ui.selectable_value(channel, choice, channel_label(choice));
                                    }
                                });
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            ui.add(egui::Label::new(name.as_ref()).truncate())
                                .on_hover_text(path.display().to_string());
                        });
                    }
                });
            if picker
                .rows
                .iter()
                .any(|(_, channel)| *channel == Some(OutputPort::Normal))
            {
                ui.horizontal(|ui| {
                    ui.label(text("native-material-normal"));
                    ui.selectable_value(&mut picker.convention, NormalConvention::OpenGl, "OpenGL");
                    ui.selectable_value(
                        &mut picker.convention,
                        NormalConvention::DirectX,
                        "DirectX",
                    );
                });
            }
            let mapping = picker.maps();
            if mapping.is_none() {
                ui.weak(text(if picker.require_opacity {
                    "atlas-needs-opacity"
                } else {
                    "native-material-map-unique"
                }));
            }
            ui.horizontal(|ui| {
                let add = ui
                    .add_enabled(
                        mapping.is_some(),
                        egui::Button::new(text("native-material-add")),
                    )
                    .clicked();
                let cancel = ui.button(text("native-material-cancel")).clicked();
                (if add { mapping } else { None }, cancel)
            })
            .inner
        });
        let dismiss = modal.should_close();
        let (maps, cancel) = modal.inner;
        if let Some(maps) = maps {
            self.native_files.material_set = None;
            self.request_material_set(maps);
        } else if cancel || dismiss {
            self.native_files.material_set = None;
        }
    }

    #[cfg(any(test, feature = "harness"))]
    pub(crate) fn request_snapshot_material_set(&mut self, folder: &Path) -> Result<(), String> {
        let mut paths = std::fs::read_dir(folder)
            .map_err(|e| e.to_string())?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        paths.retain(|p| p.is_file() && is_material_map(p));
        paths.sort();
        let maps = MaterialSetPicker::new(paths, self.material_set_extent())
            .maps()
            .ok_or_else(|| text("native-material-map-unique"))?;
        self.request_material_set(maps);
        Ok(())
    }
    /// Native hosts opt in; embedded/headless hosts never open system windows.
    pub fn enable_native_dialogs(&mut self) {
        self.native_files.enabled = true;
        // Only the native host reads and writes the person's library settings.
        self.load_library_settings(crate::library::settings_file());
    }

    pub(crate) fn browse_photo(&mut self) {
        if self.native_files.enabled
            && let Some(path) = rfd::FileDialog::new()
                .set_title(crate::workspace::labels::text("start-open-photo"))
                .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                .pick_file()
        {
            let material = &mut self.docs[DocumentFamily::Material as usize];
            material.workspace.material.import_kind = crate::material_ui::ImportKind::Photo;
            material.workspace.material.linear_height = false;
            self.request_image(path);
        }
    }

    pub(crate) fn browse_image(&mut self) {
        if !self.native_files.enabled {
            return;
        }
        let dialog = rfd::FileDialog::new().set_title(text("native-open-image"));
        let dialog = match self.docs[DocumentFamily::Material as usize]
            .workspace
            .material
            .import_kind
        {
            crate::material_ui::ImportKind::Photo => {
                dialog.add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
            }
            crate::material_ui::ImportKind::Height => {
                dialog.add_filter("PNG / EXR", &["png", "exr"])
            }
            crate::material_ui::ImportKind::Normal => dialog.add_filter("PNG", &["png"]),
        };
        if let Some(path) = dialog.pick_file() {
            self.request_image(path);
        }
    }

    pub(crate) fn browse_export_folder(&mut self) {
        if !self.native_files.enabled {
            return;
        }
        // Pick a parent, then publish a named set inside it. Never replace the
        // entire Documents folder just because it was selected in the dialog.
        if let Some(base) = rfd::FileDialog::new()
            .set_title(text("native-export-parent"))
            .pick_folder()
        {
            self.select_export_folder(base);
        }
    }

    pub(crate) fn select_export_folder(&mut self, base: PathBuf) {
        self.export.options.destination = base.join(&self.export.options.material_name);
        self.export.folder_base = Some(base);
        self.export.feedback.clear();
        self.export.detail.clear();
    }

    pub(crate) fn browse_png(&self) -> Option<PathBuf> {
        if !self.native_files.enabled {
            return None;
        }
        rfd::FileDialog::new()
            .set_title(text("native-png"))
            .add_filter("PNG", &["png"])
            .set_file_name("texture.png")
            .save_file()
    }

    pub(crate) fn browse_preview_asset(&mut self, mesh: bool) {
        #[cfg(test)]
        if !self.native_files.enabled {
            self.workspace.requested_mesh_picker = mesh;
            if let Some(path) = self.workspace.preview_picker_path.take() {
                self.set_preview_asset_path(mesh, path);
            }
            return;
        }
        if !self.native_files.enabled {
            return;
        }
        let dialog = rfd::FileDialog::new();
        let dialog = if mesh {
            dialog
                .set_title(text("native-mesh"))
                .add_filter("OBJ / glTF / FBX", &["obj", "gltf", "glb", "fbx"])
        } else {
            dialog
                .set_title(text("native-hdri"))
                .add_filter("HDR / EXR", &["hdr", "exr"])
        };
        if let Some(path) = dialog.pick_file() {
            self.set_preview_asset_path(mesh, path);
        }
    }

    fn set_preview_asset_path(&mut self, mesh: bool, path: std::path::PathBuf) {
        if mesh && self.material_mode && self.active == crate::controls::DocumentFamily::Mix {
            self.request_intent(crate::input_locale::DropIntent::Mesh(path));
            return;
        }
        let label = path.to_string_lossy().into_owned();
        self.preview.pending = Some(if mesh {
            self.preview.mesh_path = label;
            crate::compare::assets::Load::Mesh(path)
        } else {
            self.preview.hdr_path = label;
            crate::compare::assets::Load::Hdr(path)
        });
    }

    pub(crate) fn confirm_material_export(&mut self) {
        let result = (|| {
            self.packing_plan()?;
            let path = absolute_destination(&self.export.options.destination)?;
            self.export.options.destination = path.clone();
            let replace = if path.exists() {
                if !self.native_files.enabled
                    || !rfd::MessageDialog::new()
                        .set_title(text("native-overwrite-title"))
                        .set_description(format!(
                            "{}\n\n{}",
                            text("native-overwrite-message"),
                            path.display()
                        ))
                        .set_level(rfd::MessageLevel::Warning)
                        .set_buttons(rfd::MessageButtons::YesNo)
                        .show()
                        .eq(&rfd::MessageDialogResult::Yes)
                {
                    return Ok(());
                }
                true
            } else {
                false
            };
            // Permission belongs to one immutable request, never a later export.
            self.export.options.replace_existing = replace;
            let result = self.request_material_export();
            self.export.options.replace_existing = false;
            result
        })();
        if let Err(error) = result {
            self.export_message(error);
        }
    }

    pub(crate) fn open_export_folder(&mut self, path: &Path) {
        let result = open_folder(path);
        if let Err(error) = result {
            self.export.feedback = error.to_string();
        }
    }

    pub(crate) fn show_status_toast(&mut self, ctx: &egui::Context) {
        if let Some((message, started)) = &self.messages.toast
            && started.elapsed() < std::time::Duration::from_secs(8)
        {
            egui::Area::new(egui::Id::unique("document-status-toast"))
                .anchor(egui::Align2::RIGHT_TOP, [-16.0, 48.0])
                .order(egui::Order::Tooltip)
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.label(message);
                    });
                });
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
}

fn open_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(path).spawn().map(|_| ())
}

pub(crate) fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer expects the comma and quoted path as one native argument.
        let mut argument = std::ffi::OsString::from("/select,\"");
        argument.push(path);
        argument.push("\"");
        std::process::Command::new("explorer.exe")
            .raw_arg(argument)
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(windows))]
    open_folder(if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_set_filename_matching() {
        use OutputPort::*;
        for (name, channel, convention) in [
            ("rock_diff_2k.jpg", Some(Albedo), None),
            (
                "rock_nor_gl_2k.png",
                Some(Normal),
                Some(NormalConvention::OpenGl),
            ),
            ("rock_rough_2k.jpg", Some(Roughness), None),
            ("rock_disp_2k.png", Some(Height), None),
            ("rock_ao_2k.jpg", Some(Ao), None),
            ("CONCRETE_BASE_COLOR.JPG", Some(Albedo), None),
            (
                "Concrete-NRM-DirectX.jpg",
                Some(Normal),
                Some(NormalConvention::DirectX),
            ),
            ("steel_MTL.png", Some(Metallic), None),
            ("stone.AmbientOcclusion.1001.png", Some(Ao), None),
            ("ash-patio.jpg", None, None),
        ] {
            assert_eq!(detect_map(Path::new(name)), (channel, convention), "{name}");
        }
    }

    #[test]
    fn default_folder_is_absolute_and_scoped_to_named_material() {
        let folder = default_export_folder("Rock");
        assert!(folder.is_absolute());
        assert!(folder.ends_with(Path::new("Texelith").join("Rock")));
        assert_eq!(absolute_destination(&folder).unwrap(), folder);
        assert!(absolute_destination(Path::new("")).is_err());
        assert!(
            absolute_destination(Path::new("relative-export"))
                .unwrap()
                .is_absolute()
        );
    }

    #[test]
    fn naming_preview_matches_captured_export_and_rejects_invalid_templates() {
        let mut c = crate::input_locale::contract::fixture().unwrap();
        c.export.naming = Some("{name}_{preset}_{index}_{map}".into());
        c.export.options.material_name = "Rock".into();
        let names = c.packing_names().unwrap();
        assert!(names[0].starts_with("Rock_unreal-v1_0000_"));
        c.request_material_export().unwrap();
        let Effect::Export { plan, .. } = c.take_effects().remove(0) else {
            panic!("missing export");
        };
        assert_eq!(crate::packing_editor::names(&plan, "Rock").unwrap(), names);
        for invalid in ["../{name}", "{unknown}", "same-file"] {
            c.export.naming = Some(invalid.into());
            assert!(c.request_material_export().is_err());
            assert!(c.take_effects().is_empty());
        }
    }

    #[test]
    fn unconfirmed_existing_destination_never_emits_an_export() {
        let mut c = crate::input_locale::contract::fixture().unwrap();
        c.export.options.destination = std::env::current_dir().unwrap();
        c.confirm_material_export();
        assert!(c.take_effects().is_empty());
        assert!(!c.export.options.replace_existing);
    }

    #[test]
    fn completion_toast_uses_captured_destination_and_does_not_restart() {
        let mut c = Controls::new_material();
        let destination = default_export_folder("Captured");
        let status = crate::export_jobs::JobStatus {
            job_id: 1,
            stage: texelith_gpu::ExportStage::Completed,
            output_name: String::new(),
            completed_items: 1,
            total_items: 1,
            destination: destination.clone(),
            error: None,
            cancel_requested: false,
        };
        c.set_export_status(Some(status.clone()), false);
        let (message, started) = c.messages.toast.clone().unwrap();
        assert!(message.contains(destination.to_str().unwrap()));
        c.export.options.destination = default_export_folder("Later-edit");
        c.set_export_status(Some(status), false);
        assert_eq!(c.messages.toast.as_ref().unwrap(), &(message, started));
    }

    fn path_frame(
        c: &mut Controls,
        ctx: &egui::Context,
        field: usize,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1400.0),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                c.global_input(ui.ctx());
                match field {
                    // The text-path editor remains in the legacy leaf; Layer Studio uses Open.
                    0 => c.show_simple_inspector(ui),
                    1 | 2 => c.show_simple_export(ui),
                    3 | 4 => c.viewport_settings(ui),
                    _ => c.input_dialogs(ui),
                }
            },
        );
        output.textures_delta.clear();
        output
    }

    fn text_position(shape: &egui::epaint::Shape, wanted: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == wanted => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().find_map(|shape| text_position(shape, wanted))
            }
            _ => None,
        }
    }

    #[test]
    fn path_rows_support_select_all_copy_and_paste_without_global_shortcut_interference() {
        use crate::input_locale::contract::key;
        let initial = "before_path_142";
        let pasted = "C:\\Textures\\Kaya y\u{fc}zeyi.png";
        for field in 0..7 {
            let mut c = crate::input_locale::contract::fixture().unwrap();
            c.action(UiAction::Request(CommandRequest::SetMode {
                mode: texelith_core::ViewMode::ThreeD,
            }));
            c.take_effects();
            match field {
                0 => c.path = initial.into(),
                1 => c.export.naming = Some(initial.into()),
                2 => c.export.options.destination = initial.into(),
                3 => c.preview.mesh_path = initial.into(),
                4 => c.preview.hdr_path = initial.into(),
                5 => {
                    c.input.project_picker = true;
                    c.input.project_path = initial.into();
                }
                _ => {
                    c.projects.save_picker = true;
                    c.projects.save_path = initial.into();
                }
            }
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let first = path_frame(&mut c, &ctx, field, vec![]);
            let header = match field {
                0 => Some(crate::workspace::labels::text("import")),
                1 | 2 => None,
                3 | 4 => Some(crate::compare::labels::text("assets")),
                _ => None,
            };
            let disclosure = if field == 1 {
                Some(
                    c.workspace_layout()
                        .export_advanced
                        .expect("Customise packing button rendered")
                        .center(),
                )
            } else {
                header.map(|header| {
                    first
                        .shapes
                        .iter()
                        .find_map(|s| text_position(&s.shape, &header))
                        .expect("path section rendered")
                })
            };
            if let Some(pos) = disclosure {
                for pressed in [true, false] {
                    path_frame(
                        &mut c,
                        &ctx,
                        field,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            }
            let frame = path_frame(&mut c, &ctx, field, vec![]);
            let pos = frame
                .shapes
                .iter()
                .find_map(|s| text_position(&s.shape, initial))
                .unwrap_or_else(|| panic!("path field {field} rendered"));
            for pressed in [true, false] {
                path_frame(
                    &mut c,
                    &ctx,
                    field,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            let modifiers = egui::Modifiers {
                ctrl: true,
                command: true,
                ..egui::Modifiers::NONE
            };
            path_frame(&mut c, &ctx, field, vec![key(egui::Key::A, modifiers)]);
            // winit turns Ctrl+C / Ctrl+V into these clipboard events. The
            // native clipboard feature is checked separately in the host gate.
            let copied = path_frame(&mut c, &ctx, field, vec![egui::Event::Copy]);
            assert!(copied.platform_output.commands.iter().any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == initial)), "copy failed for path row {field}: {:?}, focus {:?}, at {pos:?}", copied.platform_output.commands, ctx.memory(|m| m.focused()));
            path_frame(&mut c, &ctx, field, vec![egui::Event::Paste(pasted.into())]);
            let actual = match field {
                0 => c.path.clone(),
                1 => c.export.naming.clone().unwrap(),
                2 => c.export.options.destination.to_string_lossy().into_owned(),
                3 => c.preview.mesh_path.clone(),
                4 => c.preview.hdr_path.clone(),
                5 => c.input.project_path,
                _ => c.projects.save_path.clone(),
            };
            assert_eq!(actual, pasted, "paste failed for path row {field}");
        }
    }
}
