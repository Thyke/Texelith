//! Centre of the Pack workspace: the packed output in 2D with channel
//! isolation and an original/compressed comparison, above the VRAM estimate.
use super::*;
use crate::theme;
use egui::{Color32, RichText, Ui, pos2, vec2};

/// RGBA8 shown for `view`: one channel as grey, or RGB; compressed or the
/// difference ×8 when the format is block compressed.
pub(crate) fn display_pixels(preview: &PreviewImages, view: View) -> Vec<u8> {
    let compressed = preview.compressed.as_ref();
    let base = match compressed {
        Some(decoded) if view.compressed => decoded,
        _ => &preview.original,
    };
    let mut out = Vec::with_capacity(base.len());
    for (index, pixel) in base.as_chunks::<4>().0.iter().enumerate() {
        let mut rgba = [pixel[0], pixel[1], pixel[2], 255];
        if view.difference
            && let Some(decoded) = compressed
        {
            let original = &preview.original[index * 4..index * 4 + 4];
            let decoded = &decoded[index * 4..index * 4 + 4];
            for (c, value) in rgba.iter_mut().enumerate() {
                *value = (u32::from(original[c].abs_diff(decoded[c])) * 8).min(255) as u8;
            }
        }
        if let Some(channel) = view.channel {
            let channel = channel.min(3);
            let value = if view.difference && compressed.is_some() {
                rgba[channel]
            } else {
                pixel[channel]
            };
            rgba = [value, value, value, 255];
        }
        rgba[3] = 255;
        out.extend(rgba);
    }
    out
}

