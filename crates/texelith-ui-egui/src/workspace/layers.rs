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
pub(crate) use mix::MixState;

#[derive(Clone, Copy)]
enum MixLayerAdd {
    Material,
    Atlas,
    Smart,
    Solid,
    Liquid,
    Noise,
    Paint,
    Group,
}

impl MixLayerAdd {
    const TOOLS: [(Self, Icon, &'static str, &'static str); 8] = [
        (
            Self::Material,
            Icon::Layers,
            "material-layer-type",
            "layer-add-material-tip",
        ),
        (
            Self::Atlas,
            Icon::Image,
            "layer-add-atlas",
            "layer-add-atlas-tip",
        ),
        (
            Self::Smart,
            Icon::Seamless,
            "layer-add-smart",
            "layer-add-smart-tip",
        ),
        (
            Self::Solid,
            Icon::Cube,
            "material-source-solid",
            "layer-add-solid-tip",
        ),
        (
            Self::Liquid,
            Icon::Fill,
            "material-source-liquid",
            "layer-add-liquid-tip",
        ),
        (
            Self::Noise,
            Icon::Heatmap,
            "material-source-noise",
            "layer-add-noise-tip",
        ),
        (
            Self::Paint,
            Icon::Brush,
            "paint-layer-type",
            "layer-add-paint-tip",
        ),
        (
            Self::Group,
            Icon::Folder,
            "layer-add-group",
            "layer-add-group-tip",
        ),
    ];
}

fn placement_fields(
    ui: &mut egui::Ui,
    placement: Placement,
    mut apply: impl FnMut(&egui::Ui, &'static str, Placement, &[egui::Response]),
) {
    let link = ui.make_persistent_id("link-uv-scale");
    let mut linked = ui
        .data(|d| d.get_temp::<bool>(link))
        .unwrap_or(placement.scale[0] == placement.scale[1]);
    if ui.checkbox(&mut linked, label("placement-link")).changed() {
        ui.data_mut(|d| d.insert_temp(link, linked));
    }
    for (i, (key, mut value, range, slider)) in [
        (
            "placement-scale-x",
            placement.scale[0],
            0.1..=32.,
            0.1..=32.,
        ),
        (
            "placement-scale-y",
            placement.scale[1],
            0.1..=32.,
            0.1..=32.,
        ),
        (
            "placement-offset-x",
            placement.offset[0],
            f32::MIN..=f32::MAX,
            -1.0..=1.0,
        ),
        (
            "placement-offset-y",
            placement.offset[1],
            f32::MIN..=f32::MAX,
            -1.0..=1.0,
        ),
        (
            "placement-rotation",
            placement.rotation,
            -180.0..=180.0,
            -180.0..=180.0,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut responses = Vec::new();
        ui.push_id(key, |ui| {
            rows::float_range(ui, &label(key), &mut value, range, slider, &mut responses)
        });
        let mut next = placement;
        match i {
            0 | 1 if linked => next.scale = [value; 2],
            0 | 1 => next.scale[i] = value,
            2 | 3 => next.offset[i - 2] = value,
            _ => next.rotation = value,
        }
        apply(ui, key, next, &responses);
    }
}

#[cfg(test)]
pub(crate) use mix::MaskRowRects;

const PAINT_CHANNELS: [(OutputPort, &str); 4] = [
    (OutputPort::Albedo, "C"),
    (OutputPort::Roughness, "R"),
    (OutputPort::Metallic, "M"),
    (OutputPort::Height, "H"),
];

/// Paint toolbar eligibility comes from the authored layer kind.
pub(crate) fn paint_layer(
    session: &texelith_core::Session,
    node: NodeId,
) -> Option<&texelith_core::Layer> {
    let layer = session.layer_document()?.layers.layer(LayerId(node.0))?;
    matches!(layer.kind, LayerKind::Paint { .. }).then_some(layer)
}

struct PaintRow {
    ordinal: u32,
    opacity: f32,
    visible: bool,
    blend: LayerBlend,
    painted_channels: [bool; 4],
}

impl PaintRow {
    fn read(
        document: &texelith_core::MaterialDocument,
        layer: &texelith_core::Layer,
        strokes: &[PaintStroke],
    ) -> Self {
        let available =
            PAINT_CHANNELS.map(|(port, _)| document.base.outputs.contains_key(&port.map_kind()));
        let active_mesh = document
            .model
            .as_ref()
            .map(|binding| binding.mesh.content_hash);
        let mut painted = [false; 4];
        for stroke in strokes.iter().filter(|stroke| {
            !stroke.erase
                && stroke
                    .stroke
                    .projected
                    .as_ref()
                    .is_none_or(|p| Some(p.mesh_hash) == active_mesh)
        }) {
            if stroke.clone.is_some() {
                painted = available;
                break;
            }
            let values = stroke.paint;
            let channels = [
                values.color.is_some(),
                values.roughness.is_some(),
                values.metallic.is_some(),
                values.height.is_some(),
            ];
            for (index, lit) in painted.iter_mut().enumerate() {
                *lit |= channels[index] && available[index];
            }
            if painted == available {
                break;
            }
        }
        Self {
            ordinal: layer.ordinal,
            opacity: layer.opacity,
            visible: layer.visible,
            blend: layer.blend,
            painted_channels: painted,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Decal {
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub blend: LayerBlend,
    pub extent: Extent,
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub rotation: f32,
    pub wrap: bool,
    pub channels: [Option<f32>; 3],
    pub image: SourceDescriptor,
}

impl Decal {
    fn read(layer: &texelith_core::Layer) -> Option<Self> {
        let LayerKind::Decal {
            image,
            center,
            size,
            rotation,
            wrap,
            roughness,
            metallic,
            height,
        } = &layer.kind
        else {
            return None;
        };
        Some(Self {
            ordinal: layer.ordinal,
            opacity: layer.opacity,
            visible: layer.visible,
            blend: layer.blend,
            extent: layer.extent,
            center: *center,
            size: *size,
            rotation: *rotation,
            wrap: *wrap,
            channels: [*roughness, *metallic, *height],
            image: image.source.clone(),
        })
    }
}

pub(crate) fn decal(session: &texelith_core::Session, node: NodeId) -> Option<Decal> {
    Decal::read(session.layer_document()?.layers.layer(LayerId(node.0))?)
}

fn has_layer_mask(session: &texelith_core::Session, node: NodeId) -> bool {
    session
        .layer_document()
        .and_then(|doc| doc.layers.layer(LayerId(node.0)))
        .is_some_and(|layer| layer.mask.is_some())
}

pub(crate) enum MaterialPropertiesSource {
    Photo(SourceDescriptor),
    Set(Box<SurfaceMaps<SourceDescriptor>>),
    Solid(SolidValues),
    Noise(texelith_core::NoiseSurface),
    Liquid(texelith_core::LiquidSurface),
}

impl MaterialPropertiesSource {
    fn label(&self) -> &'static str {
        match self {
            Self::Photo(_) => "material-source-photo",
            Self::Set(maps) if maps.opacity.is_some() => "atlas-type",
            Self::Set(_) => "material-source-set",
            Self::Solid(_) => "material-source-solid",
            Self::Noise(_) => "material-source-noise",
            Self::Liquid(_) => "material-source-liquid",
        }
    }
}

pub(crate) struct MaterialLayer {
    pub blend: LayerBlend,
    pub placement: Placement,
    pub channels: LayerChannels,
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub height_blend: bool,
    pub offset: f32,
    pub softness: f32,
    pub height_scale: f32,
    pub cover_from_above: bool,
    pub wrap: f32,
    pub preserve_details: f32,
    pub blur_underlying: f32,
    pub frequency_radius: f32,
    pub frequency_low: f32,
    pub frequency_high: f32,
    pub source: MaterialPropertiesSource,
}

pub(crate) fn material_layer(
    session: &texelith_core::Session,
    node: NodeId,
) -> Option<MaterialLayer> {
    let layer = session.layer_document()?.layers.layer(LayerId(node.0))?;
    let LayerKind::Material {
        source,
        height_blend,
    } = &layer.kind
    else {
        return None;
    };
    let source = match source {
        SurfaceSource::Generated { photo, .. } => {
            MaterialPropertiesSource::Photo(photo.source.clone())
        }
        SurfaceSource::Imported(maps) => MaterialPropertiesSource::Set(Box::new(
            maps.try_map(|_, image| Ok::<_, std::convert::Infallible>(image.source.clone()))
                .unwrap(),
        )),
        SurfaceSource::Solid(values) => MaterialPropertiesSource::Solid(*values),
        SurfaceSource::Noise(v) => MaterialPropertiesSource::Noise(*v),
        SurfaceSource::Liquid(v) => MaterialPropertiesSource::Liquid(*v),
    };
    Some(MaterialLayer {
        blend: layer.blend,
        placement: layer.placement,
        channels: layer.channels,
        ordinal: layer.ordinal,
        opacity: layer.opacity,
        visible: layer.visible,
        height_blend: height_blend.enabled,
        offset: height_blend.offset,
        softness: height_blend.softness,
        height_scale: height_blend.scale,
        cover_from_above: height_blend.cover_from_above,
        wrap: height_blend.wrap,
        preserve_details: height_blend.preserve_details,
        blur_underlying: height_blend.blur_underlying,
        frequency_radius: height_blend.frequency_radius,
        frequency_low: height_blend.frequency_low,
        frequency_high: height_blend.frequency_high,
        source,
    })
}

impl Controls {
    pub(crate) fn selected_material_layer(&self) -> bool {
        let Some(node) = self.session.view_state().selected_layer else {
            return false;
        };
        material_layer(&self.session, node).is_some()
    }
}

pub(crate) fn decal_float_range(parameter: ParameterId) -> std::ops::RangeInclusive<f32> {
    let ParameterSchema::Float {
        min,
        max,
        min_exclusive,
        ..
    } = parameter.material_descriptor().value_schema
    else {
        unreachable!("decal numeric control requires a float parameter");
    };
    let min = if min_exclusive { min.next_up() } else { min };
    min..=max
}

fn layer_name(ordinal: u32, key: &str) -> String {
    let mut args = FluentArgs::new();
    args.set("ordinal", ordinal);
    labels::format(key, Some(&args))
}

enum LayerRow {
    Paint(PaintRow),
    Decal(Decal),
    Material(MaterialLayer),
    Group {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        blend: LayerBlend,
    },
}

impl LayerRow {
    fn read(session: &texelith_core::Session, id: NodeId) -> Option<Self> {
        let doc = session.layer_document()?;
        let layer = doc.layers.layer(LayerId(id.0))?;
        match &layer.kind {
            LayerKind::Group { .. } => Some(Self::Group {
                ordinal: layer.ordinal,
                opacity: layer.opacity,
                visible: layer.visible,
                blend: layer.blend,
            }),
            LayerKind::Paint { strokes, .. } => {
                Some(Self::Paint(PaintRow::read(doc, layer, strokes)))
            }
            LayerKind::Decal { .. } => Decal::read(layer).map(Self::Decal),
            LayerKind::Material { .. } => material_layer(session, id).map(Self::Material),
        }
    }

    fn metadata(&self) -> (&'static str, u32, f32, bool, Option<Icon>) {
        match self {
            Self::Paint(data) => (
                "paint-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                None,
            ),
            Self::Decal(data) => (
                "decal-layer-name",
                data.ordinal,
                data.opacity,
                data.visible,
                Some(Icon::Image),
            ),
            Self::Material(data) => (
                match &data.source {
                    MaterialPropertiesSource::Set(maps) if maps.opacity.is_some() => {
                        "atlas-layer-name"
                    }
                    MaterialPropertiesSource::Noise(_) => "noise-layer-name",
                    MaterialPropertiesSource::Liquid(_) => "liquid-layer-name",
                    _ => "material-layer-name",
                },
                data.ordinal,
                data.opacity,
                data.visible,
                Some(Icon::Layers),
            ),
            Self::Group {
                ordinal,
                opacity,
                visible,
                ..
            } => (
                "group-layer-name",
                *ordinal,
                *opacity,
                *visible,
                Some(Icon::Folder),
            ),
        }
    }
}

#[cfg(test)]
pub(crate) fn paint_channels(session: &texelith_core::Session, node: NodeId) -> Option<[bool; 4]> {
    match LayerRow::read(session, node)? {
        LayerRow::Paint(row) => Some(row.painted_channels),
        _ => None,
    }
}

const TAG_SWATCHES: [(TagColour, &str); 8] = [
    (TagColour::Red, "tag-red"),
    (TagColour::Orange, "tag-orange"),
    (TagColour::Yellow, "tag-yellow"),
    (TagColour::Green, "tag-green"),
    (TagColour::Teal, "tag-teal"),
    (TagColour::Blue, "tag-blue"),
    (TagColour::Purple, "tag-purple"),
    (TagColour::Pink, "tag-pink"),
];

const MAX_GROUP_DEPTH: usize = 3;

/// The part of the document tree needed during layout, without copying layer
/// sources or paint strokes. The session can change as a row handles input.
struct LayerEntry {
    node: NodeId,
    tag: Option<TagColour>,
    clipped: bool,
    children: Option<Vec<Self>>,
}

impl LayerEntry {
    fn read(layers: &[texelith_core::Layer]) -> Vec<Self> {
        layers
            .iter()
            .map(|layer| Self {
                node: layer.id.node(),
                clipped: layer.clip_to_below,
                tag: layer.tag,
                children: match &layer.kind {
                    LayerKind::Group { children } => Some(Self::read(children)),
                    _ => None,
                },
            })
            .collect()
    }

    fn group_depth(&self) -> usize {
        self.children.as_ref().map_or(0, |children| {
            1 + children.iter().map(Self::group_depth).max().unwrap_or(0)
        })
    }
}

#[derive(Clone, Copy)]
struct LayerLevel<'a> {
    entries: &'a [LayerEntry],
    parent: Option<NodeId>,
    depth: usize,
}

impl<'a> LayerLevel<'a> {
    fn root(entries: &'a [LayerEntry]) -> Self {
        Self {
            entries,
            parent: None,
            depth: 0,
        }
    }

    fn find(self, node: NodeId) -> Option<LayerPosition<'a>> {
        self.entries.iter().enumerate().find_map(|(index, entry)| {
            let position = LayerPosition { level: self, index };
            if entry.node == node {
                Some(position)
            } else {
                position.children()?.find(node)
            }
        })
    }

    fn index_of(self, node: NodeId) -> Option<usize> {
        self.entries.iter().position(|entry| entry.node == node)
    }
}

#[derive(Clone, Copy)]
struct LayerPosition<'a> {
    level: LayerLevel<'a>,
    index: usize,
}

impl<'a> LayerPosition<'a> {
    fn entry(self) -> &'a LayerEntry {
        &self.level.entries[self.index]
    }

    fn children(self) -> Option<LayerLevel<'a>> {
        Some(LayerLevel {
            entries: self.entry().children.as_deref()?,
            parent: Some(self.entry().node),
            depth: self.level.depth + 1,
        })
    }

    fn removal_breaks_clip(self) -> bool {
        self.index == 0 && self.level.entries.get(1).is_some_and(|entry| entry.clipped)
    }
}

