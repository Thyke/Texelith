use crate::{controls::Controls, theme, workspace::labels::text};
use egui::{
    Color32, Context, Id, Pos2, Rect, Response, Sense, Ui,
    ecolor::{Hsva, gamma_from_linear, linear_from_gamma},
};
use texelith_core::{MapKind, OutputRef};

const PICKER: &str = "material-color-picker";

pub(crate) fn eyedropper_active(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<Picker>(Id::unique(PICKER)))
        .is_some_and(|picker| picker.sampling && picker.frame == ctx.cumulative_frame_nr())
}

#[derive(Clone)]
struct Picker {
    id: Id,
    original: [f32; 3],
    color: [f32; 3],
    hsv: Hsva,
    hex: String,
    live: bool,
    sampling: bool,
    waiting: Option<u64>,
    failed: bool,
    frame: u64,
}

pub(crate) struct CanvasPick {
    pub id: Id,
    pub click_frame: u64,
    pub generation: u64,
    pub revision: u64,
    pub output: OutputRef,
    pub uv: [f32; 2],
    pub context: Context,
}

impl Picker {
    fn update(&mut self, color: [f32; 3]) {
        self.color = color;
        let hsv = Hsva::from_rgb(color.map(gamma_from_linear));
        self.hsv.v = hsv.v;
        if hsv.v > 0.0 {
            self.hsv.s = hsv.s;
        }
        if hsv.s > 0.0 {
            self.hsv.h = hsv.h;
        }
        self.hex = encode_hex(color);
    }
}

fn hsv_display(hsv: Hsva) -> Color32 {
    let [r, g, b] = hsv.to_rgb().map(linear_from_gamma);
    egui::Rgba::from_rgb(r, g, b).into()
}

fn encode_hex(color: [f32; 3]) -> String {
    let [r, g, b] = color.map(egui::ecolor::gamma_u8_from_linear_f32);
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn decode_hex(hex: &str) -> Option<[f32; 3]> {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b].map(egui::ecolor::linear_f32_from_gamma_u8))
}

pub(crate) fn swatch(ui: &mut Ui, rgb: &mut [f32; 3]) -> Response {
    let mut response = ui
        .add(
            egui::Button::new(" ")
                .fill(egui::Rgba::from_rgb(rgb[0], rgb[1], rgb[2]))
                .min_size(egui::vec2(30.0, 19.0)),
        )
        .on_hover_text(text("color-picker"));
    let key = Id::unique(PICKER);
    let current = ui.data(|data| data.get_temp::<Picker>(key));
    #[cfg(any(test, feature = "harness"))]
    let open_armed = ui
        .data_mut(|data| data.remove_temp::<bool>(key.with("open-armed")))
        .is_some();
    #[cfg(not(any(test, feature = "harness")))]
    let open_armed = false;
    let mut picker = if let Some(picker) = current.filter(|p| p.id == response.id) {
        picker
    } else if response.clicked() || open_armed {
        Picker {
            id: response.id,
            original: *rgb,
            color: *rgb,
            hex: encode_hex(*rgb),
            hsv: Hsva::from_rgb(rgb.map(gamma_from_linear)),
            live: true,
            sampling: open_armed,
            waiting: None,
            failed: false,
            frame: 0,
        }
    } else {
        return response;
    };
    picker.frame = ui.ctx().cumulative_frame_nr();
    let mut open = true;
    let mut apply = false;
    let mut cancel = false;
    egui::Window::new(text("color-picker"))
        .id(response.id.with(PICKER))
        .default_pos(egui::pos2(
            response.rect.right() + 8.0,
            response
                .rect
                .top()
                .min(ui.ctx().content_rect().bottom() - 500.0)
                .max(8.0),
        ))
        .resizable(false)
        .collapsible(false)
        .open(&mut open)
        .show(ui.ctx(), |ui| {
            picker_controls(ui, &mut picker);
            ui.horizontal(|ui| {
                apply = ui.button(text("color-apply")).clicked();
                cancel = ui.button(text("color-cancel")).clicked();
            });
        });
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        if picker.sampling || picker.waiting.is_some() {
            picker.sampling = false;
            picker.waiting = None;
        } else {
            cancel = true;
        }
    }
    let close = apply || cancel || !open;
    let next = if cancel || !open {
        picker.original
    } else if apply || picker.live {
        picker.color
    } else {
        *rgb
    };
    if next != *rgb {
        *rgb = next;
        response.mark_changed();
    }
    ui.data_mut(|data| {
        if close {
            data.remove::<Picker>(key);
        } else {
            data.insert_temp(key, picker);
        }
    });
    response
}

