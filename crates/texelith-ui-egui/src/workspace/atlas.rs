use super::labels::text;
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    material_ui::{ImportKind, decode_source},
};
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind};
use texelith_core::{
    InputInterpretation, NodeId, NormalConvention, ParameterAddress, ParameterId, ParameterValue,
    SourceDescriptor, SurfaceMaps,
};
use texelith_gpu::TypedSourcePixels;

type Region = [f32; 4];

pub(super) struct Picker {
    node: NodeId,
    texture: egui::TextureHandle,
    alpha: Vec<u8>,
    islands: Option<Islands>,
    current: Option<Region>,
    start: Option<Pos2>,
}

struct Islands {
    labels: Vec<usize>,
    bounds: Vec<Region>,
}

fn islands(alpha: &[u8], [width, height]: [usize; 2]) -> Islands {
    let mut labels = vec![0; alpha.len()];
    let mut bounds = Vec::new();
    let mut pending = Vec::new();
    for first in 0..alpha.len() {
        if alpha[first] < 128 || labels[first] != 0 {
            continue;
        }
        let id = bounds.len() + 1;
        let mut min = [first % width, first / width];
        let mut max = min;
        pending.clear();
        pending.push(first);
        labels[first] = id;
        let mut head = 0;
        while head < pending.len() {
            let i = pending[head];
            head += 1;
            let (x, y) = (i % width, i / width);
            min = [min[0].min(x), min[1].min(y)];
            max = [max[0].max(x), max[1].max(y)];
            for j in [
                (x > 0).then(|| i - 1),
                (x + 1 < width).then(|| i + 1),
                (y > 0).then(|| i - width),
                (y + 1 < height).then(|| i + width),
            ]
            .into_iter()
            .flatten()
            {
                if alpha[j] >= 128 && labels[j] == 0 {
                    labels[j] = id;
                    pending.push(j);
                }
            }
        }
        if pending.len() < 4 {
            for &i in &pending {
                labels[i] = usize::MAX;
            }
        } else {
            bounds.push([
                min[0] as f32 / width as f32,
                min[1] as f32 / height as f32,
                (max[0] + 1) as f32 / width as f32,
                (max[1] + 1) as f32 / height as f32,
            ]);
        }
    }
    Islands { labels, bounds }
}

impl Picker {
    pub(super) fn detect(&mut self) {
        self.islands = Some(islands(&self.alpha, self.texture.size()));
    }
    #[cfg(any(test, feature = "harness"))]
    pub(super) fn first_island(&mut self) -> Option<Region> {
        self.detect();
        self.islands.as_ref()?.bounds.first().copied()
    }
}

impl Controls {
    pub(super) fn open_atlas(
        &mut self,
        ctx: &egui::Context,
        node: NodeId,
        maps: &SurfaceMaps<SourceDescriptor>,
    ) {
        match self.load_atlas(ctx, node, maps) {
            Ok(picker) => self.workspace.mix.atlas = Some(picker),
            Err(error) => self.messages.command = error,
        }
    }

