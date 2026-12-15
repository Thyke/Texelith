//! Static registry metadata and frontend-independent command transport values.

use crate::{
    Boundary, Brush, BrushSample, CoreError, EvaluationSnapshot, ExportCapture, ExportPlan,
    ExportPreset, Extent, LayerBlend, MATERIAL_PARAMETER_DESCRIPTORS, MapKind, MaskMode,
    MaterialParameterDescriptor, NodeId, NormalConvention, NormalFilter, ParameterId,
    SeamlessMethod, StrokeId,
};
use serde::{Deserialize, Serialize};

#[path = "view/mod.rs"]
mod view;
pub use view::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommandId {
    #[serde(rename = "layer.add_mask")]
    AddMask,
    #[serde(rename = "layer.remove_mask")]
    RemoveMask,
    #[serde(rename = "layer.set_mask_source")]
    SetMaskSource,
    #[serde(rename = "mask.edit_item")]
    EditMaskItem,
    #[serde(rename = "layer.add_paint")]
    AddPaintLayer,
    #[serde(rename = "layer.add_material")]
    AddMaterialLayer,
    #[serde(rename = "layer.add_material_set")]
    AddMaterialSet,
    #[serde(rename = "layer.insert_group")]
    InsertGroup,
    #[serde(rename = "layer.add_material_solid")]
    AddMaterialSolid,
    #[serde(rename = "layer.add_material_noise")]
    AddMaterialNoise,
    #[serde(rename = "layer.add_material_liquid")]
    AddMaterialLiquid,
    /// Re-bake of a project-linked set: all maps and provenance, one undo step.
    #[serde(rename = "layer.update_material_set")]
    UpdateMaterialSet,
    #[serde(rename = "layer.replace_material_map")]
    ReplaceMaterialMap,
    #[serde(rename = "layer.replace_material_photo")]
    ReplaceMaterialPhoto,
    #[serde(rename = "layer.add_decal")]
    AddDecalLayer,
    #[serde(rename = "layer.replace_decal_image")]
    ReplaceDecalImage,
    #[serde(rename = "layer.remove")]
    RemoveLayer,
    #[serde(rename = "layer.rename")]
    RenameLayer,
    #[serde(rename = "layer.duplicate")]
    DuplicateLayer,
    #[serde(rename = "layer.move")]
    MoveLayer,
    #[serde(rename = "layer.group")]
    GroupLayers,
    #[serde(rename = "layer.ungroup")]
    UngroupLayer,
    #[serde(rename = "layer.set_clip")]
    SetClip,
    #[serde(rename = "layer.set_tag")]
    SetLayerTag,
    #[serde(rename = "layer.select")]
    SelectLayer,
    #[serde(rename = "layer.begin_paint_stroke")]
    BeginPaintStroke,
    #[serde(rename = "material.configure")]
    ConfigureMaterial,
    #[serde(rename = "material.set_intent")]
    SetMaterialIntent,
    #[serde(rename = "view.inspect_seams")]
    InspectSeams,
    #[serde(rename = "document.new_mix")]
    NewMix,
    #[serde(rename = "document.new_model")]
    NewModel,
    #[serde(rename = "document.set_model_binding")]
    SetModelBinding,
    #[serde(rename = "document.send_to_mix")]
    SendToMix,
    #[serde(rename = "material.set_base_solid")]
    SetBaseSolid,
    #[serde(rename = "document.new_from_image")]
    NewFromImage,
    #[serde(rename = "node.set_parameter")]
    SetParameter,
    #[serde(rename = "edit.begin_gesture")]
    BeginGesture,
    #[serde(rename = "edit.commit_gesture")]
    CommitGesture,
    #[serde(rename = "edit.cancel_gesture")]
    CancelGesture,
    #[serde(rename = "mask.begin_stroke")]
    BeginStroke,
    #[serde(rename = "mask.begin_paint_stroke")]
    BeginMaskStroke,
    #[serde(rename = "mask.append_stroke")]
    AppendStroke,
    #[serde(rename = "mask.commit_stroke")]
    CommitStroke,
    #[serde(rename = "mask.cancel_stroke")]
    CancelStroke,
    #[serde(rename = "edit.undo")]
    Undo,
    #[serde(rename = "edit.redo")]
    Redo,
    #[serde(rename = "view.select_output")]
    SelectOutput,
    #[serde(rename = "material.select_map")]
    SelectMap,
    #[serde(rename = "material.set_visible")]
    SetVisible,
    #[serde(rename = "material.set_locked")]
    SetLocked,
    #[serde(rename = "view.set_mode")]
    SetMode,
    #[serde(rename = "view.set_workspace")]
    SetWorkspace,
    #[serde(rename = "view.set_mesh")]
    SetMesh,
    #[serde(rename = "view.set_light")]
    SetLight,
    #[serde(rename = "view.set_tiles")]
    SetTiles,
    #[serde(rename = "view.set_pom")]
    SetPom,
    #[serde(rename = "view.set_displacement")]
    SetDisplacement,
    #[serde(rename = "view.set_setup")]
    SetPreviewSetup,
    #[serde(rename = "view.set_camera")]
    SetCamera,
    #[serde(rename = "view.capture_a")]
    CaptureA,
    #[serde(rename = "view.capture_b")]
    CaptureB,
    #[serde(rename = "view.set_split")]
    SetSplit,
    #[serde(rename = "export.set_settings")]
    SetExportSettings,
    #[serde(rename = "export.request")]
    RequestExport,
    #[serde(rename = "export.cancel")]
    CancelExport,
    #[serde(rename = "export.save_preset")]
    SaveExportPreset,
    #[serde(rename = "batch.start")]
    BatchStart,
    #[serde(rename = "batch.cancel")]
    BatchCancel,
    #[serde(rename = "batch.retry_failed")]
    BatchRetryFailed,
    #[serde(rename = "image.save_png")]
    SavePng,
    #[serde(rename = "project.open")]
    OpenProject,
    #[serde(rename = "project.save")]
    SaveProject,
    #[serde(rename = "project.save_as")]
    SaveProjectAs,
}

