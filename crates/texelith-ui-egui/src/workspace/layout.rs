//! Panel slots and bounded background previews shared by the Simple shell.
use std::collections::BTreeMap;
use texelith_core::{EvaluationSnapshot, MapKind, MaterialNodeParams};

#[cfg(test)]
#[path = "ergonomics_tests.rs"]
mod ergonomics_tests;

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub title_bar: Option<egui::Rect>,
    pub logo_menu: Option<egui::Rect>,
    pub document_name: Option<egui::Rect>,
    /// Material, Mix and Pack, in that order.
    pub workspace_tabs: [Option<egui::Rect>; 3],
    /// Generate, Tile and Paint, in that order.
    pub material_steps: [Option<egui::Rect>; 3],
    pub send_to_mix: Option<egui::Rect>,
    /// Material, Mix and Pack start buttons.
    pub start_cards: [Option<egui::Rect>; 3],
    pub recent_items: Vec<egui::Rect>,
    pub preview_shape: Option<egui::Rect>,
    pub mix_tools: [Option<egui::Rect>; 4],
    pub property_sections: [Option<(egui::Rect, bool)>; 5],
    pub command_field: Option<egui::Rect>,
    pub title_bar_export: Option<egui::Rect>,
    /// Minimize, maximize/restore, and close, in visual order.
    pub window_buttons: [Option<egui::Rect>; 3],
    /// Floating button for restoring the hidden interface.
    pub hide_ui: Option<egui::Rect>,
    pub viewport_toolbar: Option<egui::Rect>,
    pub view_bar: Option<egui::Rect>,
    pub heatmap: Option<egui::Rect>,
    pub tool_options: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) decal_fields: BTreeMap<u8, egui::Rect>,
    #[cfg(test)]
    pub(crate) decal_options: Vec<egui::Rect>,
    pub brush_sliders: [Option<egui::Rect>; 3],
    #[cfg(test)]
    pub(crate) brush_presets: BTreeMap<&'static str, egui::Rect>,
    pub brush_dock: Option<egui::Rect>,
    pub clone_modes: [Option<egui::Rect>; 2],
    pub aligned: Option<egui::Rect>,
    pub channel_toggles: BTreeMap<MapKind, egui::Rect>,
    pub channel_values: BTreeMap<MapKind, egui::Rect>,
    pub tiling_pill: Option<egui::Rect>,
    pub tile_counts: Option<[egui::Rect; 3]>,
    pub seams_pill: Option<egui::Rect>,
    pub seamless: [Option<egui::Rect>; 3],
    pub environment_pill: Option<egui::Rect>,
    pub viewport_buttons: BTreeMap<&'static str, egui::Rect>,
    #[cfg(feature = "harness")]
    pub(crate) viewport_popups: BTreeMap<&'static str, egui::Id>,
    pub compare: Option<egui::Rect>,
    pub tool_rail: Option<egui::Rect>,
    pub mode_buttons: [Option<egui::Rect>; 3],
    pub maps: Option<egui::Rect>,
    pub inspector: Option<egui::Rect>,
    pub map_properties: Option<egui::Rect>,
    pub tile_tools: Option<egui::Rect>,
    pub layer_list_area: Option<egui::Rect>,
    /// Mix: the scrolling layers and properties column.
    pub mix_panel: Option<egui::Rect>,
    pub library: Option<egui::Rect>,
    /// The chevron that hides the library, or restores it when collapsed.
    pub library_toggle: Option<egui::Rect>,
    /// "+ From photo", "+ PBR set", "+ Solid".
    pub library_buttons: [Option<egui::Rect>; 3],
    /// Visible library tiles: index into the shown list and rect.
    pub library_items: Vec<egui::Rect>,
    pub library_menu: Option<egui::Rect>,
    /// Properties "Update" of a project-linked layer whose source changed.
    pub update_from_project: Option<egui::Rect>,
    /// Properties row that adds a mask or opens the mask view.
    pub mask_button: Option<egui::Rect>,
    pub mask_back: Option<egui::Rect>,
    pub mask_drop: Option<egui::Rect>,
    #[cfg(test)]
    pub mask_targets: BTreeMap<texelith_core::LayerId, egui::Rect>,
    #[cfg(any(test, feature = "harness"))]
    pub(crate) mask_thumbs: BTreeMap<texelith_core::NodeId, egui::Rect>,
    #[cfg(test)]
    pub(crate) delete_layer: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) add_layer: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) mix_layer_tools: [Option<egui::Rect>; 10],
    #[cfg(test)]
    pub(crate) replace_layer_photo: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) replace_material_maps: BTreeMap<MapKind, egui::Rect>,
    #[cfg(test)]
    pub(crate) add_material_enabled: bool,
    #[cfg(test)]
    pub(crate) height_blend: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) preserve_details: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) channel_enable: [Option<egui::Rect>; 6],
    /// The Blend section's mode dropdown and each channel row's mode dropdown,
    /// in `LayerChannels::CHANNELS` order (B-2).
    #[cfg(any(test, feature = "harness"))]
    pub(crate) blend_mode: Option<egui::Rect>,
    #[cfg(any(test, feature = "harness"))]
    pub(crate) channel_modes: [Option<egui::Rect>; 6],
    /// Widget IDs of the same dropdowns, so the harness can open their popups.
    #[cfg(any(test, feature = "harness"))]
    pub(crate) blend_mode_ids: [Option<egui::Id>; 7],
    /// Layer rows showing a blend badge.
    #[cfg(any(test, feature = "harness"))]
    pub(crate) blend_badges: BTreeMap<texelith_core::NodeId, egui::Rect>,
    #[cfg(test)]
    pub(crate) tag_swatches: Vec<(texelith_core::TagColour, egui::Rect)>,
    /// Entries of the open layer menu (⋯ or right-click), by label key.
    #[cfg(any(test, feature = "harness"))]
    pub(crate) layer_menu_items: BTreeMap<&'static str, egui::Rect>,
    #[cfg(test)]
    pub(crate) height_invert: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) height_slider_enabled: Vec<bool>,
    #[cfg(test)]
    pub(crate) mask_rows: Vec<super::layers::MaskRowRects>,
    /// Sliders and numeric fields of the expanded mask item, by item and key.
    #[cfg(test)]
    pub(crate) mask_item_fields: BTreeMap<(u64, &'static str), Vec<egui::Rect>>,
    /// "+ Component" and "+ Modifier".
    #[cfg(test)]
    pub(crate) mask_add: [Option<egui::Rect>; 2],
    #[cfg(test)]
    pub(crate) mask_remove: Option<egui::Rect>,
    /// The Quick ground template button and its Build button (A-1).
    #[cfg(any(test, feature = "harness"))]
    pub(crate) quick_ground: Option<egui::Rect>,
    #[cfg(any(test, feature = "harness"))]
    pub(crate) quick_ground_build: Option<egui::Rect>,
    /// Generator thumbnails by preset ID, and the generator control sliders.
    #[cfg(test)]
    pub(crate) generator_tiles: BTreeMap<&'static str, egui::Rect>,
    #[cfg(test)]
    pub(crate) generator_sliders: BTreeMap<&'static str, egui::Rect>,
    #[cfg(test)]
    pub(crate) blend_eye: Option<egui::Rect>,
    #[cfg(test)]
    pub(crate) mask_view: Option<egui::Rect>,
    /// The tool bar's note that the brush paints a mask.
    #[cfg(test)]
    pub(crate) mask_paint_hint: Option<egui::Rect>,
    #[cfg(any(test, feature = "harness"))]
    pub(crate) layer_rows: BTreeMap<Option<texelith_core::NodeId>, egui::Rect>,
    /// Each layer row's ⋮ button.
    #[cfg(any(test, feature = "harness"))]
    pub(crate) layer_more: BTreeMap<texelith_core::NodeId, egui::Rect>,
    /// Each layer row's visibility toggle; `None` is the legacy base row.
    #[cfg(test)]
    pub(crate) layer_eyes: BTreeMap<Option<texelith_core::NodeId>, egui::Rect>,
    #[cfg(test)]
    pub(crate) layer_grips: BTreeMap<texelith_core::NodeId, egui::Rect>,
    #[cfg(test)]
    pub(crate) group_layers: Option<(egui::Rect, bool)>,
    #[cfg(test)]
    pub(crate) layer_disclosures: BTreeMap<texelith_core::NodeId, egui::Rect>,
    #[cfg(test)]
    pub(crate) layer_clips: BTreeMap<texelith_core::NodeId, (egui::Rect, bool)>,
    #[cfg(test)]
    pub(crate) layer_clip_marks: std::collections::BTreeSet<texelith_core::NodeId>,
    pub export: Option<egui::Rect>,
    pub center: Option<egui::Rect>,
    pub cards: BTreeMap<MapKind, Card>,
    pub maps_toggle: Option<egui::Rect>,
    pub inspector_toggle: Option<egui::Rect>,
    pub destination: Option<egui::Rect>,
    pub naming_template: Option<egui::Rect>,
    pub export_material: Option<egui::Rect>,
    pub export_options_area: Option<egui::Rect>,
    pub export_advanced: Option<egui::Rect>,
    pub open_export_folder: Option<egui::Rect>,
    pub export_channels: BTreeMap<MapKind, egui::Rect>,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub select: egui::Rect,
    pub visibility: egui::Rect,
    pub lock: egui::Rect,
    pub badge: &'static str,
}

