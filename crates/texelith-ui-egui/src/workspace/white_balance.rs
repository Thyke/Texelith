//! White balance of the Material module's photo: the Albedo Properties row
//! and the neutral-grey pick on the 2D view.
use super::labels::text;
use crate::{
    command_adapter::UiAction, controls::Controls, theme, workspace::color_picker::CanvasPick,
};
use texelith_core::{MapKind, NodeId, ParameterAddress, ParameterId, ParameterValue};

/// Marks a canvas pick as a white-balance sample rather than a colour pick.
pub(crate) fn pick_id() -> egui::Id {
    egui::Id::unique("white-balance-pick")
}

impl Controls {
    /// The base photo's colour source and its current gain.
    pub(crate) fn white_balance_source(&self) -> Option<(NodeId, [f32; 3])> {
        let snapshot = self.session.snapshot()?;
        snapshot
            .graph
            .material_nodes()
            .iter()
            .find_map(|node| Some((node.id, node.params.white_balance()?)))
    }

    /// Swatch and gain values, the neutral-grey pick and Reset.
    pub(crate) fn white_balance_controls(&mut self, ui: &mut egui::Ui) {
        let Some((node, gain)) = self.white_balance_source() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label(text("white-balance"))
                .on_hover_text(text("white-balance-tip"));
            // The gain as a colour: its largest channel at full brightness.
            let peak = gain.iter().copied().fold(f32::EPSILON, f32::max);
            let shown = gain.map(|g| (g / peak).clamp(0., 1.));
            let (swatch, response) =
                ui.allocate_exact_size(egui::vec2(18., 14.), egui::Sense::hover());
            ui.painter().rect_filled(
                swatch,
                2.,
                egui::Color32::from(egui::Rgba::from_rgb(shown[0], shown[1], shown[2])),
            );
            response.on_hover_text(text("white-balance-tip"));
            ui.small(format!(
                "R {:.2} · G {:.2} · B {:.2}",
                gain[0], gain[1], gain[2]
            ));
        });
        ui.horizontal(|ui| {
            let sampling = self.inspectors.white_balance_sampling;
            let pick = theme::segment(ui, sampling, text("white-balance-pick"))
                .on_hover_text(text("white-balance-pick-tip"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("white-balance-pick", pick.rect);
            if pick.clicked() {
                self.inspectors.white_balance_sampling = !sampling;
                self.inspectors.white_balance_failed = false;
            }
            let reset = ui
                .add_enabled(
                    gain != [1.0; 3],
                    egui::Button::new(text("white-balance-reset")),
                )
                .on_hover_text(text("white-balance-reset-tip"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("white-balance-reset", reset.rect);
            if reset.clicked() {
                self.set_white_balance(node, [1.0; 3]);
            }
        });
        if self.inspectors.white_balance_sampling {
            ui.weak(text("white-balance-pick-hint"));
        } else if self.inspectors.white_balance_failed {
            ui.colored_label(theme::SECONDARY, text("white-balance-failed"));
        }
    }

    fn set_white_balance(&mut self, node: NodeId, gain: [f32; 3]) {
        self.action(UiAction::Change {
            address: ParameterAddress {
                node,
                parameter: ParameterId::WhiteBalance,
            },
            value: ParameterValue::Color(gain),
        });
    }

    /// Claims a click on the 2D view while the neutral-grey pick is armed.
    pub(crate) fn white_balance_canvas(
        &mut self,
        response: &egui::Response,
        uv: impl FnOnce(egui::Pos2) -> Option<[f32; 2]>,
    ) -> bool {
        if !self.inspectors.white_balance_sampling {
            return false;
        }
        if response.hovered() {
            response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(uv) = response.interact_pointer_pos().and_then(uv)
            && let Some(snapshot) = self.session.snapshot()
            && let Some(&output) = snapshot
                .graph
                .material_outputs()
                .and_then(|m| m.get(&MapKind::Albedo))
        {
            self.inspectors.canvas_pick = Some(CanvasPick {
                id: pick_id(),
                click_frame: response.ctx.cumulative_frame_nr(),
                generation: snapshot.generation,
                revision: self.session.document_revision(),
                output,
                uv,
                context: response.ctx.clone(),
            });
            self.inspectors.white_balance_sampling = false;
        }
        true
    }

    /// Turns the sampled final albedo (linear) neutral: one undoable change.
    pub(crate) fn complete_white_balance_pick(
        &mut self,
        request: &CanvasPick,
        result: Option<[f32; 3]>,
    ) {
        let valid = self.session.document_revision() == request.revision
            && self
                .session
                .snapshot()
                .is_some_and(|s| s.generation == request.generation);
        let gain = self.white_balance_source().and_then(|(node, current)| {
            let picked = result.filter(|_| valid)?;
            Some((node, texelith_core::white_balance_gain(picked, current)?))
        });
        match gain {
            Some((node, gain)) => {
                self.set_white_balance(node, gain);
                self.inspectors.white_balance_failed = !self.messages.command.is_empty();
            }
            None => self.inspectors.white_balance_failed = true,
        }
        request.context.request_repaint();
    }
}