impl Controls {
    /// Viewport slot of the Pack workspace.
    pub fn show_pack_center(&mut self, ui: &mut Ui) {
        let bounds = ui.available_rect_before_wrap();
        ui.painter().rect_filled(bounds, 0, theme::BACKGROUND);
        if self.pack.sets.is_empty() {
            self.pack_empty_state(ui, bounds);
            return;
        }
        // Sized to the panel's measured content (header, one row per output,
        // the set and overall totals); it scrolls only past half the height.
        let rows = self
            .pack
            .selected()
            .map_or(0, |set| self.pack.set_vram(set).len());
        let content = if self.pack.vram_content_height > 0. {
            self.pack.vram_content_height
        } else {
            40. + (rows + 2) as f32 * 26.
        };
        let vram_height = (content + 2. * theme::SM).clamp(120., bounds.height() * 0.5);
        let split = bounds.bottom() - vram_height;
        let mut top = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    bounds.min,
                    pos2(bounds.right(), split),
                ))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        self.pack_view_bar(&mut top);
        let area = top.available_rect_before_wrap().shrink(theme::LG);
        self.pack.layout.preview = Some(area);
        self.pack_image(&mut top, area);
        ui.painter().hline(
            bounds.x_range(),
            split,
            egui::Stroke::new(1., theme::SEPARATOR),
        );
        let vram_rect = egui::Rect::from_min_max(pos2(bounds.left(), split), bounds.max)
            .shrink2(vec2(theme::LG, theme::XS));
        let mut bottom = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(vram_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let scroll = egui::ScrollArea::vertical()
            .id_salt("pack-vram")
            .auto_shrink([false, false])
            .show(&mut bottom, |ui| self.pack_vram(ui));
        self.pack.layout.vram = Some(scroll.inner_rect);
        let measured = scroll.content_size.y;
        if (measured - self.pack.vram_content_height).abs() > 0.5 {
            self.pack.vram_content_height = measured;
            ui.ctx().request_repaint();
        }
        ui.advance_cursor_after_rect(bounds);
    }

    fn pack_empty_state(&mut self, ui: &mut Ui, bounds: egui::Rect) {
        let card = egui::Rect::from_center_size(bounds.center(), vec2(520., 200.));
        let painter = ui.painter();
        painter.rect(
            card,
            theme::RADIUS,
            theme::PANEL,
            egui::Stroke::new(1., theme::SEPARATOR),
            egui::StrokeKind::Inside,
        );
        // Three channel tiles merging into one packed tile.
        let tile = 34.;
        let top = card.top() + theme::XL;
        for (i, color) in [
            Color32::from_rgb(200, 80, 70),
            Color32::from_rgb(90, 180, 90),
            Color32::from_rgb(80, 120, 210),
        ]
        .into_iter()
        .enumerate()
        {
            let x = card.center().x - 120. + i as f32 * (tile + theme::SM);
            painter.rect_filled(
                egui::Rect::from_min_size(pos2(x, top), Vec2::splat(tile)),
                4,
                color,
            );
        }
        painter.text(
            pos2(card.center().x + 30., top + tile / 2.),
            egui::Align2::CENTER_CENTER,
            "→",
            egui::FontId::proportional(24.),
            theme::TEXT,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(pos2(card.center().x + 60., top), Vec2::splat(tile)),
            4,
            Color32::from_rgb(170, 130, 160),
        );
        let mut inner = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(card.shrink(theme::XL).translate(vec2(0., tile + theme::LG)))
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        inner.label(
            RichText::new(text("pack-drop-title")).font(theme::semibold(&inner, theme::TITLE)),
        );
        inner.add(
            egui::Label::new(RichText::new(text("pack-drop-hint")).color(theme::SECONDARY)).wrap(),
        );
        if inner.button(text("pack-add-folder")).clicked() {
            self.pack_add_folder();
        }
    }

    fn pack_view_bar(&mut self, ui: &mut Ui) {
        let compressed_available = self
            .pack
            .preview
            .as_ref()
            .is_some_and(|(_, preview)| preview.compressed.is_some());
        // The choice is kept while a new preview is computed; lossless
        // previews simply show the original.
        ui.add_space(theme::SM);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(theme::LG);
            ui.spacing_mut().item_spacing.x = theme::XS;
            let set = self.pack.selected().cloned();
            for (index, output) in self.pack.profile.outputs.iter().enumerate() {
                if set.as_ref().is_some_and(|set| set.skips(output)) {
                    continue;
                }
                let selected = index == self.pack.selected_output;
                let response = theme::accent_segment(
                    ui,
                    selected,
                    format!("{} · {}", output.suffix, output.format.label()),
                    theme::RADIUS,
                )
                .on_hover_text(output_label(&output.label));
                self.pack.layout.output_tabs.push(response.rect);
                if response.clicked() {
                    self.pack.selected_output = index;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(theme::LG);
            ui.spacing_mut().item_spacing.x = theme::XS;
            let channels = self
                .pack
                .profile
                .outputs
                .get(self.pack.selected_output)
                .map_or(4, |output| output.channels.len());
            for (slot, (channel, label)) in [
                (None, text("pack-all-channels")),
                (Some(0), "R".to_owned()),
                (Some(1), "G".to_owned()),
                (Some(2), "B".to_owned()),
                (Some(3), "A".to_owned()),
            ]
            .into_iter()
            .enumerate()
            {
                let enabled = channel.is_none_or(|c| c < channels);
                let response = ui
                    .add_enabled_ui(enabled, |ui| {
                        theme::segment(ui, self.pack.view.channel == channel, label)
                    })
                    .inner;
                self.pack.layout.channel_buttons[slot] = Some(response.rect);
                if response.clicked() {
                    self.pack.view.channel = channel;
                }
            }
            if self.pack.view.channel.is_some_and(|c| c >= channels) {
                self.pack.view.channel = None;
            }
            ui.separator();
            let showing_compressed = self.pack.view.compressed && compressed_available;
            for (slot, compressed, key) in
                [(0, false, "pack-original"), (1, true, "pack-compressed")]
            {
                let response = ui
                    .add_enabled_ui(compressed_available || !compressed, |ui| {
                        theme::segment(ui, showing_compressed == compressed, text(key))
                    })
                    .inner
                    .on_disabled_hover_text(text("pack-lossless"));
                self.pack.layout.compare[slot] = Some(response.rect);
                if response.clicked() {
                    self.pack.view.compressed = compressed;
                }
            }
            let mut difference_on = self.pack.view.difference && compressed_available;
            let difference = ui
                .add_enabled(
                    compressed_available,
                    egui::Checkbox::new(&mut difference_on, text("pack-difference")),
                )
                .on_disabled_hover_text(text("pack-lossless"));
            if difference.changed() {
                self.pack.view.difference = difference_on;
            }
            self.pack.layout.difference = Some(difference.rect);
            if self.pack.scanning
                || (!self.pack.preview_current() && self.pack.preview_error.is_none())
            {
                ui.spinner();
            }
        });
    }

    fn pack_image(&mut self, ui: &mut Ui, area: egui::Rect) {
        let Some((key, preview)) = &self.pack.preview else {
            if let Some(error) = &self.pack.preview_error {
                ui.painter().text(
                    area.center(),
                    egui::Align2::CENTER_CENTER,
                    error,
                    egui::FontId::proportional(theme::BODY),
                    ui.visuals().error_fg_color,
                );
            }
            return;
        };
        let texture_key = (*key, self.pack.view);
        if self
            .pack
            .texture
            .as_ref()
            .is_none_or(|(known, _)| *known != texture_key)
        {
            let pixels = display_pixels(preview, self.pack.view);
            let image = egui::ColorImage::from_rgba_unmultiplied(preview.size, &pixels);
            let handle =
                ui.ctx()
                    .load_texture("pack-preview", image, egui::TextureOptions::NEAREST);
            self.pack.texture = Some((texture_key, handle));
        }
        let Some((_, texture)) = &self.pack.texture else {
            return;
        };
        let [w, h] = preview.size.map(|d| d as f32);
        // Leave room under the image for its caption.
        let caption = theme::XL;
        let scale = (area.width() / w)
            .min((area.height() - caption) / h)
            .max(0.01);
        let rect = egui::Rect::from_center_size(
            area.center() - vec2(0., caption / 2.),
            vec2(w * scale, h * scale),
        );
        let painter = ui.painter();
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        painter.rect_stroke(
            rect,
            0,
            egui::Stroke::new(1., theme::SEPARATOR),
            egui::StrokeKind::Outside,
        );
        let mut caption = with(
            "pack-preview-size",
            &[(
                "size",
                FluentValue::from(format!("{} × {}", preview.size[0], preview.size[1])),
            )],
        );
        for note in &preview.notes {
            caption.push_str(" · ");
            caption.push_str(&with(
                "pack-normalized",
                &[("file", FluentValue::from(note.as_str()))],
            ));
        }
        painter.text(
            pos2(rect.center().x, rect.bottom() + theme::SM),
            egui::Align2::CENTER_TOP,
            caption,
            egui::FontId::proportional(theme::SMALL),
            theme::SECONDARY,
        );
    }

    fn pack_vram(&mut self, ui: &mut Ui) {
        let response = ui.vertical(|ui| {
            ui.add_space(theme::XS);
            ui.horizontal(|ui| {
                theme::section_label(ui, text("pack-vram"))
                    .on_hover_text(text("pack-vram-formula"));
                ui.weak("(?)").on_hover_text(text("pack-vram-formula"));
            });
            let Some(set) = self.pack.selected().cloned() else {
                return;
            };
            let rows = self.pack.set_vram(&set);
            let set_total: u64 = rows.iter().map(|(_, bytes)| bytes).sum();
            let all_total = self.pack.total_vram();
            let largest = rows.iter().map(|(_, b)| *b).max().unwrap_or(1).max(1);
            let label_width = 150.;
            let value_width = 90.;
            let bar = |ui: &mut Ui, label: String, bytes: u64, of: u64, color: Color32| {
                ui.horizontal(|ui| {
                    ui.set_min_height(18.);
                    ui.allocate_ui_with_layout(
                        vec2(label_width, 16.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(label_width);
                            ui.add(
                                egui::Label::new(RichText::new(label).size(theme::SMALL))
                                    .truncate(),
                            );
                        },
                    );
                    let width = (ui.available_width() - value_width).max(40.);
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 10.), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 3, theme::RAISED);
                    let fraction = (bytes as f32 / of.max(1) as f32).clamp(0., 1.);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            rect.min,
                            vec2(rect.width() * fraction, rect.height()),
                        ),
                        3,
                        color,
                    );
                    ui.label(
                        RichText::new(mebibytes(bytes))
                            .size(theme::SMALL)
                            .monospace(),
                    );
                })
                .response
                .rect
            };
            for (index, bytes) in &rows {
                let output = &self.pack.profile.outputs[*index];
                bar(
                    ui,
                    format!("{} · {}", output.suffix, output.format.label()),
                    *bytes,
                    largest,
                    theme::ACCENT.gamma_multiply(0.8),
                );
            }
            ui.separator();
            bar(
                ui,
                text("pack-vram-set"),
                set_total,
                all_total.max(set_total),
                theme::ACCENT,
            );
            let total = bar(
                ui,
                text("pack-vram-total"),
                all_total,
                all_total,
                theme::SUCCESS,
            );
            self.pack.layout.vram_total = Some(total);
        });
        self.pack.layout.vram_rows = Some(response.response.rect);
    }
}

use egui::Vec2;