impl CommandId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AddPaintLayer => "layer.add_paint",
            Self::AddMask => "layer.add_mask",
            Self::RemoveMask => "layer.remove_mask",
            Self::SetMaskSource => "layer.set_mask_source",
            Self::EditMaskItem => "mask.edit_item",
            Self::AddMaterialLayer => "layer.add_material",
            Self::AddMaterialSet => "layer.add_material_set",
            Self::InsertGroup => "layer.insert_group",
            Self::AddMaterialSolid => "layer.add_material_solid",
            Self::AddMaterialNoise => "layer.add_material_noise",
            Self::AddMaterialLiquid => "layer.add_material_liquid",
            Self::UpdateMaterialSet => "layer.update_material_set",
            Self::ReplaceMaterialMap => "layer.replace_material_map",
            Self::ReplaceMaterialPhoto => "layer.replace_material_photo",
            Self::AddDecalLayer => "layer.add_decal",
            Self::ReplaceDecalImage => "layer.replace_decal_image",
            Self::RemoveLayer => "layer.remove",
            Self::RenameLayer => "layer.rename",
            Self::DuplicateLayer => "layer.duplicate",
            Self::MoveLayer => "layer.move",
            Self::GroupLayers => "layer.group",
            Self::UngroupLayer => "layer.ungroup",
            Self::SetClip => "layer.set_clip",
            Self::SetLayerTag => "layer.set_tag",
            Self::SelectLayer => "layer.select",
            Self::BeginPaintStroke => "layer.begin_paint_stroke",
            Self::ConfigureMaterial => "material.configure",
            Self::SetMaterialIntent => "material.set_intent",
            Self::InspectSeams => "view.inspect_seams",
            Self::NewMix => "document.new_mix",
            Self::NewModel => "document.new_model",
            Self::SetModelBinding => "document.set_model_binding",
            Self::SendToMix => "document.send_to_mix",
            Self::SetBaseSolid => "material.set_base_solid",
            Self::NewFromImage => "document.new_from_image",
            Self::SetParameter => "node.set_parameter",
            Self::BeginGesture => "edit.begin_gesture",
            Self::CommitGesture => "edit.commit_gesture",
            Self::CancelGesture => "edit.cancel_gesture",
            Self::BeginStroke => "mask.begin_stroke",
            Self::BeginMaskStroke => "mask.begin_paint_stroke",
            Self::AppendStroke => "mask.append_stroke",
            Self::CommitStroke => "mask.commit_stroke",
            Self::CancelStroke => "mask.cancel_stroke",
            Self::Undo => "edit.undo",
            Self::Redo => "edit.redo",
            Self::SelectOutput => "view.select_output",
            Self::SelectMap => "material.select_map",
            Self::SetVisible => "material.set_visible",
            Self::SetLocked => "material.set_locked",
            Self::SetMode => "view.set_mode",
            Self::SetWorkspace => "view.set_workspace",
            Self::SetMesh => "view.set_mesh",
            Self::SetLight => "view.set_light",
            Self::SetTiles => "view.set_tiles",
            Self::SetPom => "view.set_pom",
            Self::SetDisplacement => "view.set_displacement",
            Self::SetPreviewSetup => "view.set_setup",
            Self::SetCamera => "view.set_camera",
            Self::CaptureA => "view.capture_a",
            Self::CaptureB => "view.capture_b",
            Self::SetSplit => "view.set_split",
            Self::SetExportSettings => "export.set_settings",
            Self::RequestExport => "export.request",
            Self::CancelExport => "export.cancel",
            Self::SaveExportPreset => "export.save_preset",
            Self::BatchStart => "batch.start",
            Self::BatchCancel => "batch.cancel",
            Self::BatchRetryFailed => "batch.retry_failed",
            Self::SavePng => "image.save_png",
            Self::OpenProject => "project.open",
            Self::SaveProject => "project.save",
            Self::SaveProjectAs => "project.save_as",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportToken(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureId(pub u64);

/// Uninterpreted frontend token; never resolve it as an OS path inside core.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaqueLocator(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParameterAddress {
    pub node: NodeId,
    pub parameter: ParameterId,
}