#[cfg(any(test, feature = "harness"))]
pub(crate) fn open_armed_for_capture(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(PICKER).with("open-armed"), true));
}

#[cfg(test)]
pub(crate) fn sampled_for_test(ctx: &Context) -> Option<[f32; 3]> {
    let picker = ctx.data(|data| data.get_temp::<Picker>(Id::unique(PICKER)))?;
    (!picker.sampling && picker.waiting.is_none() && !picker.failed).then_some(picker.color)
}

fn picker_controls(ui: &mut Ui, picker: &mut Picker) {
    let mut hsv = picker.hsv;
    ui.horizontal(|ui| {
        let (sv, response) =
            ui.allocate_exact_size(egui::vec2(176.0, 176.0), Sense::click_and_drag());
        color_plane(ui, sv, 12, 12, |s, y| {
            hsv_display(Hsva {
                s,
                v: 1.0 - y,
                ..hsv
            })
        });
        if let Some(pos) = response.interact_pointer_pos() {
            hsv.s = ((pos.x - sv.left()) / sv.width()).clamp(0.0, 1.0);
            hsv.v = (1.0 - (pos.y - sv.top()) / sv.height()).clamp(0.0, 1.0);
        }
        let marker = egui::pos2(
            egui::lerp(sv.x_range(), hsv.s),
            egui::lerp(sv.y_range(), 1.0 - hsv.v),
        );
        for (width, color) in [(3.0, Color32::BLACK), (1.25, Color32::WHITE)] {
            ui.painter()
                .circle_stroke(marker, 5.0, egui::Stroke::new(width, color));
        }
        let (strip, response) =
            ui.allocate_exact_size(egui::vec2(17.0, 176.0), Sense::click_and_drag());
        color_plane(ui, strip, 1, 36, |_, h| {
            hsv_display(Hsva {
                h,
                s: 1.0,
                v: 1.0,
                a: 1.0,
            })
        });
        if let Some(pos) = response.interact_pointer_pos() {
            hsv.h = ((pos.y - strip.top()) / strip.height()).clamp(0.0, 1.0);
        }
        let y = egui::lerp(strip.y_range(), hsv.h);
        ui.painter()
            .hline(strip.x_range(), y, (3.0, Color32::BLACK));
        ui.painter()
            .hline(strip.x_range(), y, (1.25, Color32::WHITE));
    });
    egui::Grid::new("color-fields").show(ui, |ui| {
        let mut rgb = picker.color.map(egui::ecolor::gamma_u8_from_linear_f32);
        ui.label("RGB");
        let mut changed = false;
        for value in &mut rgb {
            changed |= ui.add(egui::DragValue::new(value).range(0..=255)).changed();
        }
        if changed {
            picker.update(rgb.map(egui::ecolor::linear_f32_from_gamma_u8));
            hsv = picker.hsv;
        }
        ui.end_row();
        ui.label("HSV");
        for (value, max, suffix) in [
            (&mut hsv.h, 360.0, "°"),
            (&mut hsv.s, 100.0, "%"),
            (&mut hsv.v, 100.0, "%"),
        ] {
            let mut display = *value * max;
            if ui
                .add(
                    egui::DragValue::new(&mut display)
                        .range(0.0..=max)
                        .fixed_decimals(0)
                        .suffix(suffix),
                )
                .changed()
            {
                *value = display / max;
            }
        }
        ui.end_row();
    });
    if hsv != picker.hsv {
        picker.hsv = hsv;
        picker.color = hsv.to_rgb().map(linear_from_gamma);
        picker.hex = encode_hex(picker.color);
    }
    ui.horizontal(|ui| {
        ui.label(text("color-hex"));
        let field = ui.add(
            egui::TextEdit::singleline(&mut picker.hex)
                .desired_width(70.0)
                .char_limit(7),
        );
        if field.changed()
            && let Some(color) = decode_hex(&picker.hex)
        {
            let hex = picker.hex.clone();
            picker.update(color);
            picker.hex = hex;
        }
        if field.lost_focus() && !field.changed() {
            picker.hex = encode_hex(picker.color);
        }
        let (swatch, _) = ui.allocate_exact_size(egui::vec2(50.0, 19.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch, 2.0, Color32::from(Hsva::from_rgb(picker.color)));
    });
    ui.checkbox(&mut picker.live, text("color-live"));
    if ui
        .selectable_label(
            picker.sampling || picker.waiting.is_some(),
            text("color-eyedropper"),
        )
        .clicked()
    {
        picker.sampling = !picker.sampling;
        picker.waiting = None;
        picker.failed = false;
    }
    if picker.sampling || picker.waiting.is_some() {
        ui.weak(text(if picker.waiting.is_some() {
            "color-sampling"
        } else {
            "color-pick-hint"
        }));
    } else if picker.failed {
        ui.colored_label(theme::SECONDARY, text("color-sample-failed"));
    }
}

fn color_plane(ui: &Ui, rect: Rect, columns: u32, rows: u32, color: impl Fn(f32, f32) -> Color32) {
    let mut mesh = egui::Mesh::default();
    for y in 0..=rows {
        for x in 0..=columns {
            let u = x as f32 / columns as f32;
            let v = y as f32 / rows as f32;
            mesh.colored_vertex(
                Pos2::new(egui::lerp(rect.x_range(), u), egui::lerp(rect.y_range(), v)),
                color(u, v),
            );
            if x < columns && y < rows {
                let i = y * (columns + 1) + x;
                mesh.add_triangle(i, i + 1, i + columns + 1);
                mesh.add_triangle(i + 1, i + columns + 2, i + columns + 1);
            }
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

impl Controls {
    /// Claims an armed viewport interaction before any paint or camera tool.
    pub(crate) fn canvas_eyedropper(
        &mut self,
        response: &Response,
        uv: impl FnOnce(Pos2) -> Option<[f32; 2]>,
    ) -> bool {
        let ctx = &response.ctx;
        let key = Id::unique(PICKER);
        let Some(mut picker) = ctx.data(|data| data.get_temp::<Picker>(key)) else {
            return false;
        };
        if !picker.sampling || picker.frame != ctx.cumulative_frame_nr() {
            return false;
        }
        if response.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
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
                id: picker.id,
                click_frame: picker.frame,
                generation: snapshot.generation,
                revision: self.session.document_revision(),
                output,
                uv,
                context: ctx.clone(),
            });
            picker.sampling = false;
            picker.waiting = Some(picker.frame);
            ctx.data_mut(|data| data.insert_temp(key, picker));
        }
        true
    }

    pub(crate) fn complete_canvas_pick(&mut self, request: CanvasPick, result: Option<[f32; 3]>) {
        if request.id == crate::workspace::white_balance::pick_id() {
            self.complete_white_balance_pick(&request, result);
            return;
        }
        let valid = self.session.document_revision() == request.revision
            && self
                .session
                .snapshot()
                .is_some_and(|s| s.generation == request.generation);
        let ctx = request.context;
        let key = Id::unique(PICKER);
        ctx.data_mut(|data| {
            if let Some(mut picker) = data.get_temp::<Picker>(key)
                && picker.id == request.id
                && picker.waiting == Some(request.click_frame)
            {
                if let Some(color) = result.filter(|_| valid) {
                    picker.update(color.map(|value| value.clamp(0.0, 1.0)));
                } else {
                    picker.failed = true;
                }
                picker.waiting = None;
                data.insert_temp(key, picker);
            }
        });
        ctx.request_repaint();
    }
}
