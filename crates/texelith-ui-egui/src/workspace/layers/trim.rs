use super::{labels::text, library::LibraryDrag};
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    library::{BakeJob, BakePurpose, ItemKind, SOLIDS, normalized_path_key},
};
use texelith_core::{Extent, NodeId, StripEdge, SurfaceSource, TrimLayout, TrimProfile};

const GUIDE: egui::Stroke = egui::Stroke {
    width: 1.0,
    // `Color32::from_white_alpha(180)`, which is not const.
    color: egui::Color32::from_rgba_premultiplied(180, 180, 180, 180),
};

/// "Strip 2   2048 × 128 px" on a dark plate at `pos`.
fn strip_label(
    painter: &egui::Painter,
    pos: egui::Pos2,
    index: usize,
    extent: Extent,
    height: u32,
) {
    let label = format!(
        "{} {}   {} × {} px",
        text("trim-strip"),
        index + 1,
        extent.width,
        height
    );
    let galley = painter.layout_no_wrap(label, egui::FontId::monospace(11.0), egui::Color32::WHITE);
    painter.rect_filled(
        egui::Rect::from_min_size(pos, galley.size()).expand(2.0),
        2.0,
        egui::Color32::from_black_alpha(170),
    );
    painter.galley(pos, galley, egui::Color32::WHITE);
}

const PROFILES: [(TrimProfile, &str); 4] = [
    (TrimProfile::Flat, "trim-flat"),
    (TrimProfile::Bevel, "trim-bevel"),
    (TrimProfile::Chamfer, "trim-chamfer"),
    (TrimProfile::Groove, "trim-groove"),
];

pub(crate) fn edge_fields(ui: &mut egui::Ui, edge: &mut StripEdge, max_width: u32) {
    ui.horizontal_wrapped(|ui| {
        let label = PROFILES
            .iter()
            .find(|(profile, _)| *profile == edge.profile)
            .unwrap()
            .1;
        egui::ComboBox::from_id_salt("trim-profile")
            .selected_text(text(label))
            .show_ui(ui, |ui| {
                for (profile, key) in PROFILES {
                    if ui
                        .selectable_value(&mut edge.profile, profile, text(key))
                        .clicked()
                        && profile != TrimProfile::Flat
                        && edge.width == 0
                    {
                        edge.width = max_width.min(12);
                        edge.depth = 0.08;
                    }
                }
            });
        if edge.profile != TrimProfile::Flat {
            ui.label(text("trim-width"));
            ui.add(
                egui::DragValue::new(&mut edge.width)
                    .range(1..=max_width)
                    .suffix(" px"),
            );
            ui.label(text("trim-depth"));
            ui.add(
                egui::DragValue::new(&mut edge.depth)
                    .range(0.0..=1.0)
                    .speed(0.005),
            );
        }
    });
}

impl Controls {
    pub(crate) fn has_trim_strips(&self) -> bool {
        self.session
            .layer_document()
            .is_some_and(|doc| TrimLayout::authored(&doc.layers).next().is_some())
    }

    /// Paint and interact in the exact canvas rect used by the map and brush.
    pub(crate) fn trim_canvas(&mut self, ui: &egui::Ui, rect: egui::Rect) -> bool {
        let Some(doc) = self.session.layer_document() else {
            return false;
        };
        let mut strips: Vec<_> = TrimLayout::authored(&doc.layers).collect();
        if strips.is_empty() {
            return false;
        }
        strips.sort_by_key(|(id, _, strip)| (strip.top, *id));
        let clip = rect.intersect(ui.clip_rect());
        let painter = ui.painter().with_clip_rect(clip);
        let mut fill = None;
        for (index, &(id, extent, strip)) in strips.iter().enumerate() {
            let y = |pixel| rect.top() + pixel as f32 * rect.height() / extent.height as f32;
            let top = y(strip.top);
            let bottom = y(strip.top + strip.height);
            let region = egui::Rect::from_min_max(
                egui::pos2(rect.left(), top),
                egui::pos2(rect.right(), bottom),
            );
            if !region.intersects(clip) {
                continue;
            }
            let response = ui.interact(
                region.intersect(clip),
                ui.scope_id().with(("trim-strip", id.0)),
                egui::Sense::hover(),
            );
            let hovered = response.dnd_hover_payload::<LibraryDrag>().is_some();
            if let Some(entry) = response.dnd_release_payload::<LibraryDrag>() {
                fill = Some((id.node(), *entry));
            }
            if hovered {
                painter.rect_filled(region, 0.0, egui::Color32::from_white_alpha(30));
            }
            if self.workspace.mix.trim_guides {
                painter.line_segment([region.left_top(), region.right_top()], GUIDE);
                if bottom - top >= 15.0 {
                    strip_label(
                        &painter,
                        egui::pos2(clip.left() + 8.0, top + 3.0),
                        index,
                        extent,
                        strip.height,
                    );
                }
            }
        }
        if let Some((node, entry)) = fill {
            self.fill_trim_from_library(node, entry);
            return true;
        }
        false
    }

    /// The trim strip at material height `v` (0 at the top of the canvas),
    /// with its index in top-to-bottom order.
    fn trim_strip_at(&self, v: f32) -> Option<(usize, NodeId)> {
        let doc = self.session.layer_document()?;
        let mut strips: Vec<_> = TrimLayout::authored(&doc.layers).collect();
        strips.sort_by_key(|(id, _, strip)| (strip.top, *id));
        strips
            .iter()
            .enumerate()
            .find(|(_, (_, extent, strip))| {
                let pixel = v * extent.height as f32;
                (strip.top as f32..(strip.top + strip.height) as f32).contains(&pixel)
            })
            .map(|(index, (id, _, _))| (index, id.node()))
    }

