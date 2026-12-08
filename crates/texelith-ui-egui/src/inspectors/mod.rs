//! Procedural inspector state; all document changes go through Controls::action.
pub(crate) mod key_controls;
pub mod labels;
pub(crate) mod rows;
pub(crate) mod seamless;
pub mod smoke;
use texelith_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintPhase {
    Begin,
    Append,
    End,
}

/// Captures the document, selected output and edit target before asynchronous readback.
#[derive(Clone, Debug, PartialEq)]
pub struct PickRequest {
    pub token: u64,
    pub generation: u64,
    pub request_id: u64,
    pub document_revision: u64,
    pub output: OutputRef,
    pub address: ParameterAddress,
    pub uv: [f32; 2],
}

/// Tool state retains each value when the artist switches its channel off.
pub(crate) struct PaintSettings {
    pub color: [f32; 3],
    pub hex: String,
    pub roughness: f32,
    pub metallic: f32,
    pub height: f32,
    pub color_on: bool,
    pub roughness_on: bool,
    pub metallic_on: bool,
    pub height_on: bool,
}

impl Default for PaintSettings {
    fn default() -> Self {
        Self {
            color: [0x5a, 0x7d, 0x2a].map(egui::ecolor::linear_f32_from_gamma_u8),
            hex: "#5a7d2a".into(),
            roughness: 0.85,
            metallic: 0.,
            height: 0.5,
            color_on: true,
            roughness_on: true,
            metallic_on: false,
            height_on: false,
        }
    }
}

impl PaintSettings {
    pub fn values(&self) -> PaintValues {
        PaintValues {
            color: self.color_on.then_some(self.color),
            roughness: self.roughness_on.then_some(self.roughness),
            metallic: self.metallic_on.then_some(self.metallic),
            height: self.height_on.then_some(self.height),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaintTool {
    Brush,
    Eraser,
}

pub(crate) struct InspectorState {
    pub paint_tool: Option<PaintTool>,
    pub brush: Brush,
    pub paint: PaintSettings,
    pub next_stroke: u64,
    pub last_uv: Option<[f32; 2]>,
    pub armed: Option<ParameterAddress>,
    pub pending: Option<PickRequest>,
    pub submitted: bool,
    pub next_pick: u64,
    pub viewport: Option<egui::Rect>,
    pub parameter_rects: Vec<(ParameterAddress, Vec<egui::Rect>)>,
    pub quality_status: String,
    pub advanced: bool,
}
impl Default for InspectorState {
    fn default() -> Self {
        Self {
            paint_tool: None,
            paint: PaintSettings::default(),
            brush: Brush {
                radius: 0.04,
                hardness: 0.5,
                opacity: 1.0,
                mode: MaskMode::Replace,
            },
            next_stroke: 0,
            last_uv: None,
            armed: None,
            pending: None,
            submitted: false,
            next_pick: 0,
            viewport: None,
            parameter_rects: Default::default(),
            quality_status: String::new(),
            advanced: false,
        }
    }
}
impl InspectorState {
    pub fn cancel_transients(&mut self) {
        self.armed = None;
        self.pending = None;
        self.submitted = false;
        self.last_uv = None;
    }
}

/// Inclusive image UV; letterbox margins never yield samples.
pub fn source_uv(rect: egui::Rect, position: egui::Pos2, tiles: u32) -> Option<[f32; 2]> {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || !rect.contains(position) {
        return None;
    }
    let local = (position - rect.min) / rect.size();
    let tile = tiles.max(1) as f32;
    Some([local.x, local.y].map(|v| {
        let v = v.clamp(0.0, 1.0) * tile;
        if v == tile { 1.0 } else { v.fract() }
    }))
}
