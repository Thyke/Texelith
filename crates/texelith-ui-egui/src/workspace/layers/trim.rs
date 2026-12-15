use super::{labels::text, library::LibraryDrag};
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    library::{BakeJob, BakePurpose, ItemKind, SOLIDS, normalized_path_key},
};
use texelith_core::{NodeId, StripEdge, SurfaceSource, TrimLayout, TrimProfile};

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
                painter.line_segment(
                    [region.left_top(), region.right_top()],
                    egui::Stroke::new(1.0, egui::Color32::from_white_alpha(180)),
                );
                if bottom - top >= 15.0 {
                    let pos = egui::pos2(clip.left() + 8.0, top + 3.0);
                    let label = format!(
                        "{} {}   {} × {} px",
                        text("trim-strip"),
                        index + 1,
                        extent.width,
                        strip.height
                    );
                    let galley = painter.layout_no_wrap(
                        label,
                        egui::FontId::monospace(11.0),
                        egui::Color32::WHITE,
                    );
                    painter.rect_filled(
                        egui::Rect::from_min_size(pos, galley.size()).expand(2.0),
                        2.0,
                        egui::Color32::from_black_alpha(170),
                    );
                    painter.galley(pos, galley, egui::Color32::WHITE);
                }
            }
        }
        if let Some((node, entry)) = fill {
            self.fill_trim_from_library(node, entry);
            return true;
        }
        false
    }

    pub(super) fn fill_trim_from_library(&mut self, node: NodeId, entry: LibraryDrag) {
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