    /// The strip under the pointer on the 3D Plane, where a library drop
    /// fills that strip as it does on the 2D canvas.
    pub(crate) fn trim_strip_under_pointer(&self, ctx: &egui::Context) -> Option<NodeId> {
        let plane = self.inspectors.plane?;
        let hit = plane.hit(ctx.pointer_interact_pos()?)?;
        self.trim_strip_at(hit.uv[1]).map(|(_, node)| node)
    }

    /// The trim strips on the 3D Plane: each boundary drawn across the
    /// rectangle, repeated as the material repeats, and the drop target while
    /// a library item is dragged over a strip.
    pub(crate) fn trim_plane_guides(&self, ui: &egui::Ui) {
        let Some(plane) = self.inspectors.plane else {
            return;
        };
        // Random quarter turns rotate strips per tile; guides would mislead.
        if plane.tiles.random_rotation {
            return;
        }
        let Some(doc) = self.session.layer_document() else {
            return;
        };
        let mut strips: Vec<_> = TrimLayout::authored(&doc.layers).collect();
        if strips.is_empty() {
            return;
        }
        strips.sort_by_key(|(id, _, strip)| (strip.top, *id));
        let painter = ui
            .painter()
            .with_clip_rect(plane.rect.intersect(ui.clip_rect()));
        let repeat = plane.repeat();
        let cells = repeat.ceil().max(1.) as u32;
        // Plane v of a canvas row in repeat cell `cell`.
        let row = |cell: u32, pixel: u32, height: u32| {
            (cell as f32 + pixel as f32 / height as f32) / repeat
        };
        let dragging = egui::DragAndDrop::has_payload_of_type::<LibraryDrag>(ui.ctx());
        if dragging
            && let Some(pos) = ui.ctx().pointer_hover_pos()
            && let Some(hit) = plane.hit(pos)
            && let Some((index, _)) = self.trim_strip_at(hit.uv[1])
        {
            let (_, extent, strip) = strips[index];
            let cell = (hit.plane_uv[1] * repeat).floor() as u32;
            let top = row(cell, strip.top, extent.height);
            let bottom = row(cell, strip.top + strip.height, extent.height).min(1.);
            let corners = [[0., top], [1., top], [1., bottom], [0., bottom]];
            let points: Option<Vec<_>> = corners
                .into_iter()
                .map(|uv| plane.screen(plane.point(uv)))
                .collect();
            if let Some(points) = points {
                painter.add(egui::Shape::convex_polygon(
                    points,
                    egui::Color32::from_white_alpha(30),
                    egui::Stroke::NONE,
                ));
            }
        }
        if !self.workspace.mix.trim_guides {
            return;
        }
        for cell in 0..cells {
            for (index, &(_, extent, strip)) in strips.iter().enumerate() {
                let v = row(cell, strip.top, extent.height);
                if v > 1. {
                    break;
                }
                if let Some(line) = plane.segment(plane.point([0., v]), plane.point([1., v])) {
                    painter.line_segment(line, GUIDE);
                }
                // Label the first repeat where its strip is tall enough on screen.
                let below = row(cell, strip.top + strip.height, extent.height).min(1.);
                if cell == 0
                    && let (Some(start), Some(end)) = (
                        plane.screen(plane.point([0., v])),
                        plane.screen(plane.point([0., below])),
                    )
                    && start.distance(end) >= 15.0
                {
                    let toward = (end - start).normalized() * 3.0;
                    strip_label(
                        &painter,
                        start + egui::vec2(8.0, 0.0) + toward,
                        index,
                        extent,
                        strip.height,
                    );
                }
            }
        }
        // Close the last strip at the plane's near edge.
        if let Some(line) = plane.segment(plane.point([0., 1.]), plane.point([1., 1.])) {
            painter.line_segment(line, GUIDE);
        }
    }

    pub(crate) fn fill_trim_from_library(&mut self, node: NodeId, entry: LibraryDrag) {
        self.action(UiAction::FocusLost);
        if self.document_busy() {
            return;
        }
        self.select_layer_if_present(node);
        let source = match entry {
            LibraryDrag::Solid(index) => SOLIDS
                .get(index)
                .map(|(_, values)| SurfaceSource::Solid(*values)),
            LibraryDrag::Noise => Some(SurfaceSource::Noise(Default::default())),
            LibraryDrag::Liquid => Some(SurfaceSource::Liquid(Default::default())),
            LibraryDrag::Item(index) => {
                if let Some(item) = self.library.items.get(index) {
                    match &item.kind {
                        ItemKind::Set(set) => {
                            let mut maps = set.selected(self.material_set_extent()).1.clone();
                            if let Some((_, convention)) = &mut maps.normal
                                && let Some(saved) = self
                                    .library
                                    .settings
                                    .normal_conventions
                                    .get(&normalized_path_key(&item.path))
                            {
                                *convention = *saved;
                            }
                            self.request_material_update(node, maps);
                        }
                        ItemKind::Project { .. } => self.queue_bake(BakeJob {
                            source: item.path.clone(),
                            purpose: BakePurpose::Update { node },
                        }),
                        ItemKind::Smart { .. } => {
                            self.library.feedback = text("trim-fill-material")
                        }
                    }
                }
                None
            }
            LibraryDrag::BuiltinSmart(_) => {
                self.library.feedback = text("trim-fill-material");
                None
            }
        };
        if let Some(source) = source {
            match self.session.fill_trim_strip(node, source) {
                Ok(outcome) => {
                    self.library.feedback.clear();
                    if outcome.snapshot.is_some() {
                        self.sync_adapter();
                        self.render_revision += 1;
                        self.render_quality = texelith_gpu::Quality::Full;
                    }
                }
                Err(error) => self.library.feedback = error.to_string(),
            }
        }
    }
}