/// Item IDs are local to the mask on the addressed layer. A grouped Set is
/// closed by the ordinary CommitGesture or CancelGesture command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaskItemEdit {
    Add {
        id: u64,
        index: usize,
        kind: crate::MaskItemKind,
    },
    Remove {
        id: u64,
    },
    Move {
        id: u64,
        index: usize,
    },
    Enable {
        id: u64,
        enabled: bool,
    },
    Set {
        id: u64,
        kind: crate::MaskItemKind,
        gesture: Option<GestureId>,
    },
    BeginGesture {
        id: u64,
        gesture: GestureId,
    },
    /// Remove every stroke of a Paint component, as one step.
    ClearPaint {
        id: u64,
    },
    /// Replace the whole stack in one step (A-1): generator controls, an
    /// appended generator, or a preset applied to an existing layer. Items
    /// whose ID and private branch are unchanged keep their private nodes.
    Replace {
        stack: Box<crate::MaskStack>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ParameterValue {
    Placement(crate::Placement),
    LayerChannels(crate::LayerChannels),
    Solid(crate::SolidValues),
    Noise(crate::NoiseSurface),
    Liquid(crate::LiquidSurface),
    AtlasRegion(Option<[f32; 4]>),
    Float(f32),
    UInt(u32),
    Bool(bool),
    FloatVector(Vec<f32>),
    Curve(Vec<[f32; 2]>),
    Color([f32; 3]),
    Boundary(Boundary),
    Filter(NormalFilter),
    Convention(NormalConvention),
    MaskMode(MaskMode),
    LayerBlend(LayerBlend),
    SeamlessMethod(SeamlessMethod),
}

impl ParameterValue {
    /// Legacy scalar accessor; typed callers should match the value variant.
    ///
    /// # Panics
    /// Panics for a non-float value.
    pub const fn as_f32(&self) -> f32 {
        match self {
            Self::Float(value) => *value,
            _ => panic!("parameter value is not a float"),
        }
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        match self {
            Self::FloatVector(values) => values.len() * size_of::<f32>(),
            Self::Curve(values) => values.len() * size_of::<[f32; 2]>(),
            _ => 0,
        }
    }
}

/// The tagged ID and payload are inseparable, so mismatched/unknown payloads
/// fail serde routing. Contextual validation belongs to Session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "id", content = "payload", deny_unknown_fields)]
pub enum CommandRequest {
    #[serde(rename = "layer.add_mask")]
    AddMask { node: NodeId },
    #[serde(rename = "layer.remove_mask")]
    RemoveMask { node: NodeId },
    #[serde(rename = "layer.set_mask_source")]
    SetMaskSource {
        node: NodeId,
        source: crate::MaskSource,
    },
    #[serde(rename = "mask.edit_item")]
    EditMaskItem { node: NodeId, edit: MaskItemEdit },
    /// Adds an image mask component, or replaces the image of item `replace`.
    #[serde(rename = "mask.import_image")]
    ImportMaskImage {
        node: NodeId,
        replace: Option<u64>,
        token: ImportToken,
        source: OpaqueLocator,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        library: bool,
    },
    #[serde(rename = "layer.add_paint")]
    AddPaintLayer {},
    #[serde(rename = "layer.add_material")]
    AddMaterialLayer {
        token: ImportToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "layer.add_material_set")]
    AddMaterialSet {
        token: ImportToken,
        files: Box<crate::SurfaceMaps<OpaqueLocator>>,
    },
    #[serde(rename = "layer.insert_group")]
    InsertGroup {
        token: ImportToken,
        group: Box<crate::Layer>,
        assets: Vec<crate::AssetRef>,
        files: std::collections::BTreeMap<crate::AssetId, OpaqueLocator>,
        above: Option<NodeId>,
    },
    #[serde(rename = "layer.add_material_solid")]
    AddMaterialSolid { values: crate::SolidValues },
    #[serde(rename = "mask.load_preset")]
    LoadMaskPreset {
        node: NodeId,
        token: ImportToken,
        mask: Box<crate::MaskStack>,
        files: std::collections::BTreeMap<crate::AssetId, GroupAssetFile>,
    },
    /// Add a material layer (photo, set, solid, noise or liquid) that already
    /// owns `mask`, in one undo step (A-1). `add` is the plain add request.
    /// The layer is available as `layer.add_material` is.
    #[serde(rename = "layer.add_masked")]
    AddMaskedLayer {
        add: Box<CommandRequest>,
        mask: Box<crate::MaskStack>,
        /// The new layer's name, such as the generator's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Add an Adjust layer (A-1): a full-coverage solid that changes only the
    /// chosen channels of the stack below. Available as a solid layer is.
    #[serde(rename = "layer.add_adjust")]
    AddAdjustLayer { settings: crate::AdjustSettings },
    #[serde(rename = "layer.add_material_noise")]
    AddMaterialNoise { values: crate::NoiseSurface },
    #[serde(rename = "layer.add_material_liquid")]
    AddMaterialLiquid { values: crate::LiquidSurface },
    /// Replace every map and the provenance of an imported layer in one step.
    #[serde(rename = "layer.update_material_set")]
    UpdateMaterialSet {
        node: NodeId,
        token: ImportToken,
        files: Box<crate::SurfaceMaps<OpaqueLocator>>,
    },
    #[serde(rename = "layer.replace_material_map")]
    ReplaceMaterialMap {
        node: NodeId,
        channel: crate::OutputPort,
        token: ImportToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "layer.replace_material_photo")]
    ReplaceMaterialPhoto {
        node: NodeId,
        token: ImportToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "layer.add_decal")]
    AddDecalLayer {
        token: ImportToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "layer.replace_decal_image")]
    ReplaceDecalImage {
        node: NodeId,
        token: ImportToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "layer.remove")]
    RemoveLayer { node: NodeId },
    #[serde(rename = "layer.rename")]
    RenameLayer { node: NodeId, name: String },
    #[serde(rename = "layer.duplicate")]
    DuplicateLayer { node: NodeId },
    #[serde(rename = "layer.move")]
    MoveLayer { node: NodeId, index: usize },
    #[serde(rename = "layer.group")]
    GroupLayers { nodes: Vec<NodeId> },
    #[serde(rename = "layer.ungroup")]
    UngroupLayer { node: NodeId },
    #[serde(rename = "layer.set_clip")]
    SetClip { node: NodeId, clip: bool },
    #[serde(rename = "layer.set_tag")]
    SetLayerTag {
        node: NodeId,
        tag: Option<crate::TagColour>,
    },
    #[serde(rename = "layer.select")]
    SelectLayer { node: Option<NodeId> },
    #[serde(rename = "layer.begin_paint_stroke")]
    BeginPaintStroke {
        node: NodeId,
        stroke_id: StrokeId,
        brush: Brush,
        paint: crate::PaintValues,
        #[serde(default)]
        erase: bool,
        #[serde(default)]
        clone: Option<crate::CloneSource>,
        sample: BrushSample,
    },
    #[serde(rename = "model.begin_projected_stroke")]
    BeginProjectedStroke {
        node: NodeId,
        item: Option<u64>,
        stroke_id: StrokeId,
        brush: Brush,
        paint: crate::PaintValues,
        erase: bool,
        footprint: Box<crate::ProjectedFootprint>,
    },
    #[serde(rename = "project.save")]
    SaveProject { destination: OpaqueLocator },
    #[serde(rename = "project.save_as")]
    SaveProjectAs { destination: OpaqueLocator },
    #[serde(rename = "material.configure")]
    ConfigureMaterial { seamless: bool, painted_mask: bool },
    #[serde(rename = "material.set_intent")]
    SetMaterialIntent { intent: crate::MaterialIntent },
    #[serde(rename = "view.inspect_seams")]
    InspectSeams { enabled: bool },
    #[serde(rename = "project.open")]
    OpenProject {
        token: crate::ProjectOpenToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "document.send_to_mix")]
    SendToMix {},
    #[serde(rename = "document.new_mix")]
    NewMix {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<crate::SolidValues>,
        #[serde(
            default = "default_mix_extent",
            deserialize_with = "deserialize_mix_extent",
            serialize_with = "serialize_mix_extent"
        )]
        extent: Extent,
    },
    #[serde(rename = "document.new_model")]
    NewModel {
        mesh: OpaqueLocator,
        extent: crate::Extent,
    },
    /// Bind a decoded model, replace it, or change its mesh-map recipe.
    #[serde(rename = "document.set_model_binding")]
    SetModelBinding { binding: Box<crate::ModelBinding> },
    #[serde(rename = "material.set_base_solid")]
    SetBaseSolid {
        values: crate::SolidValues,
        gesture: Option<GestureId>,
    },
    #[serde(rename = "document.new_from_image")]
    NewFromImage {
        token: ImportToken,
        source: OpaqueLocator,
    },
    #[serde(rename = "node.set_parameter")]
    SetParameter {
        address: ParameterAddress,
        value: ParameterValue,
        gesture: Option<GestureId>,
    },
    #[serde(rename = "edit.begin_gesture")]
    BeginGesture {
        gesture: GestureId,
        address: ParameterAddress,
    },
    #[serde(rename = "edit.commit_gesture")]
    CommitGesture { gesture: GestureId },
    #[serde(rename = "edit.cancel_gesture")]
    CancelGesture { gesture: GestureId },
    #[serde(rename = "mask.begin_stroke")]
    BeginStroke {
        node: NodeId,
        stroke_id: StrokeId,
        brush: Brush,
        sample: BrushSample,
    },
    /// Paint a layer mask's Paint component. Paint reveals and `erase` hides;
    /// the stored brush mode follows from that and the component's start, so
    /// `brush.mode` is ignored. Append, commit and cancel are the mask stroke
    /// commands below.
    #[serde(rename = "mask.begin_paint_stroke")]
    BeginMaskStroke {
        node: NodeId,
        item: u64,
        stroke_id: StrokeId,
        brush: Brush,
        #[serde(default)]
        erase: bool,
        sample: BrushSample,
    },
    #[serde(rename = "mask.append_stroke")]
    AppendStroke {
        stroke_id: StrokeId,
        samples: Vec<BrushSample>,
    },
    #[serde(rename = "mask.commit_stroke")]
    CommitStroke { stroke_id: StrokeId },
    #[serde(rename = "mask.cancel_stroke")]
    CancelStroke { stroke_id: StrokeId },
    #[serde(rename = "edit.undo")]
    Undo,
    #[serde(rename = "edit.redo")]
    Redo,
    #[serde(rename = "view.select_output")]
    SelectOutput { output: NodeId },
    #[serde(rename = "material.select_map")]
    SelectMap { map: MapKind },
    #[serde(rename = "material.set_visible")]
    SetVisible { map: MapKind, visible: bool },
    #[serde(rename = "material.set_locked")]
    SetLocked { map: MapKind, locked: bool },
    #[serde(rename = "view.set_mode")]
    SetMode { mode: ViewMode },
    #[serde(rename = "view.set_workspace")]
    SetWorkspace { mode: WorkspaceMode },
    #[serde(rename = "view.set_mesh")]
    SetMesh { mesh: PreviewMesh },
    #[serde(rename = "view.set_light")]
    SetLight { light: Light },
    #[serde(rename = "view.set_tiles")]
    SetTiles { tiles: Tiles },
    #[serde(rename = "view.set_pom")]
    SetPom { pom: Pom },
    #[serde(rename = "view.set_displacement")]
    SetDisplacement { displacement: Displacement },
    #[serde(rename = "view.set_setup")]
    SetPreviewSetup { setup: PreviewSetup },
    #[serde(rename = "view.set_camera")]
    SetCamera { camera: Camera },
    #[serde(rename = "view.capture_a")]
    CaptureA {},
    #[serde(rename = "view.capture_b")]
    CaptureB {},
    #[serde(rename = "view.set_split")]
    SetSplit { fraction: f32 },
    #[serde(rename = "export.set_settings")]
    SetExportSettings { settings: ExportPlan },
    #[serde(rename = "export.request")]
    RequestExport {},
    #[serde(rename = "export.cancel")]
    CancelExport { job_id: u64 },
    #[serde(rename = "export.save_preset")]
    SaveExportPreset {
        destination: OpaqueLocator,
        preset: ExportPreset,
    },
    #[serde(rename = "batch.start")]
    BatchStart {},
    #[serde(rename = "batch.cancel")]
    BatchCancel {},
    #[serde(rename = "batch.retry_failed")]
    BatchRetryFailed {},
    #[serde(rename = "image.save_png")]
    SavePng {
        destination: OpaqueLocator,
        map: MapKind,
    },
    /// Parent-aware payload of the same layer.move command.
    #[serde(untagged)]
    MoveLayerTo(LayerMoveTarget),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "id", content = "payload", deny_unknown_fields)]