#[derive(Default)]
pub(super) struct LayerTreeState {
    collapsed: BTreeSet<NodeId>,
    selected: BTreeSet<NodeId>,
    primary: Option<NodeId>,
    anchor: Option<NodeId>,
}

impl LayerTreeState {
    fn sync_selection(&mut self, primary: Option<NodeId>) {
        if self.primary != primary {
            self.select_single(primary);
        }
    }

    fn select_single(&mut self, node: Option<NodeId>) {
        self.primary = node;
        self.anchor = node;
        self.selected = node.into_iter().collect();
    }

    fn select(&mut self, position: LayerPosition<'_>, modifiers: egui::Modifiers) {
        let node = position.entry().node;
        let level = position.level;
        let same_level = self.primary.and_then(|id| level.index_of(id)).is_some();
        if !same_level {
            self.select_single(Some(node));
            return;
        }
        self.selected.retain(|&id| level.index_of(id).is_some());
        if modifiers.shift {
            let anchor = self
                .anchor
                .and_then(|id| level.index_of(id))
                .unwrap_or(position.index);
            let start = anchor.min(position.index);
            let end = anchor.max(position.index);
            self.selected = level.entries[start..=end]
                .iter()
                .map(|row| row.node)
                .collect();
        } else if modifiers.command || modifiers.ctrl || modifiers.mac_cmd {
            if !self.selected.remove(&node) {
                self.selected.insert(node);
            }
            self.anchor = Some(node);
        } else {
            self.select_single(Some(node));
        }
        self.primary = Some(node);
    }
}

/// Label, tooltip and badge keys of one blend mode.
#[derive(Clone, Copy)]
struct ModeKeys {
    name: &'static str,
    tip: &'static str,
    short: &'static str,
}

const fn keys(name: &'static str, tip: &'static str, short: &'static str) -> ModeKeys {
    ModeKeys { name, tip, short }
}

fn colour_keys(blend: LayerBlend) -> ModeKeys {
    match blend {
        LayerBlend::Normal => keys("blend-normal", "blend-normal-tip", ""),
        LayerBlend::Multiply => keys(
            "blend-multiply",
            "blend-multiply-tip",
            "blend-multiply-short",
        ),
        LayerBlend::Screen => keys("blend-screen", "blend-screen-tip", "blend-screen-short"),
        LayerBlend::Overlay => keys("blend-overlay", "blend-overlay-tip", "blend-overlay-short"),
        LayerBlend::SoftLight => keys(
            "blend-soft-light",
            "blend-soft-light-tip",
            "blend-soft-light-short",
        ),
        LayerBlend::Add => keys("blend-add", "blend-add-tip", "blend-add-short"),
        LayerBlend::Subtract => keys(
            "blend-subtract",
            "blend-subtract-tip",
            "blend-subtract-short",
        ),
        LayerBlend::Darken => keys("blend-darken", "blend-darken-tip", "blend-darken-short"),
        LayerBlend::Lighten => keys("blend-lighten", "blend-lighten-tip", "blend-lighten-short"),
    }
}

fn height_keys(mode: HeightBlendMode) -> ModeKeys {
    match mode {
        HeightBlendMode::Normal => keys("blend-normal", "blend-normal-tip", ""),
        HeightBlendMode::Add => keys("blend-add", "blend-height-add-tip", "blend-add-short"),
        HeightBlendMode::Subtract => keys(
            "blend-subtract",
            "blend-height-subtract-tip",
            "blend-subtract-short",
        ),
        HeightBlendMode::Max => keys("blend-max", "blend-max-tip", "blend-max-short"),
        HeightBlendMode::Min => keys("blend-min", "blend-min-tip", "blend-min-short"),
    }
}

fn surface_keys(mode: SurfaceBlendMode) -> ModeKeys {
    match mode {
        SurfaceBlendMode::Normal => keys("blend-normal", "blend-normal-tip", ""),
        SurfaceBlendMode::Multiply => keys(
            "blend-multiply",
            "blend-multiply-tip",
            "blend-multiply-short",
        ),
        SurfaceBlendMode::Add => keys("blend-add", "blend-add-tip", "blend-add-short"),
        SurfaceBlendMode::Subtract => keys(
            "blend-subtract",
            "blend-subtract-tip",
            "blend-subtract-short",
        ),
        SurfaceBlendMode::Min => keys("blend-min", "blend-min-tip", "blend-min-short"),
        SurfaceBlendMode::Max => keys("blend-max", "blend-max-tip", "blend-max-short"),
    }
}

fn normal_keys(mode: NormalBlendMode) -> ModeKeys {
    match mode {
        NormalBlendMode::Normal => keys("blend-normal", "blend-normal-tip", ""),
        NormalBlendMode::Combine => {
            keys("blend-combine", "blend-combine-tip", "blend-combine-short")
        }
    }
}

fn change((address, channels): (ParameterAddress, LayerChannels)) -> UiAction {
    UiAction::Change {
        address,
        value: ParameterValue::LayerChannels(channels),
    }
}

/// A compact dropdown of blend modes. Every choice explains itself in a tooltip.
fn mode_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: T,
    choices: &[T],
    keys: impl Fn(T) -> ModeKeys,
    width: Option<f32>,
) -> (egui::Response, Option<T>) {
    let mut picked = current;
    // Tall enough for every mode without scrolling.
    let mut combo = egui::ComboBox::from_id_salt(id)
        .selected_text(label(keys(current).name))
        .height(400.);
    if let Some(width) = width {
        combo = combo.width(width);
    }
    let response = combo
        .show_ui(ui, |ui| {
            for &mode in choices {
                ui.selectable_value(&mut picked, mode, label(keys(mode).name))
                    .on_hover_text(label(keys(mode).tip));
            }
        })
        .response
        .on_hover_text(label(keys(current).tip));
    (response, (picked != current).then_some(picked))
}

/// The short badge and tooltip for a layer row whose blending is not Normal.
fn blend_badge(data: &LayerRow) -> Option<(String, String)> {
    let colour = match data {
        LayerRow::Paint(paint) => paint.blend,
        LayerRow::Decal(decal) => decal.blend,
        LayerRow::Material(material) => material.blend,
        LayerRow::Group { blend, .. } => *blend,
    };
    let mut modes = Vec::new();
    if colour != LayerBlend::Normal {
        modes.push(("blend-badge-colour", colour_keys(colour)));
    }
    if let LayerRow::Material(material) = data {
        let c = material.channels;
        if !c.height_mode.is_normal() {
            modes.push(("blend-badge-height", height_keys(c.height_mode)));
        }
        if !c.surface_mode.is_normal() {
            modes.push(("blend-badge-surface", surface_keys(c.surface_mode)));
        }
        if !c.normal_mode.is_normal() {
            modes.push(("blend-badge-normal", normal_keys(c.normal_mode)));
        }
    }
    let (_, first) = modes.first()?;
    let tip = modes
        .iter()
        .map(|(channel, keys)| format!("{}: {}", label(channel), label(keys.name)))
        .collect::<Vec<_>>()
        .join(" · ");
    Some((
        label(first.short),
        format!("{}: {tip}", label("layer-blend")),
    ))
}

pub(super) fn blend_picker(
    ui: &mut egui::Ui,
    selected: Option<(NodeId, LayerBlend)>,
) -> egui::InnerResponse<Option<CommandRequest>> {
    let blend = selected.map(|(_, mode)| mode).unwrap_or_default();
    let ParameterSchema::LayerBlend { choices, .. } =
        &ParameterId::LayerBlend.material_descriptor().value_schema
    else {
        unreachable!("layer blend descriptor")
    };
    let (response, picked) = ui
        .horizontal(|ui| {
            ui.label(label("layer-blend"));
            ui.add_enabled_ui(selected.is_some(), |ui| {
                mode_combo(ui, "paint-blend", blend, choices, colour_keys, None)
            })
            .inner
        })
        .inner;
    let request = selected
        .zip(picked)
        .map(|((node, _), blend)| CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::LayerBlend,
            },
            value: ParameterValue::LayerBlend(blend),
            gesture: None,
        });
    egui::InnerResponse {
        inner: request,
        response,
    }
}

pub(crate) fn diameter_px(radius: f32, extent: Extent) -> u32 {
    let max = max_diameter_px(extent);
    (radius * max as f32).round().clamp(1., max as f32) as u32
}

pub(crate) fn radius_uv(diameter: u32, extent: Extent) -> f32 {
    diameter as f32 / max_diameter_px(extent) as f32
}

pub(crate) fn max_diameter_px(extent: Extent) -> u32 {
    2 * extent.width.max(extent.height)
}

impl Controls {
    pub(super) fn browse_layer_photo(&mut self, kind: LayerPhotoKind, replace: Option<NodeId>) {
        #[cfg(test)]
        if let Some(path) = self.workspace.layer_photo_picker_path.take() {
            self.request_layer_photo(kind, path, replace);
            return;
        }
        if self.native_files.enabled
            && let Some(path) = rfd::FileDialog::new()
                .set_title(label(match kind {
                    LayerPhotoKind::Decal => "decal-picker",
                    LayerPhotoKind::Material => "material-photo-picker",
                }))
                .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                .pick_file()
        {
            self.request_layer_photo(kind, path, replace);
        }
    }

    pub(crate) fn add_paint_layer(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        if self.messages.command.is_empty() {
            self.set_brush_enabled(true);
        }
    }

    pub(crate) fn paint_status(&self) -> Option<String> {
        let tool = self.active_paint_tool()?;
        let node = self.session.view_state().selected_layer?;
        let mut args = FluentArgs::new();
        if tool == PaintTool::Transform {
            if self.session.view_state().tiles.random_rotation {
                return Some(label("transform-random-rotation"));
            }
            args.set(
                "layer",
                self.display_layer_name(
                    node,
                    decal(&self.session, node)?.ordinal,
                    "decal-layer-name",
                ),
            );
            return Some(labels::format("transform-status", Some(&args)));
        }
        args.set(
            "layer",
            self.display_layer_name(
                node,
                paint_layer(&self.session, node)?.ordinal,
                "paint-layer-name",
            ),
        );
        if tool == PaintTool::Clone {
            let status = match self.inspectors.clone.mode {
                CloneMode::Clone => "cloning-status",
                CloneMode::Heal => "healing-status",
            };
            return Some(labels::format(status, Some(&args)));
        }
        if tool == PaintTool::Eraser {
            return Some(labels::format("erasing-status", Some(&args)));
        }
        let paint = self.inspectors.paint.values();
        let channels: Vec<_> = [
            (MapKind::Albedo, paint.color.is_some()),
            (MapKind::Roughness, paint.roughness.is_some()),
            (MapKind::Metallic, paint.metallic.is_some()),
            (MapKind::Height, paint.height.is_some()),
        ]
        .into_iter()
        .filter(|(_, enabled)| *enabled)
        .map(|(map, _)| material_ui::labels::text(material_ui::map_label(map)))
        .collect();
        args.set(
            "channels",
            if channels.is_empty() {
                label("no-paint-channels")
            } else {
                channels.join(" + ")
            },
        );
        Some(labels::format("painting-status", Some(&args)))
    }

    pub(super) fn material_layer_available(&self) -> bool {
        self.session
            .availability()
            .iter()
            .any(|command| command.id == CommandId::AddMaterialLayer && command.enabled)
    }

    /// Why a material layer cannot be added right now.
    pub(super) fn material_layer_unavailable_hint(&self) -> String {
        let has_height = self.session.snapshot().is_some_and(|s| {
            s.graph
                .material_outputs()
                .is_some_and(|outputs| outputs.contains_key(&MapKind::Height))
        });
        label(if has_height {
            "material-layer-finish-edit"
        } else {
            "material-layer-needs-height"
        })
    }