pub(crate) struct Thumbnail {
    pub generation: u64,
    pub image: egui::ColorImage,
    pub texture: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub(crate) struct Workspace {
    pub layout: Layout,
    pub(crate) material: super::material::MaterialState,
    pub(crate) mix: super::layers::MixState,
    pub(super) layer_tree: super::layers::LayerTreeState,
    pub(super) layer_rename: Option<(texelith_core::NodeId, String, bool)>,
    #[cfg(test)]
    pub layer_photo_picker_path: Option<std::path::PathBuf>,
    #[cfg(test)]
    pub preview_picker_path: Option<std::path::PathBuf>,
    pub preview_menu_requested: bool,
    #[cfg(test)]
    pub requested_mesh_picker: bool,
    pub interface_hidden: bool,
    pub last_title_press: Option<(f64, egui::Pos2)>,
    pub maps_open: Option<bool>,
    pub inspector_open: Option<bool>,
    pub inspector_toggle_id: Option<egui::Id>,
    /// Mix library panel; open unless the person hid it (L or the chevron).
    pub library_open: Option<bool>,
    pub library_query: String,
    pub library_filter: super::library::LibraryFilter,
    pub thumbnails: BTreeMap<MapKind, Thumbnail>,
    /// Albedo and height at library-thumbnail size, for the image written
    /// next to a saved project.
    pub library_previews: BTreeMap<MapKind, egui::ColorImage>,
    pub status: String,
    pub busy: bool,
    pub debug_layers: bool,
    pub close_document: bool,
    pub about: bool,
    pub view_settings: bool,
    pub last_width: Option<f32>,
    pub export_open: bool,
    pub export_maps: Option<std::collections::BTreeSet<MapKind>>,
}

impl Layout {
    pub fn workspace_tab(&self, mode: texelith_core::WorkspaceMode) -> Option<egui::Rect> {
        use texelith_core::WorkspaceMode::*;
        match mode {
            Generate => self.material_steps[0],
            Tile => self.material_steps[1],
            Paint => self.material_steps[2],
            Export => None,
            Mix => self.workspace_tabs[1],
        }
    }
}

impl Workspace {
    /// Keep a tiny preview while the decoded upload is already in memory.
    pub(crate) fn remember_mask_image(&mut self, upload: &texelith_gpu::TypedSourceUpload) {
        use texelith_gpu::TypedSourcePixels::*;
        let hash = upload.descriptor.content_hash;
        if self.mix.mask_images.contains_key(&hash) {
            return;
        }
        let extent = upload.descriptor.extent;
        let w = extent.width as usize;
        let h = extent.height as usize;
        let edge = w.max(h);
        let size = [(32 * w).div_ceil(edge), (32 * h).div_ceil(edge)];
        let mut pixels = Vec::with_capacity(size[0] * size[1]);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let i = (y * h / size[1]) * w + x * w / size[0];
                pixels.push(match &upload.pixels {
                    Rgba8 { pixels, .. } => egui::Color32::from_rgba_unmultiplied(
                        pixels[i * 4],
                        pixels[i * 4 + 1],
                        pixels[i * 4 + 2],
                        pixels[i * 4 + 3],
                    ),
                    HeightF32(p) => egui::Color32::from_gray((p[i].clamp(0., 1.) * 255.) as u8),
                    HeightU16(p) => egui::Color32::from_gray((p[i] >> 8) as u8),
                    NormalRgb8 { .. } => return,
                });
            }
        }
        self.mix
            .mask_images
            .insert(hash, egui::ColorImage::new(size, pixels));
    }
    pub fn inspector_is_open(&self, logical_width: f32) -> bool {
        self.inspector_open.unwrap_or(logical_width >= 1000.)
    }

    pub fn clear_thumbnails(&mut self) {
        self.thumbnails.clear();
        self.library_previews.clear();
        self.layer_tree = Default::default();
    }
}