pub enum LayerMoveTarget {
    #[serde(rename = "layer.move")]
    Parent {
        node: NodeId,
        index: usize,
        parent: Option<NodeId>,
    },
}

const fn default_mix_extent() -> Extent {
    Extent::square(2048)
}

fn deserialize_mix_extent<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Extent, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum MixExtent {
        Square(u32),
        Rectangle(Extent),
    }

    Ok(match MixExtent::deserialize(deserializer)? {
        MixExtent::Square(side) => Extent::square(side),
        MixExtent::Rectangle(extent) => extent,
    })
}

fn serialize_mix_extent<S: serde::Serializer>(
    extent: &Extent,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if extent.width == extent.height {
        serializer.serialize_u32(extent.width)
    } else {
        extent.serialize(serializer)
    }
}

impl CommandRequest {
    pub const fn id(&self) -> CommandId {
        match self {
            Self::OpenProject { .. } => CommandId::OpenProject,
            Self::SaveProject { .. } => CommandId::SaveProject,
            Self::SaveProjectAs { .. } => CommandId::SaveProjectAs,
            Self::AddPaintLayer { .. } => CommandId::AddPaintLayer,
            Self::AddMask { .. } => CommandId::AddMask,
            Self::RemoveMask { .. } => CommandId::RemoveMask,
            Self::SetMaskSource { .. } => CommandId::SetMaskSource,
            Self::EditMaskItem { .. } | Self::ImportMaskImage { .. } => CommandId::EditMaskItem,
            Self::AddMaterialLayer { .. } => CommandId::AddMaterialLayer,
            Self::AddMaterialSet { .. } => CommandId::AddMaterialSet,
            Self::InsertGroup { .. } => CommandId::InsertGroup,
            Self::LoadMaskPreset { .. } => CommandId::EditMaskItem,
            Self::AddMaskedLayer { .. } => CommandId::AddMaterialLayer,
            Self::AddAdjustLayer { .. } => CommandId::AddMaterialSolid,
            Self::AddMaterialSolid { .. } => CommandId::AddMaterialSolid,
            Self::AddMaterialNoise { .. } => CommandId::AddMaterialNoise,
            Self::AddMaterialLiquid { .. } => CommandId::AddMaterialLiquid,
            Self::UpdateMaterialSet { .. } => CommandId::UpdateMaterialSet,
            Self::ReplaceMaterialMap { .. } => CommandId::ReplaceMaterialMap,
            Self::ReplaceMaterialPhoto { .. } => CommandId::ReplaceMaterialPhoto,
            Self::AddDecalLayer { .. } => CommandId::AddDecalLayer,
            Self::ReplaceDecalImage { .. } => CommandId::ReplaceDecalImage,
            Self::RemoveLayer { .. } => CommandId::RemoveLayer,
            Self::RenameLayer { .. } => CommandId::RenameLayer,
            Self::DuplicateLayer { .. } => CommandId::DuplicateLayer,
            Self::MoveLayer { .. } | Self::MoveLayerTo(_) => CommandId::MoveLayer,
            Self::GroupLayers { .. } => CommandId::GroupLayers,
            Self::UngroupLayer { .. } => CommandId::UngroupLayer,
            Self::SetClip { .. } => CommandId::SetClip,
            Self::SetLayerTag { .. } => CommandId::SetLayerTag,
            Self::SelectLayer { .. } => CommandId::SelectLayer,
            Self::BeginPaintStroke { .. } => CommandId::BeginPaintStroke,
            Self::BeginProjectedStroke { item, .. } => {
                if item.is_some() {
                    CommandId::BeginMaskStroke
                } else {
                    CommandId::BeginPaintStroke
                }
            }
            Self::ConfigureMaterial { .. } => CommandId::ConfigureMaterial,
            Self::SetMaterialIntent { .. } => CommandId::SetMaterialIntent,
            Self::InspectSeams { .. } => CommandId::InspectSeams,
            Self::NewMix { .. } => CommandId::NewMix,
            Self::NewModel { .. } => CommandId::NewModel,
            Self::SetModelBinding { .. } => CommandId::SetModelBinding,
            Self::SendToMix { .. } => CommandId::SendToMix,
            Self::SetBaseSolid { .. } => CommandId::SetBaseSolid,
            Self::NewFromImage { .. } => CommandId::NewFromImage,
            Self::SetParameter { .. } => CommandId::SetParameter,
            Self::BeginGesture { .. } => CommandId::BeginGesture,
            Self::CommitGesture { .. } => CommandId::CommitGesture,
            Self::CancelGesture { .. } => CommandId::CancelGesture,
            Self::BeginStroke { .. } => CommandId::BeginStroke,
            Self::BeginMaskStroke { .. } => CommandId::BeginMaskStroke,
            Self::AppendStroke { .. } => CommandId::AppendStroke,
            Self::CommitStroke { .. } => CommandId::CommitStroke,
            Self::CancelStroke { .. } => CommandId::CancelStroke,
            Self::Undo => CommandId::Undo,
            Self::Redo => CommandId::Redo,
            Self::SelectOutput { .. } => CommandId::SelectOutput,
            Self::SelectMap { .. } => CommandId::SelectMap,
            Self::SetVisible { .. } => CommandId::SetVisible,
            Self::SetLocked { .. } => CommandId::SetLocked,
            Self::SetMode { .. } => CommandId::SetMode,
            Self::SetWorkspace { .. } => CommandId::SetWorkspace,
            Self::SetMesh { .. } => CommandId::SetMesh,
            Self::SetLight { .. } => CommandId::SetLight,
            Self::SetTiles { .. } => CommandId::SetTiles,
            Self::SetPom { .. } => CommandId::SetPom,
            Self::SetDisplacement { .. } => CommandId::SetDisplacement,
            Self::SetPreviewSetup { .. } => CommandId::SetPreviewSetup,
            Self::SetCamera { .. } => CommandId::SetCamera,
            Self::CaptureA { .. } => CommandId::CaptureA,
            Self::CaptureB { .. } => CommandId::CaptureB,
            Self::SetSplit { .. } => CommandId::SetSplit,
            Self::SetExportSettings { .. } => CommandId::SetExportSettings,
            Self::RequestExport { .. } => CommandId::RequestExport,
            Self::CancelExport { .. } => CommandId::CancelExport,
            Self::SaveExportPreset { .. } => CommandId::SaveExportPreset,
            Self::BatchStart { .. } => CommandId::BatchStart,
            Self::BatchCancel { .. } => CommandId::BatchCancel,
            Self::BatchRetryFailed { .. } => CommandId::BatchRetryFailed,
            Self::SavePng { .. } => CommandId::SavePng,
        }
    }
}