    pub(super) fn add_material_solid(&mut self) {
        self.action(UiAction::Request(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        }));
    }

    /// The "+ Layer" menu shared by Paint and Mix: one list of layer kinds.
    pub(super) fn add_layer_menu(&mut self, ui: &mut egui::Ui) {
        let (menu, _) =
            egui::containers::menu::MenuButton::new(format!("+ {}", label("add-layer")))
                .ui(ui, |ui| self.show_add_layer_entries(ui, true));
        #[cfg(test)]
        {
            self.workspace.layout.add_layer = Some(menu.rect);
        }
        #[cfg(not(test))]
        let _ = menu;
    }

    pub(crate) fn show_add_layer_entries(&mut self, ui: &mut egui::Ui, layer_panel: bool) {
        if ui.button(label("paint-layer-type")).clicked() {
            self.add_paint_layer();
            ui.close();
        }
        if ui.button(label("decal-layer-type")).clicked() {
            ui.close();
            self.browse_layer_photo(LayerPhotoKind::Decal, None);
        }
        let in_mix = self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix;
        if !in_mix
            && ui
                .add_enabled(
                    self.material_layer_available(),
                    egui::Button::new(label("atlas-add")),
                )
                .on_disabled_hover_text(self.material_layer_unavailable_hint())
                .clicked()
        {
            ui.close();
            self.browse_atlas();
        }
        let material = ui
            .add_enabled_ui(self.material_layer_available(), |ui| {
                ui.menu_button(label("material-layer-type"), |ui| {
                    if ui.button(label("material-from-photo")).clicked() {
                        ui.close();
                        self.browse_layer_photo(LayerPhotoKind::Material, None);
                    }
                    if ui.button(label("material-from-set")).clicked() {
                        ui.close();
                        self.browse_material_set();
                    }
                    if ui.button(label("material-source-solid")).clicked() {
                        ui.close();
                        self.add_material_solid();
                    }
                })
                .response
            })
            .inner;
        if !in_mix {
            for (key, entry) in super::library::PROCEDURAL_TILES {
                if ui
                    .add_enabled(
                        self.material_layer_available(),
                        egui::Button::new(label(key)),
                    )
                    .clicked()
                {
                    self.add_library_entry(entry, None);
                    ui.close();
                }
            }
        }
        let material = material.on_disabled_hover_text(self.material_layer_unavailable_hint());
        #[cfg(test)]
        {
            if layer_panel {
                self.workspace.layout.add_material_enabled = material.enabled();
            }
        }
        #[cfg(not(test))]
        let _ = (material, layer_panel);
    }

    fn mix_layer_add_tools(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for (index, (add, icon, name, tip)) in MixLayerAdd::TOOLS.into_iter().enumerate() {
                let tooltip = format!("{}\n{}", label(name), label(tip));
                let button = ui
                    .add_enabled_ui(self.mix_layer_add_enabled(add), |ui| {
                        studio::small_button(ui, icon, &tooltip, false)
                    })
                    .inner
                    .on_disabled_hover_text(&tooltip);
                #[cfg(test)]
                {
                    self.workspace.layout.mix_layer_tools[index] = Some(button.rect);
                }
                #[cfg(not(test))]
                let _ = index;
                if matches!(add, MixLayerAdd::Material | MixLayerAdd::Atlas) {
                    self.mix_layer_source_menu(&button, add, "layer-tools-source");
                } else if button.clicked() {
                    self.add_mix_layer(add);
                }
            }
            let button = studio::small_button(ui, Icon::More, &label("add-layer"), false);
            #[cfg(test)]
            {
                self.workspace.layout.add_layer = Some(button.rect);
                self.workspace.layout.add_material_enabled = self.material_layer_available();
            }
            egui::Popup::menu(&button).show(|ui| {
                for (add, _, name, _) in MixLayerAdd::TOOLS {
                    ui.add_enabled_ui(self.mix_layer_add_enabled(add), |ui| {
                        if matches!(add, MixLayerAdd::Material | MixLayerAdd::Atlas) {
                            ui.menu_button(label(name), |ui| {
                                self.mix_layer_source_choices(ui, add)
                            });
                        } else if ui.button(label(name)).clicked() {
                            self.add_mix_layer(add);
                            ui.close();
                        }
                    });
                }
            });
        });
    }

    fn mix_layer_source_menu(&mut self, button: &egui::Response, add: MixLayerAdd, salt: &str) {
        egui::Popup::menu(button)
            .id(button.id.with(salt))
            .show(|ui| self.mix_layer_source_choices(ui, add));
    }

    fn mix_layer_source_choices(&mut self, ui: &mut egui::Ui, add: MixLayerAdd) {
        if matches!(add, MixLayerAdd::Atlas) {
            if ui.button(label("atlas-add")).clicked() {
                ui.close();
                self.browse_atlas();
            }
            if ui.button(label("decal-layer-type")).clicked() {
                ui.close();
                self.browse_layer_photo(LayerPhotoKind::Decal, None);
            }
        } else {
            if ui.button(label("library")).clicked() {
                ui.close();
                self.open_layer_library(super::library::LibraryFilter::Materials);
            }
            if ui.button(label("material-from-photo")).clicked() {
                ui.close();
                self.browse_layer_photo(LayerPhotoKind::Material, None);
            }
            if ui.button(label("material-from-set")).clicked() {
                ui.close();
                self.browse_material_set();
            }
        }
    }

    fn mix_layer_add_enabled(&self, add: MixLayerAdd) -> bool {
        match add {
            MixLayerAdd::Smart => true,
            MixLayerAdd::Paint => !self.layer_edit_busy(),
            _ => self.material_layer_available(),
        }
    }

    fn open_layer_library(&mut self, filter: super::library::LibraryFilter) {
        self.workspace.library_open = Some(true);
        self.workspace.library_filter = filter;
        self.workspace.library_query.clear();
    }

    fn add_mix_layer(&mut self, add: MixLayerAdd) {
        use super::library::{LibraryDrag, LibraryFilter};
        match add {
            MixLayerAdd::Smart => self.open_layer_library(LibraryFilter::Smart),
            MixLayerAdd::Solid => self.add_material_solid(),
            MixLayerAdd::Liquid => self.add_library_entry(LibraryDrag::Liquid, None),
            MixLayerAdd::Noise => self.add_library_entry(LibraryDrag::Noise, None),
            MixLayerAdd::Paint => self.add_paint_layer(),
            MixLayerAdd::Group => {
                let Some(snapshot) = self.session.snapshot() else {
                    return;
                };
                let Some(output) = snapshot
                    .graph
                    .material_outputs()
                    .and_then(|outputs| outputs.get(&MapKind::Height))
                else {
                    return;
                };
                let Ok(extent) = snapshot.graph.material_output_extent(*output) else {
                    return;
                };
                self.action(UiAction::Request(CommandRequest::InsertGroup {
                    token: texelith_core::ImportToken(0),
                    group: Box::new(texelith_core::Layer {
                        id: LayerId(1),
                        placement: Placement::default(),
                        channels: LayerChannels::default(),
                        tag: None,
                        ordinal: 1,
                        name: None,
                        visible: true,
                        opacity: 1.,
                        clip_to_below: false,
                        blend: LayerBlend::Normal,
                        extent,
                        kind: LayerKind::Group {
                            children: Vec::new(),
                        },
                        mask: None,
                    }),
                    assets: Vec::new(),
                    files: Default::default(),
                    above: None,
                }));
                if self.messages.command.is_empty() {
                    self.expand_inserted_group();
                }
            }
            MixLayerAdd::Material | MixLayerAdd::Atlas => unreachable!("layer source menu"),
        }
    }

    fn layer_tree(&self) -> Vec<LayerEntry> {
        self.session
            .layer_document()
            .map_or_else(Vec::new, |doc| LayerEntry::read(&doc.layers.layers))
    }

    fn layer_edit_busy(&self) -> bool {
        let history = self.session.history();
        history.active_gesture.is_some() || history.active_stroke.is_some()
    }

    fn group_nodes(
        &self,
        root: LayerLevel<'_>,
        node_count: usize,
    ) -> Result<Vec<NodeId>, &'static str> {
        let Some(selected) = self.session.view_state().selected_layer else {
            return Err("group-layer-select");
        };
        self.group_nodes_from(root, selected, node_count)
    }

    /// The layers "Group" puts in a new group when it starts from `node`: the
    /// selection when `node` is part of it, otherwise `node` alone.
    fn group_nodes_from(
        &self,
        root: LayerLevel<'_>,
        node: NodeId,
        node_count: usize,
    ) -> Result<Vec<NodeId>, &'static str> {
        let Some(position) = root.find(node) else {
            return Err("group-layer-select");
        };
        let selection = &self.workspace.layer_tree;
        let level = position.level;
        let indices: Vec<_> =
            if selection.primary == Some(node) || selection.selected.contains(&node) {
                level
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| selection.selected.contains(&entry.node))
                    .map(|(index, _)| index)
                    .collect()
            } else {
                vec![position.index]
            };
        let (Some(&first), Some(&last)) = (indices.first(), indices.last()) else {
            return Err("group-layer-select");
        };
        if last - first + 1 != indices.len() {
            return Err("group-layer-contiguous");
        }
        let entries = &level.entries[first..=last];
        if entries
            .iter()
            .any(|entry| level.depth + 1 + entry.group_depth() > MAX_GROUP_DEPTH)
        {
            return Err("group-layer-depth");
        }
        if entries[0].clipped {
            return Err("group-layer-clipped-first");
        }
        if self.layer_edit_busy() {
            return Err("layer-finish-edit");
        }
        if node_count >= texelith_core::MAX_MATERIAL_NODES {
            return Err("group-layer-limit");
        }
        Ok(entries.iter().map(|entry| entry.node).collect())
    }

    fn dispatch_group(&mut self, nodes: Vec<NodeId>) {
        let first = nodes[0];
        self.action(UiAction::Request(CommandRequest::GroupLayers { nodes }));
        if !self.messages.command.is_empty() {
            return;
        }
        let group = self.session.layer_document().and_then(|doc| {
            doc.layers.walk().find_map(|layer| match &layer.kind {
                LayerKind::Group { children }
                    if children
                        .first()
                        .is_some_and(|child| child.id.node() == first) =>
                {
                    Some(layer.id.node())
                }
                _ => None,
            })
        });
        if let Some(group) = group {
            self.workspace.layer_tree.collapsed.remove(&group);
            self.select_single_layer(Some(group));
        }
    }

    pub(crate) fn layer_group_shortcut(&mut self, ungroup: bool) {
        if !matches!(
            self.session.view_state().workspace,
            texelith_core::WorkspaceMode::Paint | texelith_core::WorkspaceMode::Mix
        ) {
            return;
        }
        let tree = self.layer_tree();
        let root = LayerLevel::root(&tree);
        if ungroup {
            if let Some(position) = self
                .session
                .view_state()
                .selected_layer
                .and_then(|id| root.find(id))
                && self.ungroup_disabled(position).is_none()
                && position.children().is_some()
            {
                self.ungroup(position.entry().node);
            }
        } else if let Some(snapshot) = self.session.snapshot()
            && let Ok(nodes) = self.group_nodes(root, snapshot.graph.material_nodes().len())
        {
            self.dispatch_group(nodes);
        }
    }

    fn select_single_layer(&mut self, node: Option<NodeId>) {
        if self.session.view_state().selected_layer != node {
            self.action(UiAction::Request(CommandRequest::SelectLayer { node }));
        }
        if self.session.view_state().selected_layer == node {
            self.workspace.layer_tree.select_single(node);
        }
    }

    fn select_layer_row(&mut self, position: LayerPosition<'_>, modifiers: egui::Modifiers) {
        let primary = self.session.view_state().selected_layer;
        let node = Some(position.entry().node);
        if primary != node {
            self.action(UiAction::Request(CommandRequest::SelectLayer { node }));
        }
        if self.session.view_state().selected_layer == node {
            let selection = &mut self.workspace.layer_tree;
            selection.sync_selection(primary);
            selection.select(position, modifiers);
        }
    }

    /// Right-click selects the row first, unless it is already part of the
    /// selection the menu can act on.
    fn select_for_menu(&mut self, position: LayerPosition<'_>) {
        let node = position.entry().node;
        if !self.workspace.layer_tree.selected.contains(&node) {
            self.select_layer_row(position, egui::Modifiers::NONE);
        }
    }

    fn ungroup_disabled(&self, position: LayerPosition<'_>) -> Option<&'static str> {
        if self.layer_edit_busy() {
            return Some("layer-finish-edit");
        }
        (position
            .children()
            .is_some_and(|level| level.entries.is_empty())
            && position.removal_breaks_clip())
        .then_some("layer-would-break-clip")
    }

    fn ungroup(&mut self, node: NodeId) {
        self.action(UiAction::Request(CommandRequest::UngroupLayer { node }));
        if self.messages.command.is_empty() {
            self.workspace.layer_tree.collapsed.remove(&node);
        }
    }

    fn clip_disabled(&self, position: LayerPosition<'_>) -> Option<&'static str> {
        if position.index == 0 {
            Some("clip-needs-layer-below")
        } else {
            self.layer_edit_busy().then_some("layer-finish-edit")
        }
    }

    fn toggle_clip(&mut self, position: LayerPosition<'_>) {
        self.action(UiAction::Request(CommandRequest::SetClip {
            node: position.entry().node,
            clip: !position.entry().clipped,
        }));
    }

    /// Group and delete controls shared by the layer panels.
    pub(super) fn layer_selection_tools(&mut self, ui: &mut egui::Ui, node_count: usize) {
        let selected = self.session.view_state().selected_layer;
        if self.session.view_state().workspace != texelith_core::WorkspaceMode::Mix
            && ui
                .add_enabled_ui(selected.is_some() && !self.layer_edit_busy(), |ui| {
                    studio::small_button(
                        ui,
                        Icon::Duplicate,
                        &label("duplicate-layer-shortcut"),
                        false,
                    )
                })
                .inner
                .clicked()
        {
            self.duplicate_selected_layer();
        }
        let tree = self.layer_tree();
        let root = LayerLevel::root(&tree);
        let nodes = self.group_nodes(root, node_count);
        let group = ui
            .add_enabled_ui(nodes.is_ok(), |ui| {
                studio::small_button(ui, Icon::Folder, &label("group-layer-shortcut"), false)
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.group_layers = Some((group.rect, group.enabled()));
        }
        match nodes {
            Ok(nodes) if group.clicked() => self.dispatch_group(nodes),
            Err(hint) => {
                group.on_disabled_hover_text(label(hint));
            }
            _ => {}
        }
        let (selected, delete_hint) = self.layer_delete_target(root);
        let delete = ui
            .add_enabled_ui(selected.is_some() && delete_hint.is_none(), |ui| {
                studio::small_button(ui, Icon::Delete, &label("delete-layer"), false)
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.delete_layer = Some(delete.rect);
        }
        self.handle_layer_delete(delete, selected, delete_hint);
    }

    fn layer_delete_target(&self, root: LayerLevel<'_>) -> (Option<NodeId>, Option<&'static str>) {
        let selected = self.session.view_state().selected_layer;
        let selected_position = selected.and_then(|id| root.find(id));
        let delete_hint = if self.layer_edit_busy() {
            Some("layer-finish-edit")
        } else if selected_position.is_some_and(LayerPosition::removal_breaks_clip) {
            Some("layer-would-break-clip")
        } else {
            None
        };
        (
            selected.filter(|_| selected_position.is_some()),
            delete_hint,
        )
    }

    pub(crate) fn layer_menu_selection_actions(&mut self, ui: &mut egui::Ui) {
        let tree = self.layer_tree();
        let (selected, delete_hint) = self.layer_delete_target(LayerLevel::root(&tree));
        if ui
            .add_enabled(
                selected.is_some() && !self.layer_edit_busy(),
                egui::Button::new(label("duplicate-layer")).shortcut_text("Ctrl+D"),
            )
            .clicked()
        {
            self.duplicate_selected_layer();
            ui.close();
        }
        let delete = ui.add_enabled(
            selected.is_some() && delete_hint.is_none(),
            egui::Button::new(label("delete-layer")),
        );
        if delete.clicked() {
            ui.close();
        }
        self.handle_layer_delete(delete, selected, delete_hint);
    }

    fn handle_layer_delete(
        &mut self,
        delete: egui::Response,
        selected: Option<NodeId>,
        delete_hint: Option<&'static str>,
    ) {
        if let Some(hint) = delete_hint {
            delete.on_disabled_hover_text(label(hint));
        } else if delete.clicked()
            && let Some(node) = selected
        {
            self.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
        }
    }

    pub(crate) fn expand_inserted_group(&mut self) {
        if let Some(group) = self.session.view_state().selected_layer {
            self.workspace.layer_tree.collapsed.remove(&group);
            self.workspace.layer_tree.select_single(Some(group));
        }
    }

    pub(crate) fn flatten_layer_name(&self, node: NodeId) -> String {
        LayerRow::read(&self.session, node)
            .map(|row| {
                let (key, ordinal, ..) = row.metadata();
                self.display_layer_name(node, ordinal, key)
            })
            .unwrap_or_default()
    }

    fn display_layer_name(&self, node: NodeId, ordinal: u32, key: &str) -> String {
        self.session
            .layer_document()
            .and_then(|doc| doc.layers.layer(LayerId(node.0)))
            .and_then(|layer| layer.name.clone())
            .or_else(|| {
                if self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix {
                    self.layer_source_name(node)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| layer_name(ordinal, key))
    }

    fn begin_layer_rename(&mut self, node: NodeId) {
        if !self.layer_edit_busy() {
            let name = self
                .flatten_layer_name(node)
                .replace(['\u{2068}', '\u{2069}'], "");
            self.workspace.layer_rename = Some((node, name, true));
        }
    }

    pub(crate) fn layer_rename_dialog(&mut self, ctx: &egui::Context) {
        let Some((node, mut name, focus)) = self.workspace.layer_rename.take() else {
            return;
        };
        if !self
            .session
            .layer_document()
            .is_some_and(|doc| doc.layers.layer(LayerId(node.0)).is_some())
        {
            return;
        }
        let mut submit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("rename-layer")).show(ctx, |ui| {
            ui.heading(label("rename-layer"));
            let mut field = egui::TextEdit::singleline(&mut name).show(ui);
            if focus {
                use egui::text::{CCursor, CCursorRange};
                field.state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(name.chars().count()),
                )));
                field.state.store(ui.ctx(), field.response.id);
                field.response.request_focus();
            }
            submit = field.response.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                submit |= ui.button(label("rename")).clicked();
                cancel = ui.button(label("library-bake-cancel")).clicked();
            });
        });
        if submit {
            if name.trim()
                != self
                    .flatten_layer_name(node)
                    .replace(['\u{2068}', '\u{2069}'], "")
            {
                self.action(UiAction::Request(CommandRequest::RenameLayer {
                    node,
                    name,
                }));
            }
        } else if !cancel && !modal.should_close() {
            self.workspace.layer_rename = Some((node, name, false));
        }
    }

    pub(crate) fn duplicate_selected_layer(&mut self) {
        if let Some(node) = self.session.view_state().selected_layer {
            self.duplicate_layer(node);
        }
    }

    fn duplicate_layer(&mut self, node: NodeId) {
        if !self.layer_edit_busy() {
            self.action(UiAction::Request(CommandRequest::DuplicateLayer { node }));
        }
    }

    fn layer_more_menu(
        &mut self,
        ui: &mut egui::Ui,
        position: LayerPosition<'_>,
        mask: Option<bool>,
    ) -> egui::Response {
        let more = studio::small_button(ui, Icon::More, &label("more-layer"), false);
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_more
            .insert(position.entry().node, more.rect);
        egui::Popup::menu(&more).show(|ui| self.layer_menu_items(ui, position, mask));
        more
    }

    /// One layer's actions, shared by its ⋯ button and its right-click menu.
    /// `mask` is whether the layer has a mask when it can carry one in Mix.
    /// Disabled entries explain why on hover.
    fn layer_menu_items(
        &mut self,
        ui: &mut egui::Ui,
        position: LayerPosition<'_>,
        mask: Option<bool>,
    ) {
        let node = position.entry().node;
        let mix = self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix;
        // The Mix base covers the whole stack: it is not grouped or clipped.
        let base = mix && self.is_mix_base(node);
        let disabled = self.layer_edit_busy().then_some("layer-finish-edit");
        if self.layer_menu_entry(ui, "rename", disabled) {
            self.begin_layer_rename(node);
            ui.close();
        }
        let duplicate = ui.add_enabled(
            disabled.is_none(),
            egui::Button::new(label("duplicate-layer")).shortcut_text("Ctrl+D"),
        );
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_menu_items
            .insert("duplicate-layer", duplicate.rect);
        if let Some(reason) = disabled {
            duplicate.on_disabled_hover_text(label(reason));
        } else if duplicate.clicked() {
            self.duplicate_layer(node);
            ui.close();
        }
        let delete_hint = disabled.or_else(|| {
            position
                .removal_breaks_clip()
                .then_some("layer-would-break-clip")
        });
        if self.layer_menu_entry(ui, "delete-layer", delete_hint) {
            self.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
            ui.close();
            return;
        }
        let visible = LayerRow::read(&self.session, node).is_some_and(|row| row.metadata().3);
        if self.layer_menu_entry(ui, if visible { "layer-hide" } else { "layer-show" }, None) {
            self.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::LayerVisible,
                },
                value: ParameterValue::Bool(!visible),
            });
            ui.close();
        }
        if let Some(has_mask) = mask {
            ui.separator();
            if has_mask {
                if self.layer_menu_entry(ui, "mix-mask-edit", None) {
                    self.open_mask_view(node);
                    ui.close();
                }
                if self.layer_menu_entry(ui, "mask-remove", disabled) {
                    self.action(UiAction::Request(CommandRequest::RemoveMask { node }));
                    ui.close();
                }
            } else if self.layer_menu_entry(ui, "layer-add-mask", disabled) {
                self.add_mask_and_open(node);
                ui.close();
            }
        }
        ui.separator();
        let node_count = self
            .session
            .snapshot()
            .map_or(0, |snapshot| snapshot.graph.material_nodes().len());
        let tree = self.layer_tree();
        let group = self.group_nodes_from(LayerLevel::root(&tree), node, node_count);
        if !base
            && self.layer_menu_entry(ui, "group-layer", group.as_ref().err().copied())
            && let Ok(nodes) = group
        {
            self.dispatch_group(nodes);
            ui.close();
            return;
        }
        if position.children().is_some() && mix {
            let reason = self.flatten_disabled(Some(node));
            let button =
                ui.add_enabled(reason.is_none(), egui::Button::new(label("flatten-group")));
            if let Some(reason) = reason {
                button.on_disabled_hover_text(reason);
            } else if button.clicked() {
                self.request_flatten(Some(node), self.flatten_layer_name(node));
                ui.close();
            }
        }
        if mix && position.children().is_some() && ui.button(label("smart-save-as")).clicked() {
            // Fluent isolates interpolated ordinals for display. Keep the
            // visible name when using it as editable text and a filename.
            let name = self
                .flatten_layer_name(node)
                .replace(['\u{2068}', '\u{2069}'], "");
            self.library.smart.naming = Some((node, self.session.document_revision(), name));
            ui.close();
        }
        ui.menu_button(label("colour-tag"), |ui| {
            ui.horizontal(|ui| {
                for (tag, name) in TAG_SWATCHES {
                    let selected = position.entry().tag == Some(tag);
                    let response = ui
                        .add(
                            egui::Button::new(if selected { "✓" } else { " " })
                                .fill(theme::layer_tag_colour(tag))
                                .min_size(egui::vec2(19., 20.)),
                        )
                        .on_hover_text(label(name));
                    #[cfg(test)]
                    self.workspace
                        .layout
                        .tag_swatches
                        .push((tag, response.rect));
                    if response.clicked() {
                        self.action(UiAction::Request(CommandRequest::SetLayerTag {
                            node,
                            tag: Some(tag),
                        }));
                        ui.close();
                    }
                }
            });
            if ui
                .selectable_label(position.entry().tag.is_none(), label("tag-none"))
                .clicked()
            {
                self.action(UiAction::Request(CommandRequest::SetLayerTag {
                    node,
                    tag: None,
                }));
                ui.close();
            }
        });
        let clipped = position.entry().clipped;
        if !base && layer_menu_button(ui, clip_label(clipped), self.clip_disabled(position)) {
            self.toggle_clip(position);
            ui.close();
        }
        if position.children().is_some()
            && layer_menu_button(ui, "ungroup-layer", self.ungroup_disabled(position))
        {
            self.ungroup(node);
            ui.close();
        }
        for (key, index) in [
            (
                "move-layer-up",
                (position.index + 1 < position.level.entries.len()).then_some(position.index + 1),
            ),
            ("move-layer-down", position.index.checked_sub(1)),
        ] {
            let request = if self.layer_edit_busy() {
                Err("layer-finish-edit")
            } else {
                index
                    .ok_or("layer-move-boundary")
                    .and_then(|index| layer_move(position, position.level, index))
            };
            if layer_menu_button(ui, key, request.as_ref().err().copied())
                && let Ok(request) = request
            {
                self.action(UiAction::Request(request));
                ui.close();
            }
        }
    }

    /// A menu entry that reports its rect to tests and explains why it is
    /// disabled on hover.
    fn layer_menu_entry(
        &mut self,
        ui: &mut egui::Ui,
        key: &'static str,
        disabled: Option<&str>,
    ) -> bool {
        let button = ui.add_enabled(disabled.is_none(), egui::Button::new(label(key)));
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_menu_items
            .insert(key, button.rect);
        if let Some(disabled) = disabled {
            button.on_disabled_hover_text(label(disabled));
            false
        } else {
            button.clicked()
        }
    }

    /// Right-click menu of the legacy base row: only its visibility applies.
    fn base_row_menu(&mut self, ui: &mut egui::Ui, visible: bool) {
        if self.layer_menu_entry(ui, if visible { "layer-hide" } else { "layer-show" }, None)
            && let Some(snapshot) = self.session.snapshot()
        {
            self.action(UiAction::Request(CommandRequest::SetVisible {
                map: self.map_under_mask(snapshot.graph.selected_output_ref()),
                visible: !visible,
            }));
            ui.close();
        }
    }

    /// Layer rows from the top of each level down to the base.
    fn layer_rows(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &texelith_core::EvaluationSnapshot,
        mix: bool,
    ) {
        let tree = self.layer_tree();
        let root = LayerLevel::root(&tree);
        let primary = self.session.view_state().selected_layer;
        let selection = &mut self.workspace.layer_tree;
        selection.sync_selection(primary);
        if let Some(position) = primary.and_then(|node| root.find(node)) {
            selection
                .selected
                .retain(|&node| position.level.index_of(node).is_some());
        }
        self.layer_level_rows(ui, root, root, mix);
        if tree
            .iter()
            .any(|entry| entry.children.as_ref().is_some_and(|rows| !rows.is_empty()))
        {
            let (_, drop_area) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), theme::MD),
                egui::Sense::hover(),
            );
            if let Some(drag) = self.layer_drag(&drop_area)
                && let Some(source) = root.find(drag.node)
                && source.level.parent.is_some()
                && let Ok(request) = layer_move(source, root, 0)
            {
                self.layer_drop(ui, &drop_area, DropPlacement::Above, request);
            }
        }
        if self
            .session
            .layer_document()
            .is_some_and(|doc| doc.has_mix_placeholder())
        {
            return;
        }
        let map = self.map_under_mask(snapshot.graph.selected_output_ref());
        let state = self
            .session
            .view_state()
            .maps
            .get(&map)
            .copied()
            .unwrap_or_default();
        self.layer_row(ui, None, state.visible, mix, None);
        if mix
            && self
                .session
                .layer_document()
                .is_some_and(|doc| doc.base_solid().is_none())
        {
            ui.weak(label("mix-base-hint"));
        }
    }

    fn layer_level_rows(
        &mut self,
        ui: &mut egui::Ui,
        root: LayerLevel<'_>,
        level: LayerLevel<'_>,
        mix: bool,
    ) {
        for (index, entry) in level.entries.iter().enumerate().rev() {
            let node = entry.node;
            let position = LayerPosition { level, index };
            if let Some(data) = LayerRow::read(&self.session, node) {
                let mask = (mix && !self.is_mix_base(node) && !matches!(data, LayerRow::Paint(_)))
                    .then(|| has_layer_mask(&self.session, node));
                let row = self.layer_row(ui, Some((position, &data)), false, mix, mask);
                if let Some(drag) = self.layer_drag(&row)
                    && let Some(source) = root.find(drag.node)
                    && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                    && let Some((placement, request)) =
                        drop_on_layer(source, position, row.rect, pointer.y)
                    && self.layer_drop(ui, &row, placement, request)
                    && placement == DropPlacement::Into
                {
                    self.workspace.layer_tree.collapsed.remove(&node);
                }
                // A library tile dropped on a row goes above that row.
                if mix
                    && row
                        .dnd_hover_payload::<super::library::LibraryDrag>()
                        .is_some()
                {
                    ui.painter().hline(
                        row.rect.x_range(),
                        row.rect.top(),
                        egui::Stroke::new(2., theme::ACCENT),
                    );
                    if let Some(entry) = row.dnd_release_payload::<super::library::LibraryDrag>() {
                        self.add_library_entry(*entry, Some(node));
                    }
                }
            }
            if let Some(children) = position.children()
                && !self.workspace.layer_tree.collapsed.contains(&node)
            {
                self.layer_level_rows(ui, root, children, mix);
            }
        }
    }

    fn layer_drag(&self, response: &egui::Response) -> Option<std::sync::Arc<LayerDrag>> {
        response.dnd_hover_payload::<LayerDrag>().filter(|drag| {
            drag.document_revision == self.session.document_revision() && !self.layer_edit_busy()
        })
    }

    fn layer_drop(
        &mut self,
        ui: &egui::Ui,
        row: &egui::Response,
        placement: DropPlacement,
        request: CommandRequest,
    ) -> bool {
        let stroke = egui::Stroke::new(2., theme::ACCENT);
        match placement {
            DropPlacement::Above => ui
                .painter()
                .hline(row.rect.x_range(), row.rect.top(), stroke),
            DropPlacement::Below => {
                ui.painter()
                    .hline(row.rect.x_range(), row.rect.bottom(), stroke)
            }
            DropPlacement::Into => ui.painter().rect_stroke(
                row.rect,
                theme::RADIUS,
                egui::Stroke::new(1., theme::ACCENT),
                egui::StrokeKind::Inside,
            ),
        };
        if row.dnd_release_payload::<LayerDrag>().is_some() {
            self.action(UiAction::Request(request));
            return self.messages.command.is_empty();
        }
        false
    }

    /// Returns true when the selected layer has editable properties.
    pub(crate) fn show_layers(&mut self, ui: &mut egui::Ui) -> bool {
        let revision = self.session.document_revision();
        let snapshot = self.session.snapshot();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::XS;
            ui.add_enabled_ui(snapshot.is_some(), |ui| self.add_layer_menu(ui));
            self.layer_selection_tools(
                ui,
                snapshot
                    .as_ref()
                    .map_or(0, |snapshot| snapshot.graph.material_nodes().len()),
            );
        });
        let snapshot = if self.session.document_revision() != revision {
            self.session.snapshot()
        } else {
            snapshot
        };
        let Some(snapshot) = snapshot else {
            ui.add_enabled(false, egui::Label::new(label("base-layer")));
            blend_picker(ui, None);
            return false;
        };
        let snapshot = self.layer_rows_snapshot(ui, snapshot, false);
        theme::separator(ui);
        if self.active == crate::controls::DocumentFamily::Material
            && self.session.view_state().selected_layer.is_some()
        {
            self.inspectors.parameter_rects.clear();
            self.layer_properties_or_mask(ui, &snapshot.graph);
            self.sync_mask_paint();
            return true;
        }
        theme::section_label(ui, label("paint-properties"));
        if !self.messages.command.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.messages.command);
        }
        let Some((node, data)) = self
            .session
            .view_state()
            .selected_layer
            .and_then(|id| LayerRow::read(&self.session, id).map(|data| (id, data)))
        else {
            blend_picker(ui, None);
            self.paint_tools(ui);
            return false;
        };
        self.inspectors.parameter_rects.clear();
        if matches!(data, LayerRow::Material(_)) {
            return true;
        }
        let (_, _, opacity, _, _) = data.metadata();
        self.layer_slider(
            ui,
            ParameterAddress {
                node,
                parameter: ParameterId::LayerOpacity,
            },
            "opacity",
            opacity,
            0.0..=1.0,
        );
        let blend = match &data {
            LayerRow::Paint(paint) => Some(paint.blend),
            LayerRow::Decal(decal) => Some(decal.blend),
            LayerRow::Group { blend, .. } => Some(*blend),
            LayerRow::Material(_) => None,
        };
        if let Some(blend) = blend
            && let Some(request) = blend_picker(ui, Some((node, blend))).inner
        {
            self.action(UiAction::Request(request));
        }
        if let LayerRow::Decal(decal) = &data {
            self.layer_photo_properties(ui, node, LayerPhotoKind::Decal, &decal.image);
        }
        if matches!(data, LayerRow::Decal(_) | LayerRow::Group { .. }) {
            theme::separator(ui);
            theme::section_label(ui, label("mask-section"));
        }
        if self.active_paint_tool() == Some(PaintTool::Clone) {
            ui.weak(label("clone-source-hint"));
        }
        true
    }

    fn layer_rows_snapshot(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: texelith_core::EvaluationSnapshot,
        mix: bool,
    ) -> texelith_core::EvaluationSnapshot {
        let revision = self.session.document_revision();
        self.layer_rows(ui, &snapshot, mix);
        if self.session.document_revision() != revision {
            self.session.snapshot().unwrap_or(snapshot)
        } else {
            snapshot
        }
    }

    fn layer_slider(
        &mut self,
        ui: &mut egui::Ui,
        address: ParameterAddress,
        key: &str,
        mut value: f32,
        range: std::ops::RangeInclusive<f32>,
    ) {
        let mut responses = Vec::new();
        ui.push_id((address.node, key), |ui| {
            let draw = if address.parameter == ParameterId::BlurUnderlying {
                rows::float_wide_label
            } else {
                rows::float
            };
            draw(ui, &label(key), &mut value, range.clone(), &mut responses);
        });
        value = value.clamp(*range.start(), *range.end());
        #[cfg(test)]
        if matches!(
            address.parameter,
            ParameterId::HeightOffset
                | ParameterId::HeightSoftness
                | ParameterId::HeightWrap
                | ParameterId::PreserveDetails
        ) {
            self.workspace
                .layout
                .height_slider_enabled
                .push(responses.iter().all(egui::Response::enabled));
        }
        self.apply_parameter_responses(ui, address, ParameterValue::Float(value), &responses);
    }

    fn material_layer_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        material: MaterialLayer,
        base: bool,
    ) {
        if !base {
            self.blend_properties(ui, node, &material);
        }
        self.material_source_properties(ui, node, &material.source);
        if !matches!(material.source, MaterialPropertiesSource::Liquid(_)) {
            egui::CollapsingHeader::new(label("height-frequency"))
                .id_salt((node, "height-frequency"))
                .show(ui, |ui| {
                    for (parameter, key, value, range) in [
                        (
                            ParameterId::HeightFrequencyRadius,
                            "height-frequency-radius",
                            material.frequency_radius,
                            0.0..=128.0,
                        ),
                        (
                            ParameterId::HeightFrequencyLow,
                            "height-frequency-low",
                            material.frequency_low,
                            0.0..=2.0,
                        ),
                        (
                            ParameterId::HeightFrequencyHigh,
                            "height-frequency-high",
                            material.frequency_high,
                            0.0..=2.0,
                        ),
                    ] {
                        self.layer_slider(
                            ui,
                            ParameterAddress { node, parameter },
                            key,
                            value,
                            range,
                        );
                    }
                });
        }
        self.channel_properties(ui, node, &material, base);
        if !matches!(material.source, MaterialPropertiesSource::Solid(_)) {
            let seam_softness =
                self.model_preview_active() && !material.placement.projection.is_uv();
            // Mode, scale link, five transform fields and reset.
            let count = 8 + usize::from(seam_softness);
            let section = egui::CollapsingHeader::new(format!("{} ({count})", label("placement")))
                .id_salt((node, "placement"))
                .show(ui, |ui| {
                    self.placement_properties(ui, node, material.placement);
                    if seam_softness {
                        self.model_seam_softness(ui, node, material.placement);
                    }
                });
            self.workspace.layout.property_sections[1] = Some((
                section.header_response.rect,
                section.body_returned.is_some(),
            ));
        }
    }

    fn material_source_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        source: &MaterialPropertiesSource,
    ) {
        match source {
            MaterialPropertiesSource::Photo(photo) => {
                self.layer_photo_properties(ui, node, LayerPhotoKind::Material, photo)
            }
            MaterialPropertiesSource::Set(maps) => {
                let name = self.layer_source_name(node).unwrap_or_else(|| {
                    maps.albedo
                        .as_ref()
                        .map(|source| self.source_filename(source))
                        .unwrap_or_else(|| label(source.label()))
                });
                let mut args = FluentArgs::new();
                args.set("filename", name);
                let title = format!(
                    "{} · {}",
                    labels::format("material-source-file", Some(&args)),
                    label("layer-photo-replace")
                );
                let max_width =
                    (ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x)
                        .max(1.);
                let title_run = egui::WidgetText::from(&title).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Truncate),
                    max_width,
                    egui::TextStyle::Button,
                );
                let section = egui::CollapsingHeader::new(title_run)
                    .id_salt((node, "source"))
                    .show(ui, |ui| self.material_map_properties(ui, node, maps));
                self.workspace.layout.property_sections[4] = Some((
                    section.header_response.on_hover_text(title).rect,
                    section.body_returned.is_some(),
                ));
            }
            _ => {
                let section = egui::CollapsingHeader::new(label(source.label()))
                    .id_salt((node, "source"))
                    .show(ui, |ui| match source {
                        MaterialPropertiesSource::Solid(values) => {
                            self.solid_properties(ui, node, *values)
                        }
                        MaterialPropertiesSource::Noise(values) => {
                            self.noise_properties(ui, node, *values)
                        }
                        MaterialPropertiesSource::Liquid(values) => {
                            self.liquid_properties(ui, node, *values)
                        }
                        _ => {}
                    });
                self.workspace.layout.property_sections[4] = Some((
                    section.header_response.rect,
                    section.body_returned.is_some(),
                ));
            }
        }
    }

    fn blend_properties(&mut self, ui: &mut egui::Ui, node: NodeId, material: &MaterialLayer) {
        theme::separator(ui);
        ui.strong(label("blend"));
        let picker = blend_picker(ui, Some((node, material.blend)));
        #[cfg(any(test, feature = "harness"))]
        {
            self.workspace.layout.blend_mode = Some(picker.response.rect);
        }
        #[cfg(any(test, feature = "harness"))]
        {
            self.workspace.layout.blend_mode_ids[6] = Some(picker.response.id);
        }
        if let Some(request) = picker.inner {
            self.action(UiAction::Request(request));
        }
        let liquid = matches!(material.source, MaterialPropertiesSource::Liquid(_));
        if !liquid {
            self.height_blend_controls(ui, node, material);
        }
        let section = egui::CollapsingHeader::new(egui::RichText::new(label("blend-more")).small())
            .id_salt((node, "blend-more"))
            .show(ui, |ui| {
                if !liquid {
                    self.layer_slider(
                        ui,
                        ParameterAddress {
                            node,
                            parameter: ParameterId::HeightScale,
                        },
                        "material-height-scale",
                        material.height_scale,
                        0.0..=4.0,
                    );
                    if material.height_blend {
                        let address = ParameterAddress {
                            node,
                            parameter: ParameterId::PreserveDetails,
                        };
                        let mut value = material.preserve_details;
                        let response = ui
                            .horizontal(|ui| {
                                ui.label(label("mix-preserve-details"));
                                rows::numeric(
                                    ui,
                                    egui::DragValue::new(&mut value)
                                        .range(0.0..=1.0)
                                        .speed(0.01),
                                )
                            })
                            .inner;
                        self.apply_parameter_responses(
                            ui,
                            address,
                            ParameterValue::Float(value),
                            &[response],
                        );
                    }
                }
                self.blend_eye(ui, node);
            });
        self.workspace.layout.property_sections[3] = Some((
            section.header_response.rect,
            section.body_returned.is_some(),
        ));
    }

    fn height_blend_controls(&mut self, ui: &mut egui::Ui, node: NodeId, material: &MaterialLayer) {
        let height_blend = ui
            .horizontal(|ui| {
                let text = label("material-height-blend");
                let invert_text = label("material-height-invert");
                let invert_width = ui
                    .painter()
                    .layout_no_wrap(
                        invert_text.clone(),
                        egui::TextStyle::Button.resolve(ui.style()),
                        ui.visuals().text_color(),
                    )
                    .size()
                    .x
                    + 2. * ui.spacing().button_padding.x;
                let label_width =
                    (ui.available_width() - 34. - invert_width - 2. * ui.spacing().item_spacing.x)
                        .max(1.);
                ui.add_sized([label_width, 20.], egui::Label::new(&text).truncate())
                    .on_hover_text(&text);
                let blend = layer_switch(ui, &text, material.height_blend);
                let invert = ui
                    .add_enabled(
                        material.height_blend,
                        egui::Button::selectable(material.cover_from_above, invert_text),
                    )
                    .on_hover_text(label("material-height-invert-tip"));
                #[cfg(test)]
                {
                    self.workspace.layout.height_invert = Some(invert.rect);
                }
                if invert.clicked() {
                    self.action(UiAction::Change {
                        address: ParameterAddress {
                            node,
                            parameter: ParameterId::CoverFromAbove,
                        },
                        value: ParameterValue::Bool(!material.cover_from_above),
                    });
                }
                blend
            })
            .inner;
        #[cfg(test)]
        {
            self.workspace.layout.height_blend = Some(height_blend.rect);
        }
        if height_blend.clicked() {
            self.action(UiAction::Change {
                address: ParameterAddress {
                    node,
                    parameter: ParameterId::HeightBlend,
                },
                value: ParameterValue::Bool(!material.height_blend),
            });
        }
        if material.height_blend {
            for (parameter, key, value, range) in [
                (
                    ParameterId::HeightOffset,
                    "material-height-offset",
                    material.offset,
                    -1.0..=1.0,
                ),
                (
                    ParameterId::HeightSoftness,
                    "material-height-softness",
                    material.softness,
                    0.0..=1.0,
                ),
                (
                    ParameterId::HeightWrap,
                    "mix-wrap",
                    material.wrap,
                    0.0..=1.0,
                ),
            ] {
                self.layer_slider(ui, ParameterAddress { node, parameter }, key, value, range);
            }
            let preserve = material.preserve_details > 0.0;
            let response = layer_toggle_row(ui, "mix-preserve-details", preserve);
            #[cfg(test)]
            {
                self.workspace.layout.preserve_details = Some(response.rect);
            }
            if response.clicked() {
                self.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::PreserveDetails,
                    },
                    value: ParameterValue::Float(if preserve { 0.0 } else { 1.0 }),
                });
            }
            self.layer_slider(
                ui,
                ParameterAddress {
                    node,
                    parameter: ParameterId::BlurUnderlying,
                },
                "material-blur-underlying",
                material.blur_underlying,
                0.0..=128.0,
            );
        }
    }

    fn blend_eye(&mut self, ui: &mut egui::Ui, node: NodeId) {
        // The diagnostic eye: the viewport shows this layer's blend weight (white
        // where the layer covers) until it is switched off again.
        let showing = self.blend_view == Some(node);
        ui.horizontal(|ui| {
            let text = label("mix-show-blend");
            let eye = studio::small_button(ui, Icon::Eye, &text, showing)
                .on_hover_text(label("mix-show-blend-tip"));
            ui.add(egui::Label::new(&text).truncate())
                .on_hover_text(&text);
            #[cfg(test)]
            {
                self.workspace.layout.blend_eye = Some(eye.rect);
            }
            if eye.clicked() {
                self.blend_view = (!showing).then_some(node);
            }
        });
    }

    fn channel_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        material: &MaterialLayer,
        base: bool,
    ) {
        let channels = material.channels;
        let opacity = matches!(&material.source, MaterialPropertiesSource::Set(maps) if maps.opacity.is_some());
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerChannels,
        };
        let section =
            egui::CollapsingHeader::new(format!(
                "{} ({}/{})",
                label("layer-channels"),
                channels.enabled.iter().filter(|&&enabled| enabled).count()
                    + usize::from(opacity && channels.opacity_enabled),
                channels.enabled.len() + usize::from(opacity),
            ))
            .id_salt("mix-channels")
            .open(ui.data_mut(|d| {
                d.remove_temp::<bool>(egui::Id::unique((node, "open-channel-section")))
            }));
        let section = section.show(ui, |ui| {
            for port in [
                OutputPort::Albedo,
                OutputPort::Metallic,
                OutputPort::Roughness,
                OutputPort::Height,
                OutputPort::Normal,
                OutputPort::Ao,
            ] {
                let i = LayerChannels::CHANNELS
                    .iter()
                    .position(|&channel| channel == port)
                    .unwrap();
                let name = match port {
                    OutputPort::Normal => label("channel-normal"),
                    OutputPort::Ao => label("channel-ao"),
                    _ => material_ui::labels::text(material_ui::map_label(port.map_kind())),
                };
                let id = ui.make_persistent_id((node, i, "channel-row"));
                let mut next = channels;
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    false,
                )
                .show_header(ui, |ui| {
                    let check = studio::small_button(ui, Icon::Eye, &name, next.enabled[i]);
                    #[cfg(test)]
                    {
                        self.workspace.layout.channel_enable[i] = Some(check.rect);
                    }
                    if check.clicked() {
                        next.enabled[i] = !next.enabled[i];
                        self.action(UiAction::Change {
                            address,
                            value: ParameterValue::LayerChannels(next),
                        });
                    }
                    if port == OutputPort::Height {
                        check.on_hover_text(label("channel-height-tip"));
                    }
                    let gray =
                        |value: f32| egui::Color32::from_gray((value.clamp(0.0, 1.0) * 255.) as u8);
                    let rgb =
                        |[r, g, b]: [f32; 3]| egui::Color32::from(egui::Rgba::from_rgb(r, g, b));
                    let solid = match material.source {
                        MaterialPropertiesSource::Solid(values) => values,
                        _ => SolidValues::default(),
                    };
                    let (swatch, dot) = match port {
                        OutputPort::Albedo => (rgb(solid.albedo), rgb(next.albedo.tint)),
                        OutputPort::Metallic => (gray(solid.metallic), gray(next.metallic[1])),
                        OutputPort::Roughness => (gray(solid.roughness), gray(next.roughness[1])),
                        OutputPort::Height => {
                            (gray(solid.height), gray(next.height_contrast * 0.5))
                        }
                        OutputPort::Normal => (
                            super::neutral_preview(MapKind::Normal),
                            gray(next.normal_strength * 0.5),
                        ),
                        OutputPort::Ao => {
                            (super::neutral_preview(MapKind::Ao), gray(next.ao_strength))
                        }
                        _ => unreachable!("layer channel"),
                    };
                    channel_swatch(ui, swatch);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(8.), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4., dot);
                    // The mix base always covers, so it has no blend modes.
                    if base || port == OutputPort::Ao {
                        ui.add(egui::Label::new(name).truncate());
                        return;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let salt = (node, i, "channel-mode");
                        let width = Some(92.);
                        let (response, change) = match port {
                            OutputPort::Albedo => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    material.blend,
                                    &LayerBlend::ALL,
                                    colour_keys,
                                    width,
                                );
                                (
                                    response,
                                    picked.map(|blend| UiAction::Change {
                                        address: ParameterAddress {
                                            node,
                                            parameter: ParameterId::LayerBlend,
                                        },
                                        value: ParameterValue::LayerBlend(blend),
                                    }),
                                )
                            }
                            OutputPort::Height => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    channels.height_mode,
                                    &HeightBlendMode::ALL,
                                    height_keys,
                                    width,
                                );
                                let value = picked.map(|height_mode| LayerChannels {
                                    height_mode,
                                    ..channels
                                });
                                (response, value.map(|v| (address, v)).map(change))
                            }
                            OutputPort::Normal => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    channels.normal_mode,
                                    &NormalBlendMode::ALL,
                                    normal_keys,
                                    width,
                                );
                                let value = picked.map(|normal_mode| LayerChannels {
                                    normal_mode,
                                    ..channels
                                });
                                (response, value.map(|v| (address, v)).map(change))
                            }
                            _ => {
                                let (response, picked) = mode_combo(
                                    ui,
                                    salt,
                                    channels.surface_mode,
                                    &SurfaceBlendMode::ALL,
                                    surface_keys,
                                    width,
                                );
                                let response =
                                    response.on_hover_text(label("blend-surface-shared"));
                                let value = picked.map(|surface_mode| LayerChannels {
                                    surface_mode,
                                    ..channels
                                });
                                (response, value.map(|v| (address, v)).map(change))
                            }
                        };
                        let response = response.on_hover_text(label("blend-channel-mode"));
                        #[cfg(any(test, feature = "harness"))]
                        {
                            self.workspace.layout.channel_modes[i] = Some(response.rect);
                        }
                        #[cfg(any(test, feature = "harness"))]
                        {
                            self.workspace.layout.blend_mode_ids[i] = Some(response.id);
                        }
                        #[cfg(not(any(test, feature = "harness")))]
                        let _ = response;
                        if let Some(action) = change {
                            self.action(action);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(name).truncate());
                        });
                    });
                })
                .body(|ui| {
                    ui.add_enabled_ui(next.enabled[i], |ui| {
                        // Each response carries the full typed value so the standard
                        // parameter gesture commits all intermediate slider changes once.
                        let slider =
                            |ui: &mut egui::Ui,
                             key: &str,
                             value: &mut f32,
                             range: std::ops::RangeInclusive<f32>| {
                                let mut responses = Vec::new();
                                ui.push_id(key, |ui| {
                                    rows::float_range(
                                        ui,
                                        &label(key),
                                        value,
                                        range.clone(),
                                        range,
                                        &mut responses,
                                    )
                                });
                                responses
                            };
                        let mut fields = Vec::new();
                        match port {
                            OutputPort::Albedo => {
                                let a = &mut next.albedo;
                                let tint = ui
                                    .horizontal(|ui| {
                                        ui.label(label("channel-tint"));
                                        ui.push_id((node, "albedo-tint"), |ui| {
                                            super::color_picker::swatch(ui, &mut a.tint)
                                        })
                                        .inner
                                    })
                                    .inner;
                                let tint_value = ParameterValue::LayerChannels(LayerChannels {
                                    albedo: *a,
                                    ..channels
                                });
                                self.apply_picker_response(ui, address, tint_value, tint);
                                fields.push(slider(
                                    ui,
                                    "channel-brightness",
                                    &mut a.brightness,
                                    -1.0..=1.0,
                                ));
                                fields.push(slider(
                                    ui,
                                    "channel-contrast",
                                    &mut a.contrast,
                                    0.0..=2.0,
                                ));
                                fields.push(slider(
                                    ui,
                                    "channel-saturation",
                                    &mut a.saturation,
                                    0.0..=2.0,
                                ));
                                fields.push(slider(ui, "channel-hue", &mut a.hue, -180.0..=180.0));
                            }
                            OutputPort::Height => fields.push(slider(
                                ui,
                                "channel-contrast",
                                &mut next.height_contrast,
                                0.0..=2.0,
                            )),
                            OutputPort::Roughness | OutputPort::Metallic => {
                                let [lo, hi] = if port == OutputPort::Roughness {
                                    &mut next.roughness
                                } else {
                                    &mut next.metallic
                                };
                                fields.push(slider(ui, "channel-min", lo, 0.0..=*hi));
                                fields.push(slider(ui, "channel-max", hi, *lo..=1.0));
                                if port == OutputPort::Roughness {
                                    fields.push(vec![ui.checkbox(
                                        &mut next.invert_roughness,
                                        label("channel-invert"),
                                    )]);
                                }
                            }
                            OutputPort::Normal => fields.push(slider(
                                ui,
                                "channel-strength",
                                &mut next.normal_strength,
                                0.0..=2.0,
                            )),
                            OutputPort::Ao => fields.push(slider(
                                ui,
                                "channel-strength",
                                &mut next.ao_strength,
                                0.0..=1.0,
                            )),
                            _ => unreachable!("layer channel"),
                        }
                        for responses in fields {
                            self.apply_parameter_responses(
                                ui,
                                address,
                                ParameterValue::LayerChannels(next),
                                &responses,
                            );
                        }
                    });
                    if ui.small_button(label("channel-reset")).clicked() {
                        next.enabled[i] = true;
                        match port {
                            OutputPort::Albedo => next.albedo = Default::default(),
                            OutputPort::Height => next.height_contrast = 1.,
                            OutputPort::Roughness => {
                                next.roughness = [0., 1.];
                                next.invert_roughness = false;
                            }
                            OutputPort::Metallic => next.metallic = [0., 1.],
                            OutputPort::Normal => next.normal_strength = 1.,
                            OutputPort::Ao => next.ao_strength = 1.,
                            _ => unreachable!("layer channel"),
                        }
                        self.action(UiAction::Change {
                            address,
                            value: ParameterValue::LayerChannels(next),
                        });
                    }
                });
            }
            if opacity {
                ui.horizontal(|ui| {
                    let name = label("opacity");
                    if studio::small_button(ui, Icon::Eye, &name, channels.opacity_enabled)
                        .clicked()
                    {
                        self.action(UiAction::Change {
                            address,
                            value: ParameterValue::LayerChannels(LayerChannels {
                                opacity_enabled: !channels.opacity_enabled,
                                ..channels
                            }),
                        });
                    }
                    channel_swatch(ui, egui::Color32::WHITE);
                    ui.label(name);
                });
            }
        });
        self.workspace.layout.property_sections[0] = Some((
            section.header_response.rect,
            section.body_returned.is_some(),
        ));
    }

    fn placement_properties(&mut self, ui: &mut egui::Ui, node: NodeId, placement: Placement) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        };
        ui.horizontal_wrapped(|ui| {
            for (mode, key) in [
                (PlacementMode::Tiling, "placement-tiling"),
                (PlacementMode::Freeform, "placement-freeform"),
            ] {
                if ui
                    .selectable_label(placement.mode == mode, label(key))
                    .clicked()
                    && placement.mode != mode
                {
                    self.action(UiAction::Change {
                        address,
                        value: ParameterValue::Placement(Placement { mode, ..placement }),
                    });
                }
            }
        });
        placement_fields(ui, placement, |ui, _, next, responses| {
            self.apply_parameter_responses(ui, address, ParameterValue::Placement(next), responses);
        });
        if placement.warns_about_seams() {
            ui.colored_label(ui.visuals().warn_fg_color, label("placement-warning"));
        }
        if ui.button(label("placement-reset")).clicked() {
            self.action(UiAction::Change {
                address,
                value: ParameterValue::Placement(Placement::default()),
            });
        }
    }

    fn material_map_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        maps: &SurfaceMaps<SourceDescriptor>,
    ) {
        if maps.provenance.is_some() {
            self.project_source_properties(ui, node);
        }
        if let Some(opacity) = &maps.opacity {
            let available = self
                .project_source_path(opacity)
                .is_some_and(|p| p.is_file());
            if ui
                .add_enabled(available, egui::Button::new(label("atlas-pick")))
                .on_disabled_hover_text(label("atlas-missing"))
                .clicked()
            {
                self.open_atlas(ui.ctx(), node, maps);
            }
        }
        for (channel, source) in maps.iter() {
            if channel == OutputPort::BlendMask {
                ui.weak(format!(
                    "{} · {}",
                    label("flatten-coverage"),
                    self.source_filename(source)
                ));
                continue;
            }
            let channel_name = if channel == OutputPort::Mask {
                crate::input_locale::labels::text("atlas-opacity")
            } else {
                material_ui::labels::text(material_ui::map_label(channel.map_kind()))
            };
            let filename = self.source_filename(source);
            let mut args = FluentArgs::new();
            args.set("channel", channel_name);
            args.set("filename", filename);
            let text = labels::format("material-map-file", Some(&args));
            ui.push_id(channel.map_kind(), |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let replace = ui.button(label("layer-photo-replace"));
                        #[cfg(test)]
                        self.workspace
                            .layout
                            .replace_material_maps
                            .insert(channel.map_kind(), replace.rect);
                        if replace.clicked() {
                            self.browse_material_map(node, channel);
                        }
                        ui.add_sized(
                            [ui.available_width(), theme::XL],
                            egui::Label::new(&text).truncate().halign(egui::Align::Min),
                        )
                        .on_hover_text(text);
                    });
                });
            });
        }
    }

    /// The source project of a baked set: its name, and "Update" when the
    /// project changed since the bake, or a note when it cannot be found
    /// (the layer keeps working from its cached maps either way).
    fn project_source_properties(&mut self, ui: &mut egui::Ui, node: NodeId) {
        let Some(name) = self.layer_source_name(node) else {
            return;
        };
        let state = self.layer_source_state(node);
        if self
            .layer_provenance(node)
            .is_some_and(|p| p.flattened_from.is_some())
        {
            ui.label(name);
            return;
        }
        let updating =
            self.library.running.as_ref().is_some_and(|(job, _)| {
                job.purpose == crate::library::BakePurpose::Update { node }
            }) || self
                .library
                .queue
                .iter()
                .any(|job| job.purpose == crate::library::BakePurpose::Update { node });
        let mut args = FluentArgs::new();
        args.set("name", name);
        let text = labels::format("library-source-project", Some(&args));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if updating {
                    ui.spinner();
                } else if state == Some(crate::library::SourceState::Changed) {
                    let update = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(label("library-update"))
                                    .color(theme::ON_ACCENT),
                            )
                            .fill(theme::ACCENT),
                        )
                        .on_hover_text(label("library-update-tip"));
                    self.workspace.layout.update_from_project = Some(update.rect);
                    if update.clicked() {
                        self.update_layer_from_project(node);
                    }
                }
                ui.add_sized(
                    [ui.available_width(), theme::XL],
                    egui::Label::new(&text).truncate().halign(egui::Align::Min),
                )
                .on_hover_text(&text);
            });
        });
        if state == Some(crate::library::SourceState::Missing) {
            ui.colored_label(ui.visuals().warn_fg_color, label("library-source-missing"));
        }
    }

    fn noise_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        mut v: texelith_core::NoiseSurface,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::NoiseSurface,
        };
        let mut responses = Vec::new();
        ui.horizontal(|ui| {
            for (kind, key) in mix::NOISES {
                responses.push(ui.selectable_value(&mut v.kind, kind, label(key)));
            }
        });
        rows::uint(
            ui,
            &label("mask-noise-scale"),
            &mut v.scale,
            1..=64,
            &mut responses,
        );
        rows::uint(
            ui,
            &label("mask-octaves"),
            &mut v.octaves,
            1..=8,
            &mut responses,
        );
        ui.horizontal(|ui| {
            ui.label(label("mask-seed"));
            responses.push(rows::numeric(ui, egui::DragValue::new(&mut v.seed)));
            if ui.small_button(label("mask-new-seed")).clicked() {
                v.seed = v.seed.wrapping_mul(1664525).wrapping_add(1013904223);
                self.action(UiAction::Change {
                    address,
                    value: ParameterValue::Noise(v),
                });
            }
        });
        for (key, value, max) in [
            ("channel-contrast", &mut v.contrast, 2.),
            ("noise-height-amount", &mut v.height_amount, 1.),
            ("noise-roughness-a", &mut v.roughness_a, 1.),
            ("noise-roughness-b", &mut v.roughness_b, 1.),
            ("noise-metallic-a", &mut v.metallic_a, 1.),
            ("noise-metallic-b", &mut v.metallic_b, 1.),
        ] {
            rows::float(ui, &label(key), value, 0.0..=max, &mut responses);
        }
        self.apply_parameter_responses(ui, address, ParameterValue::Noise(v), &responses);
        for (key, end) in [("noise-colour-a", false), ("noise-colour-b", true)] {
            let response = ui
                .horizontal(|ui| {
                    ui.label(label(key));
                    ui.push_id((node, key), |ui| {
                        super::color_picker::swatch(
                            ui,
                            if end {
                                &mut v.colour_b
                            } else {
                                &mut v.colour_a
                            },
                        )
                    })
                    .inner
                })
                .inner;
            self.apply_picker_response(ui, address, ParameterValue::Noise(v), response);
        }
    }

    fn liquid_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        mut v: texelith_core::LiquidSurface,
    ) {
        let address = ParameterAddress {
            node,
            parameter: ParameterId::LiquidSurface,
        };
        let tint = ui
            .horizontal(|ui| {
                ui.label(label("channel-tint"));
                ui.push_id((node, "liquid-tint"), |ui| {
                    super::color_picker::swatch(ui, &mut v.colour)
                })
                .inner
            })
            .inner;
        self.apply_picker_response(ui, address, ParameterValue::Liquid(v), tint);
        let mut responses = Vec::new();
        for (key, value, max) in [
            ("liquid-level", &mut v.level, 1.),
            ("liquid-edge-softness", &mut v.edge_softness, 0.2),
            ("liquid-depth-darkening", &mut v.depth_darkening, 1.),
            ("material-solid-roughness", &mut v.roughness, 1.),
        ] {
            rows::float(ui, &label(key), value, 0.0..=max, &mut responses);
        }
        self.apply_parameter_responses(ui, address, ParameterValue::Liquid(v), &responses);
    }

    fn solid_properties(&mut self, ui: &mut egui::Ui, node: NodeId, values: SolidValues) {
        let base = self
            .session
            .layer_document()
            .and_then(|doc| doc.base_solid())
            .is_some_and(|(id, _)| id == node);
        let mut color = values.albedo;
        let address = |parameter| ParameterAddress { node, parameter };
        ui.push_id((node, "solid-color"), |ui| {
            ui.horizontal(|ui| {
                ui.label(label("paint-color"));
                super::color_picker::swatch(ui, &mut color);
            });
        });
        if base && color != values.albedo {
            self.action(UiAction::Request(CommandRequest::SetBaseSolid {
                values: SolidValues {
                    albedo: color,
                    ..values
                },
                gesture: None,
            }));
        } else if color != values.albedo {
            self.action(UiAction::Change {
                address: address(ParameterId::SolidAlbedo),
                value: ParameterValue::Color(color),
            });
        }
        for (parameter, key, value) in [
            (
                ParameterId::SolidRoughness,
                "material-solid-roughness",
                values.roughness,
            ),
            (
                ParameterId::SolidMetallic,
                "material-solid-metallic",
                values.metallic,
            ),
            (
                ParameterId::SolidHeight,
                "material-solid-height",
                values.height,
            ),
        ] {
            if base {
                let mut next = values;
                let field = match parameter {
                    ParameterId::SolidRoughness => &mut next.roughness,
                    ParameterId::SolidMetallic => &mut next.metallic,
                    _ => &mut next.height,
                };
                let mut responses = Vec::new();
                ui.push_id(key, |ui| {
                    rows::float(ui, &label(key), field, 0.0..=1.0, &mut responses)
                });
                self.apply_parameter_responses(
                    ui,
                    address(ParameterId::BaseSolid),
                    ParameterValue::Solid(next),
                    &responses,
                );
            } else {
                self.layer_slider(ui, address(parameter), key, value, 0.0..=1.0);
            }
        }
    }

    fn source_filename(&self, image: &SourceDescriptor) -> String {
        self.project_source_path(image)
            .and_then(std::path::Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| label("layer-photo-unknown"))
    }

    fn layer_photo_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        kind: LayerPhotoKind,
        image: &SourceDescriptor,
    ) {
        theme::separator(ui);
        let filename = self.source_filename(image);
        let mut args = FluentArgs::new();
        args.set("filename", filename);
        let image_label = labels::format(
            match kind {
                LayerPhotoKind::Decal => "decal-image",
                LayerPhotoKind::Material => "material-source-file",
            },
            Some(&args),
        );
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let response = ui.button(label("layer-photo-replace"));
                #[cfg(test)]
                {
                    self.workspace.layout.replace_layer_photo = Some(response.rect);
                }
                if response.clicked() {
                    self.browse_layer_photo(kind, Some(node));
                }
                ui.add_sized(
                    [ui.available_width(), theme::XL],
                    egui::Label::new(&image_label)
                        .truncate()
                        .halign(egui::Align::Min),
                )
                .on_hover_text(image_label);
            });
        });
    }

    fn layer_row(
        &mut self,
        ui: &mut egui::Ui,
        layer: Option<(LayerPosition<'_>, &LayerRow)>,
        base_visible: bool,
        mix: bool,
        mask: Option<bool>,
    ) -> egui::Response {
        let position = layer.map(|(position, _)| position);
        let node = position.map(|position| position.entry().node);
        let group = position.and_then(LayerPosition::children);
        let clipped = position.is_some_and(|position| position.entry().clipped);
        let (name, visible, opacity, icon) = layer.map_or_else(
            || {
                let name = if self
                    .session
                    .layer_document()
                    .and_then(|doc| doc.base_solid())
                    .is_some()
                {
                    label("mix-base-solid")
                } else {
                    let photo = self.session.layer_document().and_then(|doc| {
                        doc.base
                            .graph
                            .iter()
                            .find_map(|node| node.params.color_source())
                    });
                    photo.map_or_else(
                        || label("mix-base-name"),
                        |source| {
                            let mut args = FluentArgs::new();
                            args.set("filename", self.source_filename(source));
                            labels::format("base-photo", Some(&args))
                        },
                    )
                };
                (name, base_visible, 1., None)
            },
            |(position, data)| {
                let (key, ordinal, opacity, visible, icon) = data.metadata();
                let name = self.display_layer_name(position.entry().node, ordinal, key);
                (name, visible, opacity, icon)
            },
        );
        let source_state = node
            .filter(|_| mix)
            .and_then(|node| self.layer_source_state(node))
            .filter(|state| *state != crate::library::SourceState::Current);
        let channels = layer.and_then(|(_, data)| match data {
            LayerRow::Paint(paint) => Some(paint.painted_channels),
            _ => None,
        });
        let badge = layer.and_then(|(_, data)| blend_badge(data));
        let selected = node.map_or_else(
            || self.session.view_state().selected_layer.is_none(),
            |node| self.workspace.layer_tree.selected.contains(&node),
        );
        // While this layer's mask is open, the mask thumbnail carries the
        // highlight instead of the row, showing which of the two is edited.
        let mask_open = node.is_some() && self.workspace.mix.mask_view == node;
        let mut frame = egui::Frame::group(ui.style()).inner_margin(theme::XS);
        if selected && !mask_open {
            frame.fill = theme::HOVER;
        }
        let row = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::XS;
                let clip = position.map(|position| {
                    let hint = self.clip_disabled(position);
                    let response = ui
                        .add_enabled_ui(hint.is_none(), |ui| {
                            ui.allocate_exact_size(
                                egui::Vec2::splat(theme::MD),
                                egui::Sense::click(),
                            )
                            .1
                        })
                        .inner;
                    let indent = theme::MD * position.level.depth as f32
                        + if clipped { theme::XS } else { 0. };
                    if indent > 0. {
                        ui.add_space(indent);
                    }
                    (response, hint)
                });
                if let Some(children) = group {
                    self.group_disclosure(ui, children);
                }
                let eye = studio::small_button(ui, Icon::Eye, &label("visible"), visible);
                #[cfg(test)]
                self.workspace.layout.layer_eyes.insert(node, eye.rect);
                if eye.clicked() {
                    if let Some(node) = node {
                        self.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::LayerVisible,
                            },
                            value: ParameterValue::Bool(!visible),
                        });
                    } else if let Some(s) = self.session.snapshot() {
                        self.action(UiAction::Request(CommandRequest::SetVisible {
                            map: self.map_under_mask(s.graph.selected_output_ref()),
                            visible: !visible,
                        }));
                    }
                }
                if group.is_some() {
                    let (rect, _) = ui
                        .allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover());
                    studio::paint_icon(ui, Icon::Folder, rect.center(), theme::ICON, theme::TEXT);
                } else if mix {
                    mix_thumbnail(ui, layer.map(|(_, data)| data));
                } else if node.is_some() {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(20.), egui::Sense::hover());
                    for y in 0..4 {
                        for x in 0..4 {
                            let pos = rect.min + egui::vec2(x as f32, y as f32) * 5.;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(pos, egui::Vec2::splat(5.)),
                                0.,
                                egui::Color32::from_gray(if (x + y) % 2 == 0 { 100 } else { 170 }),
                            );
                        }
                    }
                }
                if !mix
                    && group.is_none()
                    && let Some(icon) = icon
                {
                    let (rect, _) = ui
                        .allocate_exact_size(egui::Vec2::splat(theme::ICON), egui::Sense::hover());
                    studio::paint_icon(ui, icon, rect.center(), theme::ICON, theme::TEXT);
                }
                let (grip, more_left, mask_rect, name_rect) = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let grip = node.map(|_| {
                            ui.allocate_exact_size(
                                egui::Vec2::splat(theme::ICON),
                                egui::Sense::hover(),
                            )
                            .0
                        });
                        let more_left = position
                            .map(|position| self.layer_more_menu(ui, position, mask).rect.left());
                        let mask_rect =
                            mask.map(|has_mask| mix_mask_thumbnail(ui, mask_open, has_mask));
                        if !mix {
                            ui.weak(format!("{:.0}%", opacity * 100.));
                        }
                        let name_rect = ui
                            .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if clipped {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(theme::MD),
                                        egui::Sense::hover(),
                                    );
                                    paint_clip_arrow(ui, rect, theme::ACCENT);
                                    #[cfg(test)]
                                    if let Some(node) = node {
                                        self.workspace.layout.layer_clip_marks.insert(node);
                                    }
                                }
                                if let Some(state) = source_state {
                                    source_dot(ui, state);
                                }
                                let badge = badge.as_ref().map(|(short, tip)| {
                                    (blend_badge_label(ui, short), tip.clone())
                                });
                                let name = if let Some(channels) = channels.filter(|_| !mix) {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.;
                                        let name = ui.add(egui::Label::new(&name).truncate()).rect;
                                        channel_dots(ui, channels);
                                        name
                                    })
                                    .inner
                                } else {
                                    ui.add(egui::Label::new(&name).truncate()).rect
                                };
                                (name, badge)
                            })
                            .inner;
                        (grip, more_left, mask_rect, name_rect)
                    })
                    .inner;
                let (name_rect, badge) = name_rect;
                RowParts {
                    eye_right: eye.rect.right(),
                    grip,
                    more_left,
                    mask: mask_rect,
                    name: name_rect,
                    clip,
                    badge,
                }
            })
            .inner
        });
        if selected && !mask_open {
            let rect = row.response.rect.shrink(1.);
            ui.painter().vline(
                rect.left() + 1.,
                rect.y_range().shrink(2.),
                egui::Stroke::new(2., theme::ACCENT),
            );
        }
        if let Some(tag) = position.and_then(|p| p.entry().tag) {
            let rect = row.response.rect.shrink(1.);
            ui.painter().vline(
                rect.left() + 1.,
                rect.y_range().shrink(2.),
                egui::Stroke::new(3., theme::layer_tag_colour(tag)),
            );
        }
        let mut select_rect = row.response.rect;
        select_rect.min.x = row.inner.eye_right;
        if let Some(more_left) = row.inner.more_left {
            select_rect.max.x = more_left;
        }
        let mut response = ui.interact(
            select_rect,
            ui.scope_id().with(("layer-row", node)),
            egui::Sense::click(),
        );
        if let Some((rect, tip)) = &row.inner.badge {
            #[cfg(any(test, feature = "harness"))]
            if let Some(node) = node {
                self.workspace.layout.blend_badges.insert(node, *rect);
            }
            if ui.rect_contains_pointer(*rect) {
                response = response.on_hover_text(tip);
            }
        }
        if let (Some(position), Some((button, hint))) = (position, row.inner.clip) {
            self.clip_button(ui, position, button, hint, row.response.contains_pointer());
        }
        // Created after the row, so it takes the click where the two overlap.
        if let (Some(node), Some(rect), Some(has_mask)) = (node, row.inner.mask, mask) {
            let action = label(if has_mask {
                "mix-mask-edit"
            } else {
                "mix-mask-add"
            });
            let thumb = ui
                .interact(
                    rect,
                    ui.scope_id().with(("mask-thumb", node)),
                    egui::Sense::click(),
                )
                .on_hover_text(&action)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            thumb.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, mask_open, &action)
            });
            if thumb.clicked() {
                if has_mask {
                    self.open_mask_view(node);
                } else {
                    self.add_mask_and_open(node);
                }
            }
            if let Some(position) = position {
                if thumb.secondary_clicked() {
                    self.select_for_menu(position);
                }
                thumb.context_menu(|ui| self.layer_menu_items(ui, position, mask));
            }
            #[cfg(any(test, feature = "harness"))]
            self.workspace.layout.mask_thumbs.insert(node, rect);
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected && !mask_open, &name)
        });
        if response.has_focus() {
            ui.painter().rect_stroke(
                row.response.rect,
                theme::RADIUS,
                egui::Stroke::new(1., theme::TEXT),
                egui::StrokeKind::Inside,
            );
        }
        if response.double_clicked()
            && let Some(node) = node
            && response
                .interact_pointer_pos()
                .is_some_and(|pos| row.inner.name.contains(pos))
        {
            self.begin_layer_rename(node);
        } else if response.clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            if let Some(position) = position {
                self.select_layer_row(position, modifiers);
                // Clicking the layer itself leaves its mask for its properties.
                if mask_open
                    && !(modifiers.shift || modifiers.ctrl || modifiers.command)
                    && self.session.view_state().selected_layer == node
                {
                    self.workspace.mix.mask_view = None;
                    self.workspace.mix.mask_item = None;
                }
            } else {
                self.select_single_layer(None);
            }
        }
        if response.secondary_clicked() {
            if let Some(position) = position {
                self.select_for_menu(position);
            } else {
                self.select_single_layer(None);
            }
        }
        if let Some(position) = position {
            response.context_menu(|ui| self.layer_menu_items(ui, position, mask));
        } else {
            response.context_menu(|ui| self.base_row_menu(ui, visible));
        }
        if let Some(channels) = channels {
            response.on_hover_text(channel_tooltip(channels));
        } else if let Some((_, LayerRow::Material(material))) = layer {
            response.on_hover_text(label(material.source.label()));
        }
        if let (Some(node), Some(rect)) = (node, row.inner.grip) {
            let grip = ui.interact(
                rect,
                ui.scope_id().with(("layer-grip", node)),
                egui::Sense::drag(),
            );
            grip.dnd_set_drag_payload(LayerDrag {
                node,
                document_revision: self.session.document_revision(),
            });
            if row.response.contains_pointer() || grip.dragged() {
                for y in [-4., 0., 4.] {
                    let center = rect.center() + egui::vec2(0., y);
                    ui.painter().hline(
                        center.x - theme::XS..=center.x + theme::XS,
                        center.y,
                        egui::Stroke::new(theme::ICON_STROKE, theme::SECONDARY),
                    );
                }
            }
            grip.on_hover_text(label("drag-layer"));
            #[cfg(test)]
            self.workspace.layout.layer_grips.insert(node, rect);
        }
        #[cfg(any(test, feature = "harness"))]
        self.workspace
            .layout
            .layer_rows
            .insert(node, row.response.rect);
        row.response
    }

    fn group_disclosure(&mut self, ui: &mut egui::Ui, children: LayerLevel<'_>) {
        let node = children.parent.expect("group children have a parent");
        let expanded = !self.workspace.layer_tree.collapsed.contains(&node);
        let action = label(if expanded {
            "collapse-group"
        } else {
            "expand-group"
        });
        let (rect, response) =
            ui.allocate_exact_size(egui::Vec2::splat(theme::MD), egui::Sense::click());
        let response = response.on_hover_text(&action);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &action));
        let points = if expanded {
            [
                egui::vec2(-4., -2.),
                egui::vec2(4., -2.),
                egui::vec2(0., 3.),
            ]
        } else {
            [
                egui::vec2(-2., -4.),
                egui::vec2(-2., 4.),
                egui::vec2(3., 0.),
            ]
        };
        ui.painter().add(egui::Shape::convex_polygon(
            points
                .into_iter()
                .map(|offset| rect.center() + offset)
                .collect(),
            ui.style().interact(&response).fg_stroke.color,
            egui::Stroke::NONE,
        ));
        #[cfg(test)]
        self.workspace.layout.layer_disclosures.insert(node, rect);
        if response.clicked() && expanded {
            self.workspace.layer_tree.collapsed.insert(node);
            if self
                .session
                .view_state()
                .selected_layer
                .is_some_and(|id| children.find(id).is_some())
            {
                self.select_single_layer(Some(node));
            }
        } else if response.clicked() {
            self.workspace.layer_tree.collapsed.remove(&node);
        }
    }

    fn clip_button(
        &mut self,
        ui: &egui::Ui,
        position: LayerPosition<'_>,
        button: egui::Response,
        hint: Option<&'static str>,
        row_hovered: bool,
    ) {
        let entry = position.entry();
        let action = label(clip_label(entry.clipped));
        button.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::CheckBox,
                button.enabled(),
                entry.clipped,
                &action,
            )
        });
        if row_hovered || entry.clipped || button.has_focus() {
            let color = if entry.clipped {
                theme::ACCENT
            } else {
                ui.style().interact(&button).fg_stroke.color
            };
            paint_clip_arrow(ui, button.rect, color);
        }
        #[cfg(test)]
        self.workspace
            .layout
            .layer_clips
            .insert(entry.node, (button.rect, button.enabled()));
        if let Some(hint) = hint {
            button.on_disabled_hover_text(label(hint));
        } else if button.on_hover_text(action).clicked() {
            self.toggle_clip(position);
        }
    }
}