/// Leaf panels may compose these slots without depending on private workspace state.
pub fn export_slot<R>(
    root: &mut egui::Ui,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Panel::bottom("material_export")
        .default_size(60.0)
        .min_size(0.0)
        .resizable(false)
        .show(root, content)
}

pub fn inspector_slot<R>(
    root: &mut egui::Ui,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Panel::right("material_inspector")
        .default_size(400.0)
        .min_size(240.0)
        .max_size(400.0)
        .resizable(true)
        .show(root, |ui| {
            bounded_panel_contents(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, content).inner
            })
        })
}

/// Keep the panel's remembered/dragged size independent of its children's minimum sizes.
/// egui's panel frame otherwise grows to fit even a single overflowing numeric editor.
pub(crate) fn bounded_panel_contents<R>(
    ui: &mut egui::Ui,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let rect = ui.available_rect_before_wrap();
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.shrink_clip_rect(rect);
    let result = content(&mut child);
    ui.allocate_rect(rect, egui::Sense::hover());
    result
}

pub fn center_slot<R>(
    root: &mut egui::Ui,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::CentralPanel::default().show(root, content)
}

pub fn source_badge(snapshot: &EvaluationSnapshot, map: MapKind) -> &'static str {
    let manual = snapshot.graph.material_nodes().iter().any(|node| {
        // Imported maps and the paint mask are input-free. Legacy source
        // nodes have no manual material-map badge.
        node.inputs.is_empty()
            && node.primary_output().map_kind() == map
            && !matches!(node.params, MaterialNodeParams::LegacySource(_))
    });
    if manual { "Manual" } else { "Procedural" }
}

/// Samples an existing presented image; never triggers a GPU readback or retains
/// the full-resolution image. Seven RGBA previews consume at most 448 KiB on GPU.
pub fn thumbnail(image: &egui::ColorImage) -> egui::ColorImage {
    thumbnail_sized(image, 128)
}

/// A nearest-sample copy whose longer edge is at most `edge` pixels.
pub fn thumbnail_sized(image: &egui::ColorImage, edge: usize) -> egui::ColorImage {
    let [width, height] = image.size;
    let factor = (edge as f32 / width.max(height) as f32).min(1.0);
    let size = [
        (width as f32 * factor).round().max(1.0) as usize,
        (height as f32 * factor).round().max(1.0) as usize,
    ];
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let sx = ((2 * x + 1) * width / (2 * size[0])).min(width - 1);
            let sy = ((2 * y + 1) * height / (2 * size[1])).min(height - 1);
            pixels.push(image.pixels[sy * width + sx]);
        }
    }
    egui::ColorImage::new(size, pixels)
}
