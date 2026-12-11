use crate::{controls::Controls, inspectors::PaintSettings, workspace::labels::text};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
use texelith_core::{Brush, MaskMode};
use texelith_io::project_io;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    brush: Brush,
    paint: Option<PaintSettings>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    version: u32,
    brushes: BTreeMap<String, Preset>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            brushes: Default::default(),
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 180
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

impl Library {
    fn read(path: &Path) -> Result<Self, String> {
        let value = match project_io::read_json(path) {
            Ok(value) => value,
            Err(project_io::ProjectIoError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(e) => return Err(e.to_string()),
        };
        let library: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if library.version != 1
            || library.brushes.iter().any(|(name, preset)| {
                !valid_name(name)
                    || preset.brush.validate().is_err()
                    || preset.paint.as_ref().is_some_and(|p| {
                        p.color
                            .into_iter()
                            .chain([p.roughness, p.metallic, p.height])
                            .any(|v| !(0.0..=1.0).contains(&v))
                    })
            })
        {
            return Err(text("preset-invalid"));
        }
        Ok(library)
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        std::fs::create_dir_all(path.parent().ok_or_else(|| text("preset-invalid"))?)
            .map_err(|e| e.to_string())?;
        project_io::save_json(
            path,
            &serde_json::to_value(self).map_err(|e| e.to_string())?,
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

#[derive(Default)]
pub(crate) struct State {
    library: Option<Result<Library, String>>,
    selected: Option<String>,
    name: String,
}

impl Controls {
    pub(super) fn brush_preset_choices(&mut self, ui: &mut egui::Ui) {
        let apply_paint = self.mask_paint_target().is_none();
        for (key, radius, hardness) in [
            ("brush-preset-soft", 0.04, 0.2),
            ("brush-preset-hard", 0.04, 1.),
            ("brush-preset-fine", 0.003, 0.95),
            ("brush-preset-large", 0.12, 0.1),
        ] {
            if ui.button(text(key)).clicked() {
                self.inspectors.brush = Brush {
                    radius,
                    hardness,
                    opacity: 1.,
                    mode: MaskMode::Replace,
                };
                self.inspectors.presets.selected = None;
                ui.close();
            }
        }
        let path = self
            .library
            .settings_path
            .as_ref()
            .map(|p| p.with_file_name("brushes-v1.json"));
        let inspectors = &mut self.doc_mut().inspectors;
        let state = &mut inspectors.presets;
        let library = state.library.get_or_insert_with(|| {
            path.as_deref()
                .map(Library::read)
                .unwrap_or_else(|| Ok(Library::default()))
        });
        let library = match library {
            Ok(l) => l,
            Err(e) => {
                ui.label(e.as_str());
                return;
            }
        };
        for (name, preset) in &library.brushes {
            if ui
                .selectable_label(state.selected.as_ref() == Some(name), name)
                .clicked()
            {
                inspectors.brush = preset.brush;
                if apply_paint && let Some(mut paint) = preset.paint.clone() {
                    paint.hex = super::layers::color_hex(paint.color);
                    inspectors.paint = paint;
                }
                state.selected = Some(name.clone());
                state.name.clone_from(name);
                ui.close();
            }
        }
        ui.separator();
        ui.add(egui::TextEdit::singleline(&mut state.name).hint_text(text("preset-name")));
        let name = state.name.trim().to_owned();
        let free = valid_name(&name) && !library.brushes.contains_key(&name);
        let mut updated = None;
        let mut selected = Some(name.clone());
        if ui
            .add_enabled(free, egui::Button::new(text("brush-preset-save")))
            .clicked()
        {
            let mut next = library.clone();
            next.brushes.insert(
                name.clone(),
                Preset {
                    brush: inspectors.brush,
                    paint: apply_paint.then(|| inspectors.paint.clone()),
                },
            );
            updated = Some(next);
        }
        if let Some(old) = &state.selected {
            if ui
                .add_enabled(free, egui::Button::new(text("preset-rename")))
                .clicked()
            {
                let mut next = library.clone();
                if let Some(value) = next.brushes.remove(old) {
                    next.brushes.insert(name, value);
                    updated = Some(next);
                }
            }
            if ui.button(text("preset-delete")).clicked() {
                let mut next = library.clone();
                next.brushes.remove(old);
                updated = Some(next);
                selected = None;
            }
        }
        if let Some(next) = updated {
            match path.as_deref().map_or(Ok(()), |p| next.write(p)) {
                Ok(()) => {
                    *library = next;
                    state.selected = selected;
                    ui.close();
                }
                Err(e) => {
                    self.message = e;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn f20_brush_file_round_trip_rename_and_delete() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/verify/test-brush-presets")
            .join(std::process::id().to_string());
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join("brushes-v1.json");
        let mut library = Library::default();
        let brush = Brush {
            radius: 0.375,
            hardness: 0.26,
            opacity: 0.71,
            mode: MaskMode::Subtract,
        };
        library.brushes.insert(
            "first".into(),
            Preset {
                brush,
                paint: Some(PaintSettings {
                    metallic_on: true,
                    metallic: 0.78,
                    ..Default::default()
                }),
            },
        );
        library.write(&path).unwrap();
        let mut next = Library::read(&path).unwrap();
        let preset = next.brushes.remove("first").unwrap();
        assert_eq!(preset.brush, brush);
        assert_eq!(preset.paint.as_ref().unwrap().values().metallic, Some(0.78));
        next.brushes.insert("renamed".into(), preset);
        next.write(&path).unwrap();
        let mut renamed = Library::read(&path).unwrap();
        assert!(renamed.brushes.remove("renamed").is_some());
        renamed.write(&path).unwrap();
        assert!(Library::read(&path).unwrap().brushes.is_empty());
        let before = std::fs::read(&path).unwrap();
        let result =
            project_io::save_json_with(&path, &serde_json::to_value(&library).unwrap(), |point| {
                if point == project_io::FailurePoint::AfterTempFlush {
                    return Err(std::io::Error::other("interrupted before publication"));
                }
                Ok(())
            });
        assert!(result.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