/// Typed payload schemas, including parameter ranges, lengths and choices.
/// Coupled constraints such as the levels interval are validated by node DTOs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum PayloadSchema {
    NewMix,
    NewModel,
    ModelBinding,
    BaseSolid,
    InsertGroup,
    MaskItemEdit,
    MaterialSet,
    SolidValues,
    NoiseSurface,
    LiquidSurface,
    MaterialMap,
    MaskSource,
    Layer,
    LayerName,
    LayerMove,
    LayerList,
    LayerClip,
    LayerTag,
    LayerSelection,
    BeginPaintStroke,
    MaterialOptions,
    MaterialIntent,
    Toggle,
    Import,
    LayerImport,
    ProjectOpen,
    ProjectSave,
    Parameter {
        parameters: &'static [MaterialParameterDescriptor],
    },
    BeginGesture,
    Gesture,
    BeginStroke,
    BeginMaskStroke,
    AppendStroke,
    Stroke,
    Empty,
    Output,
    Map,
    Export,
    MapVisible,
    MapLocked,
    ViewMode,
    WorkspaceMode,
    ViewMesh,
    ViewLight,
    ViewTiles,
    ViewPom,
    ViewDisplacement,
    ViewSetup,
    ViewCamera,
    ViewSplit,
    ExportSettings,
    ExportJob,
    ExportPreset,
}

