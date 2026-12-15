use crate::{controls::Controls, inspectors::PaintSettings, workspace::labels::text};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};
use texelith_core::{Brush, BrushDynamics, BrushShape, MaskMode};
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
                            .chain([p.roughness, p.metallic, p.height, p.height_delta])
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
    builtin: Option<&'static str>,
}

const PRESETS: [(&str, BrushShape, f32, f32); 10] = [
    ("brush-preset-soft", BrushShape::Round, 0.04, 0.2),
    ("brush-preset-hard", BrushShape::Round, 0.04, 1.0),
    ("brush-preset-square", BrushShape::Square, 0.04, 0.65),
    ("brush-preset-triangle", BrushShape::Triangle, 0.04, 0.65),
    ("brush-preset-hexagon", BrushShape::Hexagon, 0.04, 0.65),
    ("brush-preset-grain", BrushShape::Grain, 0.055, 0.35),
    ("brush-preset-scatter", BrushShape::Scatter, 0.055, 0.2),
    ("brush-preset-speckle", BrushShape::Speckle, 0.055, 0.25),
    ("brush-preset-fine", BrushShape::Round, 0.003, 0.95),
    ("brush-preset-large", BrushShape::Round, 0.12, 0.1),
];

/// Textured stamps (A-1): the procedural shapes with spacing, flow and jitter
/// tuned into noise, chalk, splatter, scratches, stipple and a rough edge.
const TEXTURED: [(&str, Brush); 6] = [
    (
        "brush-preset-noise",
        textured(0.05, 0.4, BrushShape::Grain, [0.12, 0.8, 0.5, 1.0, 0.5]),
    ),
    (
        "brush-preset-chalk",
        textured(0.03, 0.7, BrushShape::Grain, [0.06, 0.55, 0.15, 1.0, 0.6]),
    ),
    (
        "brush-preset-splatter",
        textured(0.06, 0.85, BrushShape::Scatter, [0.7, 1.0, 0.8, 1.0, 0.4]),
    ),
    (
        "brush-preset-scratches",
        textured(
            0.012,
            0.95,
            BrushShape::Triangle,
            [0.03, 0.9, 0.6, 0.05, 0.3],
        ),
    ),
    (
        "brush-preset-stipple",
        textured(0.04, 0.9, BrushShape::Speckle, [0.35, 0.9, 0.3, 1.0, 0.2]),
    ),
    (
        "brush-preset-rough-edge",
        textured(
            0.045,
            0.75,
            BrushShape::Hexagon,
            [0.08, 1.0, 0.25, 1.0, 0.1],
        ),
    ),
];

/// A brush from radius, hardness, shape and [spacing, flow, size jitter,
/// angle jitter, flow jitter].
const fn textured(radius: f32, hardness: f32, shape: BrushShape, d: [f32; 5]) -> Brush {
    Brush {
        radius,
        hardness,
        opacity: 1.0,
        mode: MaskMode::Replace,
        dynamics: BrushDynamics {
            spacing: d[0],
            flow: d[1],
            angle: 0.0,
            center_curve: 0.0,
            base_curve: 0.0,
            size_jitter: d[2],
            angle_jitter: d[3],
            flow_jitter: d[4],
            shape,
            pressure: texelith_core::PressureTarget::Opacity,
        },
    }
}

impl Controls {
    /// Size and Opacity pen pressure, once a pen has reported pressure.
    pub(super) fn pen_pressure_toggles(&mut self, ui: &mut egui::Ui) {
        if !self.inspectors.pen.seen {
            return;
        }
        use texelith_core::PressureTarget;
        let pressure = self.inspectors.brush.dynamics.pressure;
        let mut size = matches!(pressure, PressureTarget::Size | PressureTarget::Both);
        let mut opacity = self.inspectors.pen.opacity;
        ui.horizontal(|ui| {
            ui.label(text("brush-pressure"))
                .on_hover_text(text("brush-pressure-tip"));
            ui.toggle_value(&mut size, text("brush-pressure-size"));
            ui.toggle_value(&mut opacity, text("brush-pressure-opacity"));
        });
        self.inspectors.pen.opacity = opacity;
        self.inspectors.brush.dynamics.pressure = match (size, opacity) {
            (true, true) => PressureTarget::Both,
            (true, false) => PressureTarget::Size,
            _ => PressureTarget::Opacity,
        };
    }

