use super::{
    hex,
    manage::{Choice, MenuOptions, Target},
    smart,
};
use crate::{command_adapter::UiAction, controls::Controls, workspace::labels::text};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use texelith_core::*;

pub(super) const FOLDER: &str = "Mask presets";
pub(super) const SUFFIX: &str = ".texelith-mask";
const BUILTINS: [&str; 4] = [
    "preset-edges",
    "preset-cavities",
    "preset-grime",
    "preset-noise",
];

fn builtins() -> &'static [MaskStack; 4] {
    static STACKS: std::sync::OnceLock<[MaskStack; 4]> = std::sync::OnceLock::new();
    STACKS.get_or_init(|| {
        serde_json::from_str(include_str!("mask-presets.json")).expect("embedded mask presets")
    })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    mask: MaskStack,
    assets: Vec<AssetRef>,
}

pub(crate) struct Loaded {
    mask: MaskStack,
    files: BTreeMap<AssetId, (SourceDescriptor, PathBuf)>,
}

pub(super) fn load(path: &Path) -> Result<Loaded, String> {
    let root = fs::canonicalize(path).map_err(err)?;
    let json = texelith_io::project_io::read_json(&smart::package_file(&root, "mask.json")?)
        .map_err(err)?;
    let mut manifest: Manifest = serde_json::from_value(json).map_err(err)?;
    manifest.mask.validate().map_err(err)?;
    if manifest.version != 1 || manifest.assets.len() > 64 {
        return Err(text("preset-invalid"));
    }
    manifest.mask.detach_layer_targets();
    let mut files = BTreeMap::new();
    for asset in manifest.assets {
        let path = Path::new(&asset.relative_path);
        if !asset.relative_path.starts_with("assets/")
            || path
                .components()
                .any(|p| !matches!(p, std::path::Component::Normal(_)))
        {
            return Err(text("preset-invalid"));
        }
        let image = manifest
            .mask
            .images()
            .find(|i| {
                i.source.content_hash == asset.decoded_hash
                    && i.source.interpretation == asset.interpretation
            })
            .ok_or_else(|| text("preset-invalid"))?;
        let path = smart::package_file(&root, &asset.relative_path)?;
        smart::verify(&path, &image.source, NormalConvention::OpenGl)?;
        if files
            .insert(asset.id, (image.source.clone(), path))
            .is_some()
        {
            return Err(text("preset-invalid"));
        }
    }
    if manifest
        .mask
        .images()
        .any(|i| !files.values().any(|(s, _)| *s == i.source))
    {
        return Err(text("preset-invalid"));
    }
    Ok(Loaded {
        mask: manifest.mask,
        files,
    })
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) struct Save {
    root: PathBuf,
    name: String,
    manifest: Manifest,
    sources: Vec<PathBuf>,
}

impl Save {
    pub(super) fn write(self) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(err)?;
        let target = self.root.join(format!("{}{SUFFIX}", self.name));
        if target.exists() {
            return Err(text("preset-exists"));
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos();
        let stage = self
            .root
            .join(format!(".mask-{}-{stamp}", std::process::id()));
        fs::create_dir(&stage).map_err(err)?;
        let result = (|| {
            smart::copy_assets(&stage, &self.manifest.assets, &self.sources)?;
            fs::write(
                stage.join("mask.json"),
                serde_json::to_vec_pretty(&self.manifest).map_err(err)?,
            )
            .map_err(err)?;
            load(&stage)?;
            fs::rename(&stage, target).map_err(err)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(stage);
        }
        result
    }
}

impl Controls {
    fn save_mask_preset(&mut self, node: NodeId, name: &str) -> Result<(), String> {
        if !SmartMaterial::valid_name(name) {
            return Err(text("smart-invalid-name"));
        }
        let root = self
            .library
            .default_folder
            .as_ref()
            .ok_or_else(|| text("library-no-folder"))?
            .join(FOLDER);
        let mut mask = self
            .session
            .layer_document()
            .and_then(|d| d.layers.layer(LayerId(node.0)))
            .and_then(|l| l.mask.clone())
            .ok_or_else(|| text("mask-empty"))?;
        mask.detach_layer_targets();
        let mut assets: Vec<AssetRef> = Vec::new();
        let mut sources = Vec::new();
        for image in mask.images() {
            let s = &image.source;
            if assets
                .iter()
                .any(|a| a.decoded_hash == s.content_hash && a.interpretation == s.interpretation)
            {
                continue;
            }
            let path = self
                .project_source_path(s)
                .ok_or_else(|| text("library-bake-missing-images"))?;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .ok_or_else(|| text("preset-invalid"))?;
            assets.push(AssetRef {
                id: assets.len() as u64 + 1,
                relative_path: format!("assets/{}.{}", hex(&s.content_hash), ext),
                decoded_hash: s.content_hash,
                interpretation: s.interpretation,
            });
            sources.push(path.to_owned());
        }
        self.library
            .smart
            .queue(smart::Job::MaskSave(Box::new(Save {
                root,
                name: name.into(),
                manifest: Manifest {
                    version: 1,
                    mask,
                    assets,
                },
                sources,
            })))
    }

