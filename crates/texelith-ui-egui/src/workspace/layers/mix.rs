//! Mix mode's right column: layers with mask thumbnails, then the properties
//! of the selection, or the mask stack when a mask thumbnail was opened.
use super::*;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use texelith_core::{
    GradientStop, LayerMaskChannel, MaskComponent, MaskItem, MaskItemEdit, MaskItemKind,
    MaskModifier, MaskOp, MaterialNodeParams, NoiseKind,
};
#[path = "mask_components.rs"]
mod mask_components;
pub(super) use mask_components::NOISES;

mod entries;
pub(crate) mod generators;
mod item_params;
mod item_row;
mod mask_panel;
mod paint_sync;
mod panel;
mod preview;

use entries::{
    choice_combo, component_entries, edit_component, item_name, modifier_entries, paint_component,
    set_component_field, target_label,
};
use item_params::remap_preset;
use preview::{item_preview, noise_preview};

/// Mix panel, mask stack and model interaction state for this document slot.
pub(crate) struct MixState {
    pub(crate) model: crate::workspace::model::State,
    pub(in crate::workspace) atlas: Option<crate::workspace::atlas::Picker>,
    pub(crate) extent: Option<u32>,
    pub(crate) trim_guides: bool,
    pub(crate) trim_export: bool,
    /// The layer whose mask stack replaces its properties.
    pub(crate) mask_view: Option<NodeId>,
    /// The expanded item in the mask stack.
    pub(crate) mask_item: Option<u64>,
    pub(crate) mask_images: BTreeMap<[u8; 32], egui::ColorImage>,
    /// The layer and item the brush targets after the latest selection update.
    pub(crate) mask_paint: Option<(NodeId, u64)>,
    /// Whether leaving the paint item restores the map view.
    pub(crate) mask_paint_view: bool,
    /// The mask the next material layer add takes (A-1).
    pub(crate) masked_add: Option<Box<texelith_core::MaskStack>>,
    /// Open the mask stack of the next layer that arrives with a mask.
    pub(crate) open_masked: bool,
    /// The generator the masked add flows use by default.
    pub(crate) last_generator: texelith_core::GeneratorPreset,
    /// A generator control being dragged: its node, value and last commit.
    pub(crate) generator_drag: Option<generators::ControlDrag>,
}

impl Default for MixState {
    fn default() -> Self {
        Self {
            model: Default::default(),
            atlas: None,
            extent: None,
            trim_guides: true,
            trim_export: false,
            mask_view: None,
            mask_item: None,
            mask_images: BTreeMap::new(),
            mask_paint: None,
            mask_paint_view: false,
            masked_add: None,
            open_masked: false,
            last_generator: texelith_core::GeneratorPreset::EdgeWear,
            generator_drag: None,
        }
    }
}

use mask_components::{
    CURVATURES, IMAGE_CHANNELS, LAYER_CHANNELS, MaskBasis, MaskComponentInfo, PATTERNS,
    component_defaults, component_info, paint_default, pattern_default,
};

/// Where a mask row put its controls, for tests that click them.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct MaskRowRects {
    pub id: u64,
    pub row: egui::Rect,
    pub eye: egui::Rect,
    pub name: egui::Rect,
    pub trash: egui::Rect,
    pub grip: egui::Rect,
    pub op: Option<egui::Rect>,
    /// A Paint item's Clear button.
    pub clear: Option<egui::Rect>,
}

const OPS: [(MaskOp, &str); 6] = [
    (MaskOp::Normal, "mask-op-normal"),
    (MaskOp::Add, "mask-op-add"),
    (MaskOp::Subtract, "mask-op-subtract"),
    (MaskOp::Multiply, "mask-op-multiply"),
    (MaskOp::Max, "mask-op-max"),
    (MaskOp::Min, "mask-op-min"),
];

const REMAP_PRESETS: [(usize, &str); 5] = [
    (0, "mask-remap-identity"),
    (1, "mask-invert"),
    (2, "mask-remap-band"),
    (3, "mask-remap-steps"),
    (4, "mask-remap-smooth-s"),
];

struct MaskSlider {
    key: &'static str,
    value: f32,
    range: RangeInclusive<f32>,
}

impl MaskSlider {
    fn new(key: &'static str, value: f32, range: RangeInclusive<f32>) -> Self {
        Self { key, value, range }
    }
}

/// Dragging a mask row's grip onto another row moves it there.
struct MaskDrag {
    node: NodeId,
    id: u64,
    document_revision: u64,
}