    pub(super) fn brush_preset_choices(&mut self, ui: &mut egui::Ui, apply_paint: bool) {
        ui.horizontal_wrapped(|ui| {
            let width = ((ui.available_width() - 4.0 * ui.spacing().item_spacing.x) / 5.0)
                .clamp(20.0, 32.0);
            let plain = PRESETS.map(|(key, shape, radius, hardness)| {
                (
                    key,
                    Brush {
                        radius,
                        hardness,
                        opacity: 1.0,
                        mode: MaskMode::Replace,
                        dynamics: BrushDynamics {
                            shape,
                            ..Default::default()
                        },
                    },
                )
            });
            for (key, mut brush) in plain.into_iter().chain(TEXTURED) {
                // The pen pressure toggle belongs to the user, not the preset.
                brush.dynamics.pressure = self.inspectors.brush.dynamics.pressure;
                let selected =
                    self.inspectors.presets.builtin == Some(key) && self.inspectors.brush == brush;
                let response = ui
                    .add(
                        egui::Button::new("")
                            .selected(selected)
                            .min_size(egui::vec2(width, 27.0)),
                    )
                    .on_hover_text(text(key));
                response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text(key)));
                preset_icon(ui, response.rect.center(), brush);
                #[cfg(test)]
                self.workspace
                    .layout
                    .brush_presets
                    .insert(key, response.rect);
                if response.clicked() {
                    self.inspectors.brush = brush;
                    self.inspectors.presets.selected = None;
                    self.inspectors.presets.builtin = Some(key);
                }
            }
        });
        egui::CollapsingHeader::new(text("brush-custom-presets"))
            .show_unindented(ui, |ui| self.custom_brush_presets(ui, apply_paint));
    }

    fn custom_brush_presets(&mut self, ui: &mut egui::Ui, apply_paint: bool) {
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
                if apply_paint && let Some(paint) = preset.paint.clone() {
                    inspectors.paint = paint;
                }
                state.selected = Some(name.clone());
                state.builtin = None;
                state.name.clone_from(name);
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
                }
                Err(e) => {
                    self.messages.command = e;
                }
            }
        }
    }
}

fn preset_icon(ui: &egui::Ui, center: egui::Pos2, brush: Brush) {
    use BrushShape::*;
    let painter = ui.painter();
    let ink = crate::theme::TEXT;
    let shape = brush.dynamics.shape;
    match shape {
        Round => {
            for i in (1..=9).rev() {
                let r = i as f32 / 10.0;
                painter.circle_filled(center, r * 10.0, ink.gamma_multiply(brush.falloff(r) * 0.5));
            }
        }
        Square | Triangle | Hexagon => {
            let (sides, start) = match shape {
                Square => (4, std::f32::consts::FRAC_PI_4),
                Triangle => (3, -std::f32::consts::FRAC_PI_2),
                _ => (6, -std::f32::consts::FRAC_PI_2),
            };
            let points = (0..sides)
                .map(|i| {
                    let angle = start + i as f32 * std::f32::consts::TAU / sides as f32;
                    center + egui::vec2(angle.cos(), angle.sin()) * 9.5
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(points, ink, egui::Stroke::NONE));
        }
        Grain | Scatter | Speckle => {
            for i in 0..24 {
                let angle = i as f32 * 2.399_963;
                let radius = (i as f32 / 24.0).sqrt() * 9.5;
                let p = center + egui::vec2(angle.cos(), angle.sin()) * radius;
                let size = match shape {
                    Grain => 1.25,
                    Scatter => 0.8 + (i % 4) as f32 * 0.24,
                    _ => 0.65,
                };
                painter.circle_filled(p, size, ink.gamma_multiply(1.0 - radius / 16.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn f20_brush_file_round_trip_rename_and_delete() {
        let root_fixture = crate::test_support::unique_temp_dir("brush-presets");
        let root = root_fixture.path().to_path_buf();
        let path = root.join("brushes-v1.json");
        let mut library = Library::default();
        let brush = Brush {
            radius: 0.375,
            hardness: 0.26,
            opacity: 0.71,
            mode: MaskMode::Subtract,
            dynamics: BrushDynamics {
                shape: BrushShape::Hexagon,
                spacing: 0.2,
                flow: 0.5,
                angle: 30.0,
                center_curve: 0.3,
                base_curve: 0.6,
                size_jitter: 0.2,
                angle_jitter: 0.4,
                flow_jitter: 0.1,
                pressure: texelith_core::PressureTarget::Size,
            },
        };
        library.brushes.insert(
            "first".into(),
            Preset {
                brush,
                paint: Some(PaintSettings {
                    metallic_on: true,
                    metallic: 0.78,
                    height_on: true,
                    height_mode: texelith_core::HeightPaintMode::Lower,
                    height_delta: 0.11,
                    ..Default::default()
                }),
            },
        );
        library.write(&path).unwrap();
        let mut next = Library::read(&path).unwrap();
        let preset = next.brushes.remove("first").unwrap();
        assert_eq!(preset.brush, brush);
        let values = preset.paint.as_ref().unwrap().values();
        assert_eq!(values.metallic, Some(0.78));
        assert_eq!(values.height, Some(0.11));
        assert_eq!(values.height_mode, texelith_core::HeightPaintMode::Lower);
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