    pub(super) fn apply_loaded_mask(&mut self, node: NodeId, token: ImportToken, loaded: Loaded) {
        let files: BTreeMap<_, _> = loaded
            .files
            .into_iter()
            .map(|(id, (expected, path))| {
                (
                    id,
                    GroupAssetFile {
                        source: self.locator(path),
                        expected,
                        convention: NormalConvention::OpenGl,
                    },
                )
            })
            .collect();
        self.action(UiAction::Request(CommandRequest::LoadMaskPreset {
            node,
            token,
            mask: Box::new(loaded.mask),
            files: files.clone(),
        }));
        if self.batch.interactive_import != Some(token) {
            for file in files.into_values() {
                self.take_path(file.source);
            }
        }
        self.workspace.mix.mask_item = None;
    }

    pub(crate) fn mask_preset_menu(&mut self, ui: &mut egui::Ui, node: NodeId, has_mask: bool) {
        let button = ui.button(text("mask-presets"));
        egui::Popup::menu(&button)
            .id(egui::Id::unique("mask-preset-menu"))
            .show(|ui| {
                ui.add_enabled_ui(has_mask, |ui| {
                    ui.menu_button(text("mask-preset-save"), |ui| {
                        let id = ui.scope_id().with(("mask-preset-name", node.0));
                        let mut name: String = ui.data_mut(|d| d.get_temp(id).unwrap_or_default());
                        ui.add(
                            egui::TextEdit::singleline(&mut name).hint_text(text("preset-name")),
                        );
                        if ui.button(text("smart-save")).clicked() {
                            match self.save_mask_preset(node, name.trim()) {
                                Ok(()) => {
                                    name.clear();
                                    ui.close();
                                }
                                Err(e) => self.messages.command = e,
                            }
                        }
                        ui.data_mut(|d| d.insert_temp(id, name));
                    });
                });
                ui.menu_button(text("mask-preset-load"), |ui| {
                    for (i, key) in BUILTINS.iter().enumerate() {
                        let target = Target::builtin(text(key), key);
                        if !self.library.visible(&target) {
                            continue;
                        }
                        let response = ui.button(&target.name);
                        if self.library_item_menu(&response, &target, preset_actions(), Some(ui))
                            == Some(Choice::Add)
                            || response.clicked()
                        {
                            let token = self.next_library_token();
                            self.apply_loaded_mask(
                                node,
                                token,
                                Loaded {
                                    mask: builtins()[i].clone(),
                                    files: BTreeMap::new(),
                                },
                            );
                            ui.close();
                        }
                    }
                    if !self.library.scanned {
                        self.refresh_library();
                    }
                    self.poll_library();
                    let selected = self.library.masks.clone().into_iter().find(|path| {
                        let target = Target::file(
                            path.file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            path.clone(),
                        );
                        if !self.library.visible(&target) {
                            return false;
                        }
                        let response = ui
                            .button(&target.name)
                            .on_hover_text(path.display().to_string());
                        self.library_item_menu(&response, &target, preset_actions(), Some(ui))
                            == Some(Choice::Add)
                            || response.clicked()
                    });
                    if let Some(path) = selected {
                        let token = self.next_library_token();
                        if let Err(e) = self.library.smart.queue(smart::Job::MaskOpen(
                            path,
                            node,
                            self.session.document_revision(),
                            token,
                        )) {
                            self.messages.command = e;
                        }
                        ui.close();
                    }
                });
            });
    }
}

fn preset_actions() -> MenuOptions {
    MenuOptions {
        add_key: "mask-preset-load",
        can_add: true,
        can_atlas: false,
        normal: None,
        masked: false,
    }
}

#[cfg(test)]
#[path = "mask_tests.rs"]
mod tests;
