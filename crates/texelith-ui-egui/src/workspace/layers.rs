use super::{labels, studio};
use crate::command_adapter::UiAction;
use crate::controls::{Controls, LayerPhotoKind};
use crate::inspectors::{PaintTool, rows};
use crate::material_ui;
use crate::theme;
use fluent_bundle::FluentArgs;
use labels::text as label;
use std::collections::BTreeSet;
use studio::Icon;
use texelith_core::{
    CloneMode, CommandId, CommandRequest, Extent, Graph, HeightBlendMode, InputPort, LayerBlend,
    LayerChannels, LayerId, LayerKind, LayerMoveTarget, MapKind, NodeId, NormalBlendMode,
    OutputPort, PaintStroke, ParameterAddress, ParameterId, ParameterSchema, ParameterValue,
    Placement, PlacementMode, SolidValues, SourceDescriptor, SurfaceBlendMode, SurfaceMaps,
    SurfaceSource, TagColour,
};

mod mix;
#[cfg(test)]
pub(crate) use mix::MaskRowRects;
pub(crate) use mix::MixState;
pub(crate) use mix::generators::generator_menu_entries;

mod add;
mod blend;
mod data;
mod drag;
mod list;
mod menu;
mod properties;
mod sources;
mod tree;
mod widgets;

pub(in crate::workspace) use blend::blend_picker;
use blend::{
    blend_badge, blend_badge_label, change, colour_keys, height_keys, mode_combo, normal_keys,
    surface_keys,
};
#[cfg(test)]
pub(crate) use data::paint_channels;
pub(crate) use data::{
    Decal, MaterialLayer, MaterialPropertiesSource, decal, decal_float_range, diameter_px,
    material_layer, max_diameter_px, paint_layer, radius_uv,
};
use data::{PAINT_CHANNELS, PaintRow, has_layer_mask};
use drag::{DropPlacement, LayerDrag, drop_on_layer, layer_move};
use list::LayerRow;
use properties::placement_fields;
pub(in crate::workspace) use tree::LayerTreeState;
use tree::{LayerLevel, LayerPosition, MAX_GROUP_DEPTH};
use widgets::{
    MIX_THUMB, channel_dots, channel_swatch, channel_tooltip, clip_label, layer_switch,
    layer_toggle_row, mix_mask_thumbnail, mix_thumbnail, paint_clip_arrow, source_dot,
};