fn clip_label(clipped: bool) -> &'static str {
    if clipped {
        "unclip-layer"
    } else {
        "clip-to-below"
    }
}

fn paint_clip_arrow(ui: &egui::Ui, rect: egui::Rect, color: egui::Color32) {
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

fn layer_menu_button(ui: &mut egui::Ui, key: &str, disabled: Option<&str>) -> bool {
    let button = ui.add_enabled(disabled.is_none(), egui::Button::new(label(key)));
    if let Some(disabled) = disabled {
        button.on_disabled_hover_text(label(disabled));
        false
    } else {
        button.clicked()
    }
}

/// The target index is measured after the source has been removed.
fn layer_move(
    source: LayerPosition<'_>,
    target: LayerLevel<'_>,
    index: usize,
) -> Result<CommandRequest, &'static str> {
    let entry = source.entry();
    let same_level = source.level.parent == target.parent;
    if target.depth + entry.group_depth() > MAX_GROUP_DEPTH
        || target.parent.is_some_and(|parent| {
            parent == entry.node
                || source
                    .children()
                    .is_some_and(|children| children.find(parent).is_some())
        })
    {
        return Err("group-layer-depth");
    }
    if (index == 0 && entry.clipped)
        || (source.removal_breaks_clip() && (!same_level || index != 0))
    {
        return Err("layer-would-break-clip");
    }
    let node = entry.node;
    if same_level {
        if index == source.index {
            return Err("layer-move-boundary");
        }
        Ok(CommandRequest::MoveLayer { node, index })
    } else {
        Ok(CommandRequest::MoveLayerTo(LayerMoveTarget::Parent {
            node,
            index,
            parent: target.parent,
        }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DropPlacement {
    Above,
    Below,
    Into,
}

fn drop_on_layer(
    source: LayerPosition<'_>,
    target: LayerPosition<'_>,
    rect: egui::Rect,
    y: f32,
) -> Option<(DropPlacement, CommandRequest)> {
    if source.entry().node == target.entry().node {
        return None;
    }
    let edge = theme::SM.min(rect.height() / 3.);
    let same_level = source.level.parent == target.level.parent;
    let (placement, level, index) = if y < rect.top() + edge {
        (DropPlacement::Above, target.level, target.index + 1)
    } else if y > rect.bottom() - edge {
        (DropPlacement::Below, target.level, target.index)
    } else if let Some(children) = target.children() {
        (DropPlacement::Into, children, children.entries.len())
    } else if same_level {
        // A center drop on a regular sibling keeps the original reorder behavior.
        let placement = if source.index < target.index {
            DropPlacement::Above
        } else {
            DropPlacement::Below
        };
        return layer_move(source, target.level, target.index)
            .ok()
            .map(|request| (placement, request));
    } else {
        (DropPlacement::Below, target.level, target.index)
    };
    let index = index - usize::from(source.level.parent == level.parent && source.index < index);
    let request = layer_move(source, level, index).ok()?;
    let request = if placement == DropPlacement::Into {
        CommandRequest::MoveLayerTo(LayerMoveTarget::Parent {
            node: source.entry().node,
            index,
            parent: level.parent,
        })
    } else {
        request
    };
    Some((placement, request))
}

/// The row dot of a project-linked layer: accent when its source project
/// changed (Update in Properties), red when the source is missing.
fn source_dot(ui: &mut egui::Ui, state: crate::library::SourceState) {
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

fn layer_toggle_row(ui: &mut egui::Ui, key: &str, active: bool) -> egui::Response {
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

fn channel_swatch(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(15.), egui::Sense::hover());
    ui.painter().rect(
        rect,
        2.,
        color,
        egui::Stroke::new(1., ui.visuals().widgets.inactive.bg_stroke.color),
        egui::StrokeKind::Inside,
    );
}

fn layer_switch(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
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

struct LayerDrag {
    node: NodeId,
    document_revision: u64,
}

/// Rects a layer row reports for hit testing after the row is laid out.
struct RowParts {
    eye_right: f32,
    grip: Option<egui::Rect>,
    more_left: Option<f32>,
    mask: Option<egui::Rect>,
    name: egui::Rect,
    clip: Option<(egui::Response, Option<&'static str>)>,
    /// The blend badge and its tooltip, shown by the row's own response.
    badge: Option<(egui::Rect, String)>,
}

/// A small outlined tag naming a non-Normal blend mode.
fn blend_badge_label(ui: &mut egui::Ui, short: &str) -> egui::Rect {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1., theme::ACCENT))
        .corner_radius(3.)
        .inner_margin(egui::Margin::symmetric(3, 0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(short).small().color(theme::ACCENT))
        })
        .response
        .rect
}

const MIX_THUMB: f32 = 36.;

/// Placeholder thumbnail: a solid layer shows its colour, others a kind icon.
/// Real previews arrive with the library thumbnails (F-8b).
fn mix_thumbnail(ui: &mut egui::Ui, data: Option<&LayerRow>) -> egui::Rect {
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
fn mix_mask_thumbnail(ui: &mut egui::Ui, open: bool, has_mask: bool) -> egui::Rect {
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

fn channel_dots(ui: &mut egui::Ui, painted: [bool; 4]) {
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

fn channel_tooltip(painted: [bool; 4]) -> String {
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
