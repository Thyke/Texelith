use super::{hex, smart};
use crate::{command_adapter::UiAction, controls::Controls, workspace::labels::text};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use texelith_core::*;

pub(super) const FOLDER: &str = "Mask presets";
const SUFFIX: &str = ".texelith-mask";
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
        if self.batch_interactive_import != Some(token) {
            for file in files.into_values() {
                self.take_path(file.source);
            }
        }
        self.workspace.mix_mask_item = None;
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
                                Err(e) => self.message = e,
                            }
                        }
                        ui.data_mut(|d| d.insert_temp(id, name));
                    });
                });
                ui.menu_button(text("mask-preset-load"), |ui| {
                    for (i, key) in BUILTINS.iter().enumerate() {
                        if ui.button(text(key)).clicked() {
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
                    let selected = self
                        .library
                        .masks
                        .iter()
                        .find(|path| {
                            ui.button(path.file_stem().unwrap_or_default().to_string_lossy())
                                .on_hover_text(path.display().to_string())
                                .clicked()
                        })
                        .cloned();
                    if let Some(path) = selected {
                        let token = self.next_library_token();
                        if let Err(e) = self.library.smart.queue(smart::Job::MaskOpen(
                            path,
                            node,
                            self.session.document_revision(),
                            token,
                        )) {
                            self.message = e;
                        }
                        ui.close();
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f20_builtin_masks_replace_or_add_with_one_undo() {
        let mut s = Session::new();
        s.dispatch(CommandRequest::NewMix {
            base: Default::default(),
            extent: 1024,
        })
        .unwrap();
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: Default::default(),
        })
        .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        for preset in builtins() {
            let before = s.layer_document().unwrap().clone();
            let count = s.history().undo_entries;
            let request = CommandRequest::LoadMaskPreset {
                node,
                token: ImportToken(9),
                mask: Box::new(preset.clone()),
                files: Default::default(),
            };
            s.dispatch(request.clone()).unwrap();
            assert_eq!(s.history().undo_entries, count + 1);
            let installed = s
                .layer_document()
                .unwrap()
                .layers
                .layer(LayerId(node.0))
                .unwrap()
                .mask
                .as_ref()
                .unwrap();
            assert_eq!(installed.items.len(), preset.items.len());
            s.dispatch(CommandRequest::Undo).unwrap();
            assert_eq!(s.layer_document(), Some(&before));
            s.dispatch(request).unwrap();
        }
    }

    #[test]
    fn f20_mask_package_verifies_copied_image_and_detaches_layer_references() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/verify/test-mask-presets")
            .join(format!("{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("mask.png");
        use texelith_io::encoders::*;
        fs::write(
            &path,
            encode_png16(
                2,
                1,
                PngChannels::Scalar,
                PngColorIntent::Linear,
                &[0, 65535],
            )
            .unwrap(),
        )
        .unwrap();
        let source = crate::material_ui::decode_source(
            &path,
            crate::material_ui::ImportKind::Height,
            NormalConvention::OpenGl,
            true,
        )
        .unwrap()
        .descriptor;
        let mut mask = builtins()[3].clone();
        let component = |id, source| {
            MaskItem::new(
                id,
                MaskItemKind::Component {
                    source,
                    op: MaskOp::Normal,
                    opacity: 1.,
                },
            )
        };
        mask.items.push(component(
            55,
            MaskComponent::TextureMap {
                image: ImageSource {
                    node: NodeId(74),
                    source: source.clone(),
                },
                channel: MaskChannel::Red,
                tiling: 1,
                offset: [0., 0.],
            },
        ));
        mask.items.push(component(
            56,
            MaskComponent::Layer {
                layer: LayerId(123),
                channel: LayerMaskChannel::Height,
            },
        ));
        mask.detach_layer_targets();
        let folder = root.join("test.texelith-mask");
        let save = Save {
            root,
            name: "test".into(),
            sources: vec![path.clone()],
            manifest: Manifest {
                version: 1,
                mask: mask.clone(),
                assets: vec![AssetRef {
                    id: 1,
                    relative_path: "assets/mask.png".into(),
                    decoded_hash: source.content_hash,
                    interpretation: source.interpretation,
                }],
            },
        };
        save.write().unwrap();
        fs::remove_file(path).unwrap();
        let loaded = load(&folder).unwrap();
        assert_eq!(loaded.mask, mask);
        assert!(!loaded.mask.items.last().unwrap().enabled);
        assert_eq!(loaded.files[&1].0, source);
        let mut session = Session::new();
        session
            .dispatch(CommandRequest::NewMix {
                base: Default::default(),
                extent: 1024,
            })
            .unwrap();
        session
            .dispatch(CommandRequest::AddMaterialSolid {
                values: Default::default(),
            })
            .unwrap();
        let node = session.view_state().selected_layer.unwrap();
        let previous = session.layer_document().unwrap().clone();
        let token = ImportToken(45);
        let files = BTreeMap::from([(
            1,
            GroupAssetFile {
                source: OpaqueLocator("packaged image".into()),
                expected: source.clone(),
                convention: NormalConvention::OpenGl,
            },
        )]);
        let request = session
            .dispatch(CommandRequest::LoadMaskPreset {
                node,
                token,
                files,
                mask: Box::new(loaded.mask),
            })
            .unwrap();
        assert!(matches!(
            request.effects.as_slice(),
            [Effect::LoadGroupAssets { .. }]
        ));
        assert_eq!(session.layer_document(), Some(&previous));
        session
            .complete_group_import(token, &BTreeMap::from([(1, source.clone())]))
            .unwrap();
        let installed = session.layer_document().unwrap().layers.layers[0]
            .mask
            .as_ref()
            .unwrap();
        assert_eq!(installed.images().next().unwrap().source, source);
        session.dispatch(CommandRequest::Undo).unwrap();
        assert_eq!(session.layer_document(), Some(&previous));
        fs::write(folder.join("assets/mask.png"), b"damaged").unwrap();
        assert!(load(&folder).is_err());
    }
}
