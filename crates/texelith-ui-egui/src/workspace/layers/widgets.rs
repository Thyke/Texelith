//! Small row widgets: thumbnails, toggles, switches and channel dots.
use super::*;

pub(super) fn clip_label(clipped: bool) -> &'static str {
    if clipped {
        "unclip-layer"
    } else {
        "clip-to-below"
    }
}

pub(super) fn paint_clip_arrow(ui: &egui::Ui, rect: egui::Rect, color: egui::Color32) {
    let center = rect.center();
    let stroke = egui::Stroke::new(theme::ICON_STROKE, color);
    let tip = center + egui::vec2(4., 2.);
    ui.painter().add(egui::Shape::line(
        vec![
            center + egui::vec2(-3., -4.),
            center + egui::vec2(-3., 2.),
            tip,
        ],
        stroke,
    ));
    ui.painter().add(egui::Shape::line(
        vec![tip + egui::vec2(-3., -3.), tip, tip + egui::vec2(-3., 3.)],
        stroke,
    ));
}

/// The row dot of a project-linked layer: accent when its source project
/// changed (Update in Properties), red when the source is missing.
pub(super) fn source_dot(ui: &mut egui::Ui, state: crate::library::SourceState) {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(theme::SM), egui::Sense::hover());
    let (color, tip) = match state {
        crate::library::SourceState::Missing => {
            (ui.visuals().error_fg_color, "library-source-missing")
        }
        _ => (theme::ACCENT, "library-source-changed"),
    };
    ui.painter()
        .circle_filled(rect.center(), theme::XS - 1., color);
    response.on_hover_text(label(tip));
}

pub(super) fn layer_toggle_row(ui: &mut egui::Ui, key: &str, active: bool) -> egui::Response {
    ui.horizontal(|ui| {
        let text = label(key);
        ui.label(&text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            layer_switch(ui, &text, active)
        })
        .inner
    })
    .inner
}

pub(super) fn channel_swatch(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(15.), egui::Sense::hover());
    ui.painter().rect(
        rect,
        2.,
        color,
        egui::Stroke::new(1., ui.visuals().widgets.inactive.bg_stroke.color),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn layer_switch(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(34., 20.), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, active, label));
    let visuals = ui.style().interact(&response);
    let fill = if active {
        theme::ACCENT
    } else {
        visuals.bg_fill
    };
    ui.painter()
        .rect(rect, 10, fill, visuals.bg_stroke, egui::StrokeKind::Inside);
    let x = if active {
        rect.right() - 10.
    } else {
        rect.left() + 10.
    };
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7., theme::TEXT);
    response
}

pub(super) const MIX_THUMB: f32 = 36.;

/// Placeholder thumbnail: a solid layer shows its colour, others a kind icon.
/// Real previews arrive with the library thumbnails (F-8b).
pub(super) fn mix_thumbnail(ui: &mut egui::Ui, data: Option<&LayerRow>) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(MIX_THUMB), egui::Sense::hover());
    let solid = match data {
        Some(LayerRow::Material(MaterialLayer {
            source: MaterialPropertiesSource::Solid(values),
            ..
        })) => Some(values.albedo),
        _ => None,
    };
    if let Some([r, g, b]) = solid {
        let color = egui::Color32::from(egui::Rgba::from_rgb(r, g, b));
        ui.painter().rect_filled(rect, 4, color);
    } else {
        ui.painter().rect_filled(rect, 4, theme::RAISED);
        let icon = match data {
            None => Icon::Layers,
            Some(row) => row.metadata().4.unwrap_or(Icon::Brush),
        };
        studio::paint_icon(ui, icon, rect.center(), theme::ICON, theme::SECONDARY);
    }
    ui.painter().rect_stroke(
        rect,
        4,
        egui::Stroke::new(1., theme::SEPARATOR),
        egui::StrokeKind::Inside,
    );
    rect
}

/// Placeholder mask thumbnail until real previews exist: a grey ramp for a
/// layer with a mask (ringed in the accent colour while the mask view is
/// open), and an empty
/// outlined slot, where "+ Mask" lives, for a layer without one.
pub(super) fn mix_mask_thumbnail(ui: &mut egui::Ui, open: bool, has_mask: bool) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(MIX_THUMB), egui::Sense::hover());
    if !has_mask {
        ui.painter().rect_filled(rect, 2, theme::PANEL);
        ui.painter().rect_stroke(
            rect,
            2,
            egui::Stroke::new(1., theme::DISABLED),
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        let arm = theme::XS;
        let stroke = egui::Stroke::new(theme::ICON_STROKE, theme::SECONDARY);
        ui.painter()
            .hline(center.x - arm..=center.x + arm, center.y, stroke);
        ui.painter()
            .vline(center.x, center.y - arm..=center.y + arm, stroke);
        return rect;
    }
    let cell = MIX_THUMB / 4.;
    for y in 0..4 {
        for x in 0..4 {
            let min = rect.min + egui::vec2(x as f32, y as f32) * cell;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(min, egui::Vec2::splat(cell)),
                0.,
                egui::Color32::from_gray(30 + 32 * (x + y) as u8),
            );
        }
    }
    if open {
        // The open mask takes the row's selection highlight.
        ui.painter().rect_stroke(
            rect.expand(2.),
            3,
            egui::Stroke::new(2., theme::ACCENT),
            egui::StrokeKind::Outside,
        );
    } else {
        ui.painter().rect_stroke(
            rect,
            2,
            egui::Stroke::new(1., theme::SEPARATOR),
            egui::StrokeKind::Inside,
        );
    }
    rect
}

pub(super) fn channel_dots(ui: &mut egui::Ui, painted: [bool; 4]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::XS;
        for ((_, letter), lit) in PAINT_CHANNELS.into_iter().zip(painted) {
            let color = if lit { theme::ACCENT } else { theme::SECONDARY };
            let (dot, _) =
                ui.allocate_exact_size(egui::Vec2::splat(theme::XS), egui::Sense::hover());
            ui.painter().circle_filled(
                dot.center(),
                theme::XS / 2.,
                if lit { theme::SUCCESS } else { theme::DISABLED },
            );
            ui.label(egui::RichText::new(letter).size(theme::SMALL).color(color));
        }
    });
}

pub(super) fn channel_tooltip(painted: [bool; 4]) -> String {
    let names: Vec<_> = PAINT_CHANNELS
        .into_iter()
        .zip(painted)
        .filter(|(_, lit)| *lit)
        .map(|((port, _), _)| match port {
            OutputPort::Albedo => label("paint-color"),
            _ => material_ui::labels::text(material_ui::map_label(port.map_kind())),
        })
        .collect();
    let channels = if names.is_empty() {
        label("no-paint-channels")
    } else {
        names.join(", ")
    };
    format!("{}\n{channels}", label("layer-painted-channels"))
}
