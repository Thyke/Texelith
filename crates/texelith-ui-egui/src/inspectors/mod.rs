//! Procedural inspector state; all document changes go through Controls::action.
pub(crate) mod decal_gizmo;
pub(crate) mod key_controls;
pub mod labels;
#[cfg(test)]
mod plane_paint_tests;
pub(crate) mod rows;
pub(crate) mod seamless;
#[cfg(any(test, feature = "harness"))]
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
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PaintSettings {
    pub color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub height: f32,
    #[serde(default)]
    pub height_mode: HeightPaintMode,
    #[serde(default = "default_height_delta")]
    pub height_delta: f32,
    pub color_on: bool,
    pub roughness_on: bool,
    pub metallic_on: bool,
    pub height_on: bool,
}

fn default_height_delta() -> f32 {
    0.08
}

impl Default for PaintSettings {
    fn default() -> Self {
        Self {
            color: [0x5a, 0x7d, 0x2a].map(egui::ecolor::linear_f32_from_gamma_u8),
            roughness: 0.85,
            metallic: 0.,
            height: 0.5,
            height_mode: HeightPaintMode::Set,
            height_delta: default_height_delta(),
            color_on: true,
            roughness_on: false,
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
            height: self.height_on.then_some(match self.height_mode {
                HeightPaintMode::Set => self.height,
                _ => self.height_delta,
            }),
            height_mode: if self.height_on {
                self.height_mode
            } else {
                HeightPaintMode::Set
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintTool {
    Brush,
    Eraser,
    Fill,
    Clone,
    Transform,
}

pub(crate) struct CloneSettings {
    pub mode: CloneMode,
    pub aligned: bool,
    pub source: Option<[f32; 2]>,
    pub aligned_offset: Option<[f32; 2]>,
    pub active_offset: Option<[f32; 2]>,
}

impl CloneSettings {
    pub fn set_source(&mut self, uv: [f32; 2]) {
        self.source = Some(uv);
        self.aligned_offset = None;
        self.active_offset = None;
    }

    pub fn stroke_source(&self, uv: [f32; 2]) -> Option<CloneSource> {
        let source = self.source?;
        let offset = self
            .aligned_offset
            .filter(|_| self.aligned)
            .unwrap_or_else(|| {
                // Opposite inclusive view edges identify the same texel on the tile.
                std::array::from_fn(|i| (source[i] - uv[i]) % 1.0)
            });
        Some(CloneSource {
            offset,
            mode: self.mode,
        })
    }

    pub fn marker(&self, cursor: Option<[f32; 2]>) -> Option<[f32; 2]> {
        let offset = self
            .active_offset
            .or(self.aligned_offset.filter(|_| self.aligned));
        match (cursor, offset) {
            (Some(uv), Some(offset)) => {
                Some(std::array::from_fn(|i| (uv[i] + offset[i]).rem_euclid(1.0)))
            }
            _ => self.source,
        }
    }
}

pub(crate) struct InspectorState {
    pub paint_tool: Option<PaintTool>,
    pub decal_drag: Option<decal_gizmo::Drag>,
    pub brush: Brush,
    pub presets: crate::workspace::brush_presets::State,
    pub paint: PaintSettings,
    pub clone: CloneSettings,
    pub next_stroke: u64,
    pub last_uv: Option<[f32; 2]>,
    pub armed: Option<ParameterAddress>,
    pub pending: Option<PickRequest>,
    pub canvas_pick: Option<crate::workspace::color_picker::CanvasPick>,
    pub submitted: bool,
    pub next_pick: u64,
    pub viewport: Option<egui::Rect>,
    /// The 3D Plane as the last shown frame drew it, for the 3D brush and
    /// trim strip drops; `None` outside the 3D Plane.
    pub plane: Option<crate::compare::plane::PlaneView>,
    pub parameter_rects: Vec<(ParameterAddress, Vec<egui::Rect>)>,
    pub quality_status: String,
    pub advanced: bool,
    /// The neutral-grey pick of the photo's white balance is armed.
    pub white_balance_sampling: bool,
    pub white_balance_failed: bool,
    /// Pen pressure (A-1).
    pub pen: PenState,
}

/// Pen pressure from egui touch events that carry a force (pens and
/// tablets). Without such events the toggles stay hidden and every sample
/// has full pressure.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PenState {
    /// A pen or tablet has reported pressure in this session.
    pub seen: bool,
    /// The latest force while the pen touches, 0..1.
    pub force: Option<f32>,
    /// Pressure scales opacity. Size is the brush's own `dynamics.pressure`.
    pub opacity: bool,
}

impl PenState {
    pub(crate) fn observe(&mut self, ctx: &egui::Context) {
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Touch { phase, force, .. } = event {
                    match (phase, force) {
                        (egui::TouchPhase::End | egui::TouchPhase::Cancel, _) => self.force = None,
                        (_, Some(force)) if force.is_finite() => {
                            self.seen = true;
                            self.force = Some(force.clamp(0.0, 1.0));
                        }
                        _ => {}
                    }
                }
            }
        });
    }

    /// The pressure to record for a sample with this brush.
    pub(crate) fn pressure(&self, brush: &Brush) -> f32 {
        let wanted = self.opacity || !brush.dynamics.pressure.is_opacity();
        match self.force {
            Some(force) if wanted => force.max(0.01),
            _ => 1.0,
        }
    }
}
impl Default for InspectorState {
    fn default() -> Self {
        Self {
            paint_tool: None,
            decal_drag: None,
            paint: PaintSettings::default(),
            presets: Default::default(),
            clone: CloneSettings {
                mode: CloneMode::Clone,
                aligned: true,
                source: None,
                aligned_offset: None,
                active_offset: None,
            },
            brush: Brush {
                radius: 0.04,
                hardness: 0.5,
                opacity: 1.0,
                mode: MaskMode::Replace,
                dynamics: Default::default(),
            },
            next_stroke: 0,
            last_uv: None,
            armed: None,
            pending: None,
            canvas_pick: None,
            submitted: false,
            next_pick: 0,
            viewport: None,
            plane: None,
            parameter_rects: Default::default(),
            quality_status: String::new(),
            advanced: false,
            white_balance_sampling: false,
            white_balance_failed: false,
            pen: PenState::default(),
        }
    }
}
impl InspectorState {
    pub fn cancel_transients(&mut self) {
        self.decal_drag = None;
        self.clone.active_offset = None;
        self.armed = None;
        self.pending = None;
        self.canvas_pick = None;
        self.white_balance_sampling = false;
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