/// Static prerequisites, not a claim that a command is currently enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AvailabilityRequirement {
    SolidBase,
    ImportedMaterial,
    UnmaskedLayer,
    MaskedLayer,
    Always,
    Document,
    NoActiveGesture,
    ActiveGesture,
    PaintMask,
    PaintMaskItem,
    Layer,
    DecalLayer,
    StackHeight,
    MaterialLayer,
    PaintLayer,
    ActiveStroke,
    UndoHistory,
    RedoHistory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoPolicy {
    LayerDiff,
    NewDocument,
    ModelBinding,
    NewDocumentOrModelBinding,
    UnbindModelOnly,
    ParameterDiff,
    Gesture,
    History,
    None,
}

/// Static metadata is serialized for discovery, never deserialized into a registry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CommandDescriptor {
    pub id: CommandId,
    pub label: &'static str,
    pub payload: PayloadSchema,
    pub availability: AvailabilityRequirement,
    pub undo_policy: UndoPolicy,
}

pub fn command_descriptors() -> &'static [CommandDescriptor] {
    use AvailabilityRequirement as A;
    use CommandId as C;
    use PayloadSchema as P;
    use UndoPolicy as U;
    static DESCRIPTORS: &[CommandDescriptor] = &[
        CommandDescriptor {
            id: C::AddMask,
            label: "layer.add_mask",
            payload: P::Layer,
            availability: A::UnmaskedLayer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::RemoveMask,
            label: "layer.remove_mask",
            payload: P::Layer,
            availability: A::MaskedLayer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::SetMaskSource,
            label: "layer.set_mask_source",
            payload: P::MaskSource,
            availability: A::MaskedLayer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::EditMaskItem,
            label: "mask.edit_item",
            payload: P::MaskItemEdit,
            availability: A::MaskedLayer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddMaterialLayer,
            label: "layer.add_material",
            payload: P::Import,
            availability: A::StackHeight,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::InsertGroup,
            label: "layer.insert_group",
            payload: P::InsertGroup,
            availability: A::StackHeight,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddMaterialSet,
            label: "layer.add_material_set",
            payload: P::MaterialSet,
            availability: A::StackHeight,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddMaterialSolid,
            label: "layer.add_material_solid",
            payload: P::SolidValues,
            availability: A::StackHeight,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddMaterialNoise,
            label: "layer.add_material_noise",
            payload: P::NoiseSurface,
            availability: A::StackHeight,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddMaterialLiquid,
            label: "layer.add_material_liquid",
            payload: P::LiquidSurface,
            availability: A::StackHeight,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::UpdateMaterialSet,
            label: "layer.update_material_set",
            payload: P::MaterialSet,
            availability: A::ImportedMaterial,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::ReplaceMaterialMap,
            label: "layer.replace_material_map",
            payload: P::MaterialMap,
            availability: A::ImportedMaterial,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::ReplaceMaterialPhoto,
            label: "layer.replace_material_photo",
            payload: P::LayerImport,
            availability: A::MaterialLayer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddDecalLayer,
            label: "layer.add_decal",
            payload: P::Import,
            availability: A::Document,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::ReplaceDecalImage,
            label: "layer.replace_decal_image",
            payload: P::LayerImport,
            availability: A::DecalLayer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::AddPaintLayer,
            label: "layer.add_paint",
            payload: P::Empty,
            availability: A::Document,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::RemoveLayer,
            label: "layer.remove",
            payload: P::Layer,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::GroupLayers,
            label: "layer.group",
            payload: P::LayerList,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::UngroupLayer,
            label: "layer.ungroup",
            payload: P::Layer,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::SetLayerTag,
            label: "layer.set_tag",
            payload: P::LayerTag,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::SetClip,
            label: "layer.set_clip",
            payload: P::LayerClip,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::MoveLayer,
            label: "layer.move",
            payload: P::LayerMove,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::RenameLayer,
            label: "layer.rename",
            payload: P::LayerName,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::DuplicateLayer,
            label: "layer.duplicate",
            payload: P::Layer,
            availability: A::Layer,
            undo_policy: U::LayerDiff,
        },
        CommandDescriptor {
            id: C::SelectLayer,
            label: "layer.select",
            payload: P::LayerSelection,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::BeginPaintStroke,
            label: "layer.begin_paint_stroke",
            payload: P::BeginPaintStroke,
            availability: A::PaintLayer,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::ConfigureMaterial,
            label: "material.configure",
            payload: P::MaterialOptions,
            availability: A::Document,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::SetMaterialIntent,
            label: "material.set_intent",
            payload: P::MaterialIntent,
            availability: A::Document,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::InspectSeams,
            label: "view.inspect_seams",
            payload: P::Toggle,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SendToMix,
            label: "document.send_to_mix",
            payload: P::Empty,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::NewMix,
            label: "document.new_mix",
            payload: P::NewMix,
            availability: A::Always,
            undo_policy: U::NewDocument,
        },
        CommandDescriptor {
            id: C::NewModel,
            label: "document.new_model",
            payload: P::NewModel,
            availability: A::Always,
            undo_policy: U::NewDocumentOrModelBinding,
        },
        CommandDescriptor {
            id: C::SetModelBinding,
            label: "document.set_model_binding",
            payload: P::ModelBinding,
            availability: A::NoActiveGesture,
            undo_policy: U::ModelBinding,
        },
        CommandDescriptor {
            id: C::SetBaseSolid,
            label: "material.set_base_solid",
            payload: P::BaseSolid,
            availability: A::SolidBase,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::NewFromImage,
            label: "New from image (clears history after successful load)",
            payload: P::Import,
            availability: A::Always,
            undo_policy: U::NewDocument,
        },
        CommandDescriptor {
            id: C::SetParameter,
            label: "Set parameter",
            payload: P::Parameter {
                parameters: &MATERIAL_PARAMETER_DESCRIPTORS,
            },
            availability: A::Document,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::BeginGesture,
            label: "Begin parameter gesture",
            payload: P::BeginGesture,
            availability: A::NoActiveGesture,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::CommitGesture,
            label: "Commit parameter gesture",
            payload: P::Gesture,
            availability: A::ActiveGesture,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::CancelGesture,
            label: "Cancel parameter gesture",
            payload: P::Gesture,
            availability: A::ActiveGesture,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::Undo,
            label: "Undo",
            payload: P::Empty,
            availability: A::UndoHistory,
            undo_policy: U::History,
        },
        CommandDescriptor {
            id: C::BeginStroke,
            label: "Begin UV brush stroke",
            payload: P::BeginStroke,
            availability: A::PaintMask,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::BeginMaskStroke,
            label: "Begin layer mask paint stroke",
            payload: P::BeginMaskStroke,
            availability: A::PaintMaskItem,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::AppendStroke,
            label: "Append UV brush samples",
            payload: P::AppendStroke,
            availability: A::ActiveStroke,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::CommitStroke,
            label: "Commit brush stroke (also on focus loss)",
            payload: P::Stroke,
            availability: A::ActiveStroke,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::CancelStroke,
            label: "Cancel brush stroke (Escape)",
            payload: P::Stroke,
            availability: A::ActiveStroke,
            undo_policy: U::Gesture,
        },
        CommandDescriptor {
            id: C::Redo,
            label: "Redo",
            payload: P::Empty,
            availability: A::RedoHistory,
            undo_policy: U::History,
        },
        CommandDescriptor {
            id: C::SelectOutput,
            label: "Select output",
            payload: P::Output,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SelectMap,
            label: "Select material map",
            payload: P::Map,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SavePng,
            label: "Save PNG",
            payload: P::Export,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetVisible,
            label: "material.set_visible",
            payload: P::MapVisible,
            availability: A::Document,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::SetLocked,
            label: "material.set_locked",
            payload: P::MapLocked,
            availability: A::Document,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::SetWorkspace,
            label: "view.set_workspace",
            payload: P::WorkspaceMode,
            availability: A::Always,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetMode,
            label: "view.set_mode",
            payload: P::ViewMode,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetMesh,
            label: "view.set_mesh",
            payload: P::ViewMesh,
            availability: A::Document,
            undo_policy: U::UnbindModelOnly,
        },
        CommandDescriptor {
            id: C::SetLight,
            label: "view.set_light",
            payload: P::ViewLight,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetTiles,
            label: "view.set_tiles",
            payload: P::ViewTiles,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetPom,
            label: "view.set_pom",
            payload: P::ViewPom,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetDisplacement,
            label: "view.set_displacement",
            payload: P::ViewDisplacement,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetPreviewSetup,
            label: "view.set_setup",
            payload: P::ViewSetup,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetCamera,
            label: "view.set_camera",
            payload: P::ViewCamera,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::CaptureA,
            label: "view.capture_a",
            payload: P::Empty,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::CaptureB,
            label: "view.capture_b",
            payload: P::Empty,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetSplit,
            label: "view.set_split",
            payload: P::ViewSplit,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SetExportSettings,
            label: "Set export settings",
            payload: P::ExportSettings,
            availability: A::Document,
            undo_policy: U::ParameterDiff,
        },
        CommandDescriptor {
            id: C::RequestExport,
            label: "Request export",
            payload: P::Empty,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::BatchStart,
            label: "Start batch",
            payload: P::Empty,
            availability: A::Always,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::BatchCancel,
            label: "Cancel batch",
            payload: P::Empty,
            availability: A::Always,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::BatchRetryFailed,
            label: "Retry failed batch items",
            payload: P::Empty,
            availability: A::Always,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::OpenProject,
            label: "Open project",
            payload: P::ProjectOpen,
            availability: A::Always,
            undo_policy: U::NewDocument,
        },
        CommandDescriptor {
            id: C::CancelExport,
            label: "Cancel export",
            payload: P::ExportJob,
            availability: A::Always,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SaveExportPreset,
            label: "Save export preset",
            payload: P::ExportPreset,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SaveProject,
            label: "Save project",
            payload: P::ProjectSave,
            availability: A::Document,
            undo_policy: U::None,
        },
        CommandDescriptor {
            id: C::SaveProjectAs,
            label: "Save project as",
            payload: P::ProjectSave,
            availability: A::Document,
            undo_policy: U::None,
        },
    ];
    DESCRIPTORS
}