    fn load_atlas(
        &self,
        ctx: &egui::Context,
        node: NodeId,
        maps: &SurfaceMaps<SourceDescriptor>,
    ) -> Result<Picker, String> {
        let descriptor = maps.opacity.as_ref().ok_or_else(|| text("atlas-missing"))?;
        let photo_alpha = descriptor.interpretation == InputInterpretation::SrgbPhoto;
        let path = self
            .project_source_path(descriptor)
            .ok_or_else(|| text("atlas-missing"))?;
        let upload = decode_source(
            path,
            if photo_alpha {
                ImportKind::Photo
            } else {
                ImportKind::Height
            },
            NormalConvention::OpenGl,
            true,
        )?;
        if upload.descriptor != *descriptor {
            return Err(text("atlas-missing"));
        }
        let color = maps
            .albedo
            .as_ref()
            .and_then(|s| self.project_source_path(s))
            .and_then(|p| texelith_io::decode_path(p, texelith_io::ColorIntent::PhotoSrgb).ok());
        let (w, h) = (
            descriptor.extent.width as usize,
            descriptor.extent.height as usize,
        );
        let longest = w.max(h);
        let size = [w, h].map(|v| (v * longest.min(1024) / longest).max(1));
        let mut alpha = Vec::with_capacity(size[0] * size[1]);
        let mut pixels = Vec::with_capacity(alpha.capacity());
        for y in 0..size[1] {
            for x in 0..size[0] {
                let sample = |v: usize, axis: usize, extent: usize| {
                    ((2 * v + 1) * extent) / (2 * size[axis])
                };
                let i = sample(y, 1, h) * w + sample(x, 0, w);
                let a = match &upload.pixels {
                    TypedSourcePixels::Rgba8 { pixels, .. } => {
                        pixels[4 * i + if photo_alpha { 3 } else { 0 }]
                    }
                    TypedSourcePixels::HeightU16(p) => ((u32::from(p[i]) + 128) / 257) as u8,
                    TypedSourcePixels::HeightF32(p) => (p[i].clamp(0., 1.) * 255.).round() as u8,
                    TypedSourcePixels::NormalRgb8 { .. } => return Err(text("atlas-missing")),
                };
                alpha.push(a);
                let rgb = color.as_ref().map_or([255; 3], |c| {
                    let i = 4
                        * (sample(y, 1, c.height as usize) * c.width as usize
                            + sample(x, 0, c.width as usize));
                    [c.rgba8[i], c.rgba8[i + 1], c.rgba8[i + 2]]
                });
                pixels.push(Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], a));
            }
        }
        let texture = ctx.load_texture(
            "atlas-sheet",
            egui::ColorImage::new(size, pixels),
            egui::TextureOptions::LINEAR,
        );
        Ok(Picker {
            node,
            texture,
            alpha,
            islands: None,
            current: maps.region,
            start: None,
        })
    }

    pub(crate) fn atlas_canvas(&mut self, ui: &mut egui::Ui) -> bool {
        let doc = self.doc_mut();
        let Some(picker) = &mut doc.workspace.mix.atlas else {
            return false;
        };
        if doc.session.view_state().selected_layer != Some(picker.node) {
            self.workspace.mix.atlas = None;
            return false;
        }
        let mut selection = None;
        let mut close = ui.input(|i| i.key_pressed(egui::Key::Escape));
        ui.horizontal_wrapped(|ui| {
            if ui.button(text("atlas-detect")).clicked() {
                picker.detect();
            }
            if ui.button(text("atlas-full")).clicked() {
                selection = Some(None);
            }
            close |= ui.button(text("atlas-cancel")).clicked();
        });
        ui.label(text(match &picker.islands {
            None => "atlas-drag",
            Some(i) if i.bounds.is_empty() => "atlas-empty",
            Some(_) => "atlas-click",
        }));
        let slot = ui.available_rect_before_wrap();
        let scale = (slot.width() / picker.texture.size_vec2().x)
            .min(slot.height() / picker.texture.size_vec2().y)
            .max(0.01);
        let rect = Rect::from_center_size(slot.center(), picker.texture.size_vec2() * scale);
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., Color32::from_gray(48));
        painter.image(
            picker.texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
        let uv = |p: Pos2| -> Pos2 {
            egui::pos2(
                ((p.x - rect.left()) / rect.width()).clamp(0., 1.),
                ((p.y - rect.top()) / rect.height()).clamp(0., 1.),
            )
        };
        let outline = |r: Region, color| {
            let area = Rect::from_min_max(
                rect.lerp_inside(egui::vec2(r[0], r[1])),
                rect.lerp_inside(egui::vec2(r[2], r[3])),
            );
            painter.rect_stroke(area, 0., Stroke::new(2., color), StrokeKind::Inside);
        };
        if let Some(islands) = &picker.islands {
            for &region in &islands.bounds {
                outline(region, Color32::LIGHT_BLUE);
            }
        }
        if let Some(region) = picker.current {
            outline(region, Color32::WHITE);
        }
        if response.drag_started() {
            picker.start = ui.input(|i| i.pointer.press_origin()).map(uv);
        }
        if let (Some(start), Some(end)) = (picker.start, response.interact_pointer_pos().map(uv)) {
            let r = Rect::from_two_pos(start, end);
            let region = [r.min.x, r.min.y, r.max.x, r.max.y];
            outline(region, Color32::YELLOW);
            if response.drag_stopped() && r.is_positive() {
                selection = Some(Some(region));
            }
        }
        if response.drag_stopped() {
            picker.start = None;
        }
        if response.clicked()
            && let Some(islands) = &picker.islands
            && let Some(p) = response.interact_pointer_pos().map(uv)
        {
            let [w, h] = picker.texture.size();
            let i =
                ((p.y * h as f32) as usize).min(h - 1) * w + ((p.x * w as f32) as usize).min(w - 1);
            if let Some(region) = islands.bounds.get(islands.labels[i].wrapping_sub(1)) {
                selection = Some(Some(*region));
            }
        }
        let node = picker.node;
        if close || selection.is_some() {
            self.workspace.mix.atlas = None;
        }
        if let Some(region) = selection {
            self.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::AtlasRegion,
                },
                value: ParameterValue::AtlasRegion(region),
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_detects_three_islands_and_discards_specks() {
        let mut alpha = vec![0; 32 * 16];
        for (x, y) in [(1, 1), (12, 7), (25, 2)] {
            for row in y..y + 4 {
                alpha[row * 32 + x..row * 32 + x + 3].fill(128);
            }
        }
        alpha[31] = 255;
        alpha[30] = 127;
        let found = islands(&alpha, [32, 16]);
        assert_eq!(found.bounds.len(), 3);
        assert_eq!(found.bounds[0], [1. / 32., 1. / 16., 4. / 32., 5. / 16.]);
        assert_eq!(found.labels[31], usize::MAX);
    }
}
