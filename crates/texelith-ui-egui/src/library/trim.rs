use super::*;
use texelith_core::{StripEdge, TrimLayout, TrimLayoutPreset};

pub(crate) struct TrimState {
    open: bool,
    side: u32,
    ratio: u32,
    tall: bool,
    preset: TrimLayoutPreset,
    custom: String,
    edges: Vec<StripEdge>,
    wear: bool,
}

impl Default for TrimState {
    fn default() -> Self {
        Self {
            open: false,
            side: 4096,
            ratio: 4,
            tall: false,
            preset: TrimLayoutPreset::EightEqual,
            custom: String::new(),
            edges: Vec::new(),
            wear: false,
        }
    }
}

impl TrimState {
    fn extent(&self) -> Extent {
        let short = self.side / self.ratio;
        let (width, height) = if self.tall {
            (short, self.side)
        } else {
            (self.side, short)
        };
        Extent { width, height }
    }

    fn layout(&self, extent: Extent) -> Result<TrimLayout, String> {
        let weights = if self.custom.trim().is_empty() {
            self.preset.weights().to_vec()
        } else {
            self.custom
                .split(',')
                .map(|entry| {
                    let entry = entry.trim();
                    let value = if let Some((num, den)) = entry.split_once('/') {
                        num.trim().parse::<f64>()? / den.trim().parse::<f64>()?
                    } else {
                        entry.parse::<f64>()?
                    };
                    Ok::<_, std::num::ParseFloatError>((value * 1_000_000.0).round() as u32)
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| text("trim-layout-invalid"))?
        };
        let mut layout =
            TrimLayout::weighted(extent, &weights).map_err(|_| text("trim-layout-invalid"))?;
        for (index, edge) in self
            .edges
            .iter()
            .copied()
            .take(weights.len() - 1)
            .enumerate()
        {
            layout
                .set_edge(index, edge)
                .map_err(|_| text("trim-width-invalid"))?;
        }
        Ok(layout)
    }
}

const PRESETS: [(TrimLayoutPreset, &str); 3] = [
    (TrimLayoutPreset::EightEqual, "trim-eight"),
    (TrimLayoutPreset::MixedPowers, "trim-mixed"),
    (TrimLayoutPreset::Classic, "trim-classic"),
];

impl Controls {
    pub(super) fn trim_template(&mut self, ui: &mut egui::Ui) {
        let available = self.empty_mix()
            || self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix
                && self.session.model_binding().is_none()
                && !self.document_busy();
        if ui
            .add_enabled(available, egui::Button::new(text("trim-sheet")))
            .clicked()
        {
            self.library.trim.open = !self.library.trim.open;
        }
        if self.has_trim_strips() {
            ui.checkbox(&mut self.workspace.mix.trim_guides, text("trim-guides"));
        }
        if !self.library.trim.open {
            return;
        }
        let existing = self.session.snapshot().and_then(|snapshot| {
            let height = snapshot.graph.material_outputs()?.get(&MapKind::Height)?;
            snapshot.graph.material_output_extent(*height).ok()
        });
        let state = &mut self.library.trim;
        let mut build = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            if existing.is_none() {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("trim-side")
                        .selected_text(format!("{} px", state.side))
                        .show_ui(ui, |ui| {
                            for side in [1024, 2048, 4096] {
                                ui.selectable_value(&mut state.side, side, format!("{side} px"));
                            }
                        });
                    egui::ComboBox::from_id_salt("trim-ratio")
                        .selected_text(format!("{}:1", state.ratio))
                        .show_ui(ui, |ui| {
                            for ratio in [1, 2, 4, 8] {
                                ui.selectable_value(&mut state.ratio, ratio, format!("{ratio}:1"));
                            }
                        });
                });
                if state.ratio > 1 {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut state.tall, false, text("new-mix-wide"));
                        ui.selectable_value(&mut state.tall, true, text("new-mix-tall"));
                    });
                }
            }
            let extent = existing.unwrap_or_else(|| state.extent());
            ui.label(format!("{} × {} px", extent.width, extent.height));
            let preset_label = PRESETS
                .iter()
                .find(|(preset, _)| *preset == state.preset)
                .unwrap()
                .1;
            egui::ComboBox::from_id_salt("trim-layout")
                .selected_text(text(preset_label))
                .show_ui(ui, |ui| {
                    for (preset, key) in PRESETS {
                        if ui
                            .selectable_value(&mut state.preset, preset, text(key))
                            .clicked()
                        {
                            state.custom.clear();
                            state.edges.clear();
                        }
                    }
                });
            if ui
                .add(egui::TextEdit::singleline(&mut state.custom).hint_text(text("trim-custom")))
                .changed()
            {
                state.edges.clear();
            }
            let Ok(layout) = state.layout(extent) else {
                ui.weak(text("trim-layout-invalid"));
                return;
            };
            ui.checkbox(&mut state.wear, text("generator-edge-wear"));
            egui::CollapsingHeader::new(text("trim-transitions")).show(ui, |ui| {
                state
                    .edges
                    .resize(layout.strips.len() - 1, StripEdge::default());
                for (index, (edge, strips)) in state
                    .edges
                    .iter_mut()
                    .zip(layout.strips.windows(2))
                    .enumerate()
                {
                    ui.push_id(index, |ui| {
                        ui.label(format!("{} / {}", index + 1, index + 2));
                        crate::workspace::trim::edge_fields(
                            ui,
                            edge,
                            strips[0].height.min(strips[1].height),
                        );
                    });
                }
            });
            if ui
                .add_enabled(available, egui::Button::new(text("trim-build")))
                .clicked()
            {
                build = state.layout(extent).ok();
            }
        });
        if let Some(layout) = build {
            self.build_trim_sheet(layout, self.library.trim.wear);
        }
    }

    pub(crate) fn build_trim_sheet(&mut self, layout: TrimLayout, wear: bool) {
        if !self.session.has_document() {
            self.start_mix_at_extent(None, layout.extent);
        }
        if !self.messages.command.is_empty() {
            self.library.feedback = self.messages.command.clone();
            return;
        }
        let group = layout.group(
            text("trim-sheet"),
            |index| format!("{} {index}", text("trim-strip")),
            wear.then(|| WorldScale::new(self.surface_tile_metres())),
        );
        let token = self.next_library_token();
        self.action(UiAction::Request(CommandRequest::InsertGroup {
            token,
            group: Box::new(group),
            assets: Vec::new(),
            files: BTreeMap::new(),
            above: self.session.view_state().selected_layer,
        }));
        if self.messages.command.is_empty() {
            self.library.trim.open = false;
            self.library.feedback.clear();
            self.workspace.mix.trim_guides = true;
            self.action(UiAction::Request(CommandRequest::SetMode {
                mode: texelith_core::ViewMode::TwoD,
            }));
            self.expand_inserted_group();
        } else {
            self.library.feedback = self.messages.command.clone();
        }
    }
}