/// Native work requests. Material exports own their graph/source recipe; the
/// consumer never reads the live Session to reconstruct an accepted job.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    SendToMix,
    LoadModel {
        mesh: OpaqueLocator,
        extent: crate::Extent,
    },
    LoadGroupAssets {
        token: ImportToken,
        files: std::collections::BTreeMap<crate::AssetId, GroupAssetFile>,
    },
    LoadMaterialSet {
        token: ImportToken,
        files: crate::SurfaceMaps<OpaqueLocator>,
    },
    LoadMaterialMap {
        token: ImportToken,
        source: OpaqueLocator,
        channel: crate::OutputPort,
        convention: Option<crate::NormalConvention>,
    },
    SaveProject {
        destination: OpaqueLocator,
        save_as: bool,
    },
    SaveExportPreset {
        destination: OpaqueLocator,
        preset: ExportPreset,
    },
    CancelExport {
        job_id: u64,
    },
    InspectSeams {
        enabled: bool,
    },
    OpenProject {
        token: crate::ProjectOpenToken,
        source: OpaqueLocator,
    },
    Export {
        plan: ExportPlan,
        capture: Box<ExportCapture>,
    },
    LoadLayerPhoto {
        token: ImportToken,
        source: OpaqueLocator,
    },
    LoadDecalImage {
        token: ImportToken,
        source: OpaqueLocator,
    },
    LoadImage {
        token: ImportToken,
        source: OpaqueLocator,
    },
    SavePng {
        destination: OpaqueLocator,
        map: MapKind,
        output: NodeId,
        generation: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupAssetFile {
    pub source: OpaqueLocator,
    pub expected: crate::SourceDescriptor,
    pub convention: NormalConvention,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParameterDiff {
    pub address: ParameterAddress,
    pub before: ParameterValue,
    pub after: ParameterValue,
}

impl ParameterDiff {
    pub(crate) fn byte_count(&self) -> usize {
        size_of::<Self>() + self.before.owned_bytes() + self.after.owned_bytes()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryState {
    pub undo_entries: usize,
    pub redo_entries: usize,
    /// Retained diff payload bytes in both stacks and the active gesture.
    /// Excludes allocator capacity and the fixed Session/Vec bookkeeping.
    pub byte_count: usize,
    pub active_gesture: Option<GestureId>,
    pub active_stroke: Option<StrokeId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandAvailability {
    pub id: CommandId,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandOutcome {
    pub effects: Vec<Effect>,
    pub snapshot: Option<EvaluationSnapshot>,
    pub history: HistoryState,
    pub availability: Vec<CommandAvailability>,
}

/// Transactional dispatcher errors. JSON unknown IDs/payloads are reported by serde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    Core(CoreError),
    Batch(crate::BatchError),
    Disabled(CommandId),
    NoDocument,
    GestureAlreadyActive,
    StaleGesture(GestureId),
    StaleStroke(StrokeId),
    StaleImport(ImportToken),
    GenerationOverflow,
}

impl From<CoreError> for CommandError {
    fn from(error: CoreError) -> Self {
        Self::Core(error)
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Core(error) => error.fmt(f),
            Self::Batch(error) => write!(f, "batch error: {error:?}"),
            Self::Disabled(id) => write!(f, "command {} is disabled", id.as_str()),
            Self::NoDocument => f.write_str("no document is loaded"),
            Self::GestureAlreadyActive => f.write_str("a gesture is already active"),
            Self::StaleGesture(id) => write!(f, "stale gesture {}", id.0),
            Self::StaleStroke(id) => write!(f, "stale stroke {}", id.0),
            Self::StaleImport(token) => write!(f, "stale import {}", token.0),
            Self::GenerationOverflow => f.write_str("generation counter exhausted"),
        }
    }
}

impl std::error::Error for CommandError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Core(error) => Some(error),
            _ => None,
        }
    }
}
