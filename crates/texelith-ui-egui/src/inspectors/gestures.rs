use super::*;
use crate::inspectors::{PaintPhase, PaintTool, PickRequest, source_uv};
use crate::workspace::{labels, layers};
use texelith_core::{
    Brush, BrushSample, LayerId, MaterialNodeParams, PaintValues, StrokeId, WorkspaceMode,
};
impl Controls {
    pub fn set_brush_enabled(&mut self, enabled: bool) {
        self.set_paint_tool(enabled.then_some(PaintTool::Brush));
    }
    pub(crate) fn active_paint_tool(&self) -> Option<PaintTool> {
        self.inspectors
            .paint_tool
            .filter(|tool| self.paint_tool_enabled(*tool))
    }
    pub(crate) fn paint_tool_enabled(&self, tool: PaintTool) -> bool {
        let place = match self.session.view_state().workspace {
            WorkspaceMode::Paint => true,
            // Mix only offers tools while a paint or decal layer is selected.
            WorkspaceMode::Mix => self.model_preview_active() || self.mix_tools_available(),
            _ => false,
        };
        place && self.paint_tool_hint(tool).is_none()
    }

    /// Whether the selected layer is one the paint and decal tools act on, or
    /// its open mask row is a Paint component.
    pub(crate) fn mix_tools_available(&self) -> bool {
        let Some(node) = self.session.view_state().selected_layer else {
            return false;
        };
        self.mask_paint_target().is_some()
            || layers::paint_layer(&self.session, node).is_some()
            || layers::decal(&self.session, node).is_some()
    }

    pub(crate) fn paint_tool_hint(&self, tool: PaintTool) -> Option<&'static str> {
        if self.model_preview_active() {
            if !self.viewing_bound_model() || self.preview.split_view {
                return Some("model-paint-needs-model-view");
            }
            if matches!(tool, PaintTool::Clone | PaintTool::Transform) {
                return Some("model-paint-unsupported");
            }
            if tool == PaintTool::Fill && self.model_uv_visible() {
                return Some("model-paint-needs-3d");
            }
            if self.mask_paint_target().is_some() {
                return None;
            }
            return (!self.model_paint_layer_selected() || self.mask_view_active())
                .then_some("model-paint-needs-layer");
        }
        let selected = self.session.view_state().selected_layer.is_some();
        let decal = selected && self.selected_decal();
        if self.mask_paint_target().is_some() {
            return match tool {
                PaintTool::Brush | PaintTool::Eraser => None,
                PaintTool::Clone | PaintTool::Fill => Some("mask-paint-brush-only"),
                PaintTool::Transform => (!decal).then_some("transform-needs-decal"),
            };
        }
        if self.selected_material_layer() {
            return Some("material-layer-tools-disabled");
        }
        match tool {
            PaintTool::Transform => (!decal).then_some("transform-needs-decal"),
            _ if decal => Some("paint-tools-need-paint-layer"),
            PaintTool::Eraser => (!selected).then_some("eraser-needs-paint-layer"),
            PaintTool::Clone => (!selected).then_some("clone-needs-paint-layer"),
            PaintTool::Brush => None,
            PaintTool::Fill => Some("model-paint-needs-3d"),
        }
    }

    pub(crate) fn selected_decal(&self) -> bool {
        let Some(node) = self.session.view_state().selected_layer else {
            return false;
        };
        layers::decal(&self.session, node).is_some()
    }

    pub(crate) fn select_paint_tool_shortcut(&mut self, tool: PaintTool) {
        if let Some(hint) = self.paint_tool_hint(tool) {
            self.messages.command = labels::text(hint);
            return;
        }
        let history = self.session.history();
        if self.session.snapshot().is_none()
            || history.active_gesture.is_some()
            || history.active_stroke.is_some()
        {
            return;
        }
        match self.session.view_state().workspace {
            WorkspaceMode::Paint => {}
            WorkspaceMode::Mix if self.model_preview_active() || self.mix_tools_available() => {}
            WorkspaceMode::Mix => {
                // Stay in Mix: the tools belong to paint and decal layers there.
                self.messages.command = labels::text("mix-tools-need-layer");
                return;
            }
            _ => self.action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: WorkspaceMode::Paint,
            })),
        }
        self.set_paint_tool(Some(tool));
        if self.active_paint_tool() == Some(tool) {
            self.messages.command.clear();
        }
    }

    pub(crate) fn adjust_brush(&mut self, increase: bool, hardness: bool) {
        if matches!(
            self.active_paint_tool(),
            None | Some(PaintTool::Transform | PaintTool::Fill)
        ) {
            return;
        }
        if hardness {
            let step = if increase { 0.1 } else { -0.1 };
            let current = &mut self.inspectors.brush.hardness;
            *current = (*current + step).clamp(0.0, 1.0);
        } else if let Some(extent) = self.brush_extent() {
            let radius = &mut self.inspectors.brush.radius;
            let size = layers::diameter_px(*radius, extent);
            let step = (size as f32 * 0.1).round().max(1.) as u32;
            let adjusted = if increase {
                size.saturating_add(step)
            } else {
                size.saturating_sub(step)
            }
            .clamp(1, layers::max_diameter_px(extent));
            if adjusted != size {
                *radius = layers::radius_uv(adjusted, extent);
            }
        }
    }

    pub(crate) fn brush_extent(&self) -> Option<texelith_core::Extent> {
        if self.model_preview_active()
            && !self.model_uv_visible()
            && let Some(extent) = self.workspace.mix.model.paint_viewport
        {
            return Some(extent);
        }
        let snapshot = self.session.snapshot()?;
        self.session
            .view_state()
            .selected_layer
            .and_then(|id| layers::paint_layer(&self.session, id))
            .map(|layer| layer.extent)
            .or_else(|| {
                snapshot
                    .graph
                    .material_output_extent(snapshot.graph.selected_output_ref())
                    .ok()
            })
    }
    pub(crate) fn set_paint_tool(&mut self, tool: Option<PaintTool>) {
        if tool.is_some_and(|tool| !self.paint_tool_enabled(tool)) {
            return;
        }
        if tool != self.inspectors.paint_tool
            && let Some(stroke_id) = self.session.history().active_stroke
        {
            self.action(UiAction::Request(CommandRequest::CommitStroke {
                stroke_id,
            }));
            self.inspectors.last_uv = None;
            self.inspectors.clone.active_offset = None;
        }
        if matches!(
            tool,
            Some(PaintTool::Brush | PaintTool::Eraser | PaintTool::Clone)
        ) && self.session.view_state().tiles.count > 1
        {
            let mut tiles = self.session.view_state().tiles;
            tiles.count = 1;
            self.action(UiAction::Request(CommandRequest::SetTiles { tiles }));
        }
        self.inspectors.paint_tool = tool;
        self.inspectors.armed = None;
    }
    pub fn set_brush(&mut self, brush: Brush) -> Result<(), String> {
        brush.validate().map_err(|e| e.to_string())?;
        self.inspectors.brush = brush;
        Ok(())
    }
    fn selected_locked(&self) -> bool {
        self.session.snapshot().is_some_and(|s| {
            self.session
                .view_state()
                .maps
                .get(&s.graph.selected_output_ref().port.map_kind())
                .is_some_and(|m| m.locked)
        })
    }
    pub fn paint_at(&mut self, uv: [f32; 2], phase: PaintPhase) {
        if phase == PaintPhase::End {
            if let Some(stroke_id) = self.session.history().active_stroke {
                self.action(UiAction::Request(CommandRequest::CommitStroke {
                    stroke_id,
                }));
                if self.inspectors.clone.aligned
                    && let Some(offset) = self.inspectors.clone.active_offset
                {
                    self.inspectors.clone.aligned_offset = Some(offset);
                }
            }
            self.inspectors.clone.active_offset = None;
            self.inspectors.last_uv = None;
            return;
        }
        let selected = self.session.view_state().selected_layer;
        let Some(tool) = self.active_paint_tool() else {
            return;
        };
        if matches!(tool, PaintTool::Transform | PaintTool::Fill) {
            return;
        }
        if selected.is_none() && self.selected_locked() {
            return;
        }
        let sample = BrushSample {
            uv,
            pressure: self.inspectors.pen.pressure(&self.inspectors.brush),
        };
        if let Err(e) = sample.validate() {
            self.messages.command = e.to_string();
            return;
        }
        match phase {
            PaintPhase::Begin => {
                let Some(snapshot) = self.session.snapshot() else {
                    return;
                };
                let brush = self.inspectors.brush;
                let clone = if tool == PaintTool::Clone {
                    let Some(source) = self.inspectors.clone.stroke_source(uv) else {
                        self.messages.command = crate::workspace::labels::text("clone-source-hint");
                        return;
                    };
                    Some(source)
                } else {
                    None
                };
                let request = if let Some((node, item)) = self.mask_paint_target() {
                    let existing = self
                        .session
                        .layer_document()
                        .and_then(|document| document.layers.layer(LayerId(node.0)))
                        .and_then(|layer| layer.mask.as_ref())
                        .and_then(|stack| stack.paint_node(item))
                        .and_then(|(paint, _)| paint.params.maximum_stroke_id());
                    CommandRequest::BeginMaskStroke {
                        node,
                        item,
                        stroke_id: self.next_stroke_id(existing),
                        brush,
                        erase: tool == PaintTool::Eraser,
                        sample,
                    }
                } else if let Some(node) = selected {
                    if layers::paint_layer(&self.session, node).is_none() {
                        return;
                    }
                    let erase = tool == PaintTool::Eraser;
                    let paint = if erase || clone.is_some() {
                        PaintValues::default()
                    } else {
                        self.inspectors.paint.values()
                    };
                    if tool == PaintTool::Brush && paint == PaintValues::default() {
                        self.messages.command =
                            crate::workspace::labels::text("choose-paint-channel");
                        return;
                    }
                    let existing = self.authored_paint_id(node);
                    CommandRequest::BeginPaintStroke {
                        node,
                        stroke_id: self.next_stroke_id(existing),
                        brush,
                        paint,
                        erase,
                        clone,
                        sample,
                    }
                } else {
                    let Some(mask) = snapshot
                        .graph
                        .material_outputs()
                        .and_then(|m| m.get(&MapKind::Mask))
                    else {
                        return;
                    };
                    let existing = snapshot
                        .graph
                        .material_node(mask.node)
                        .and_then(|n| n.params.maximum_stroke_id());
                    CommandRequest::BeginStroke {
                        node: mask.node,
                        stroke_id: self.next_stroke_id(existing),
                        brush,
                        sample,
                    }
                };
                self.action(UiAction::Request(request));
                if self.messages.command.is_empty() {
                    self.inspectors.clone.active_offset = clone.map(|source| source.offset);
                }
            }
            PaintPhase::Append => {
                if self.inspectors.last_uv == Some(uv) {
                    return;
                }
                if let Some(stroke_id) = self.session.history().active_stroke {
                    self.action(UiAction::Request(CommandRequest::AppendStroke {
                        stroke_id,
                        samples: vec![sample],
                    }));
                    if !self.messages.command.is_empty() {
                        // Preserve the bounded prefix and require a new pointer press.
                        let message = self.messages.command.clone();
                        self.action(UiAction::Request(CommandRequest::CommitStroke {
                            stroke_id,
                        }));
                        self.messages.command = message;
                    }
                }
            }
            PaintPhase::End => unreachable!(),
        }
        self.inspectors.last_uv = Some(uv);
    }
    pub(crate) fn next_stroke_id(&mut self, existing: Option<u64>) -> StrokeId {
        self.inspectors.next_stroke = self
            .inspectors
            .next_stroke
            .max(existing.unwrap_or(0))
            .checked_add(1)
            .expect("stroke IDs exhausted");
        StrokeId(self.inspectors.next_stroke)
    }

    pub fn request_color_pick(
        &mut self,
        address: ParameterAddress,
        uv: [f32; 2],
    ) -> Result<PickRequest, String> {
        let snapshot = self.session.snapshot().ok_or("No material")?;
        if self.selected_locked() {
            return Err("Map is locked".into());
        }
        BrushSample { uv, pressure: 1.0 }
            .validate()
            .map_err(|e| e.to_string())?;
        if !snapshot
            .graph
            .material_nodes()
            .iter()
            .any(|n| n.params.color_source().is_some())
        {
            return Err("A photo source is required".into());
        }
        if !matches!(
            snapshot
                .graph
                .material_node(address.node)
                .and_then(|n| n.params.parameter(address.parameter).ok()),
            Some(ParameterValue::Color(_))
        ) {
            return Err("Not a color parameter".into());
        }
        self.inspectors.next_pick = self
            .inspectors
            .next_pick
            .checked_add(1)
            .expect("picker IDs exhausted");
        let request = PickRequest {
            token: self.inspectors.next_pick,
            generation: snapshot.generation,
            request_id: self.session.request_id(),
            document_revision: self.session.document_revision(),
            output: snapshot.graph.selected_output_ref(),
            address,
            uv,
        };
        self.inspectors.pending = Some(request.clone());
        self.inspectors.submitted = false;
        Ok(request)
    }
    pub fn complete_color_pick(&mut self, request: &PickRequest, color: [f32; 3]) -> bool {
        if self.inspectors.pending.as_ref() != Some(request) {
            return false;
        }
        self.inspectors.pending = None;
        self.inspectors.submitted = false;
        if self.selected_locked()
            || self.session.request_id() != request.request_id
            || self.session.document_revision() != request.document_revision
            || !self.session.snapshot().is_some_and(|s| {
                s.generation == request.generation
                    && s.graph.selected_output_ref() == request.output
            })
        {
            return false;
        }
        let before = self.session.snapshot().unwrap().generation;
        self.action(UiAction::Change {
            address: request.address,
            value: ParameterValue::Color(color),
        });
        self.messages.command.is_empty() && (self.session.snapshot().unwrap().generation >= before)
    }
    /// The brush on the 3D Plane: the stroke goes where the pointer ray meets
    /// the rectangle the frame drew, in the same material UVs as the 2D canvas.
    /// Alt and the middle button stay with the camera.
    pub(crate) fn plane_paint_gestures(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let Some(plane) = self.inspectors.plane else {
            return;
        };
        let active = self.session.history().active_stroke.is_some();
        if self.scripted
            || !(active
                || matches!(
                    self.active_paint_tool(),
                    Some(PaintTool::Brush | PaintTool::Eraser | PaintTool::Clone)
                ))
        {
            return;
        }
        self.inspectors.pen.observe(ui.ctx());
        let (focused, escape, position, pressed, down, released, alt) = ui.input(|i| {
            (
                i.focused,
                i.key_pressed(egui::Key::Escape),
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.modifiers.alt,
            )
        });
        if escape || !focused {
            return;
        }
        let hit = position.and_then(|pos| plane.hit(pos));
        if response.hovered()
            && !alt
            && let Some(hit) = hit
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            let painter = ui
                .painter()
                .with_clip_rect(plane.rect.intersect(ui.clip_rect()));
            let brush = self.inspectors.brush;
            for (radius, width, color) in [
                (brush.radius, 1.5, crate::theme::TEXT),
                (brush.radius * brush.hardness, 1.0, crate::theme::BACKGROUND),
            ] {
                painter.add(egui::Shape::line(
                    plane.ring(hit.plane_uv, radius),
                    egui::Stroke::new(width, color),
                ));
            }
        }
        if pressed && response.hovered() && !alt {
            if let Some(hit) = hit {
                response.request_focus();
                self.paint_at(hit.uv, PaintPhase::Begin);
            }
        } else if down
            && active
            && let Some(hit) = hit
        {
            self.paint_at(hit.uv, PaintPhase::Append);
        }
        if released && self.session.history().active_stroke.is_some() {
            self.paint_at(hit.map_or([0.0; 2], |hit| hit.uv), PaintPhase::End);
        }
    }

    pub fn viewport_gestures(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        self.inspectors.viewport = Some(rect);
        if self.trim_canvas(ui, rect) {
            return;
        }
        if self.active_paint_tool() == Some(PaintTool::Transform)
            && !crate::workspace::color_picker::eyedropper_active(ui.ctx())
        {
            self.decal_viewport_gestures(ui, rect);
            return;
        }
        let response = ui.interact(
            rect.intersect(ui.clip_rect()),
            ui.scope_id().with("source-brush"),
            egui::Sense::click_and_drag(),
        );
        let tiles = self.session.view_state().tiles;
        let canvas_uv = |p: egui::Pos2| {
            let uv = source_uv(rect, p, tiles.count)?;
            if !tiles.random_rotation {
                return Some(uv);
            }
            let position = [
                (p.x - rect.left()) / rect.width(),
                (p.y - rect.top()) / rect.height(),
            ];
            Some(texelith_gpu::compare::tile_uv(position, tiles).0)
        };
        if self.white_balance_canvas(&response, canvas_uv)
            || self.canvas_eyedropper(&response, canvas_uv)
        {
            return;
        }
        if self.scripted {
            return;
        }
        let (focused, escape, position, pressed, down, released) = ui.ctx().input(|i| {
            (
                i.focused,
                i.key_pressed(egui::Key::Escape),
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
            )
        });
        if escape || !focused {
            return;
        }
        let painting = self.active_paint_tool().is_some();
        if !painting && self.inspectors.armed.is_none() {
            if response.dragged() {
                self.preview.pan += ui.input(|i| i.pointer.delta());
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if response.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                self.preview.zoom = (self.preview.zoom * (scroll * 0.002).exp()).clamp(25., 400.);
            }
        }
        let tiles = self.session.view_state().tiles.count;
        let uv = position.and_then(|p| {
            let uv = source_uv(rect, p, tiles)?;
            let settings = self.session.view_state().tiles;
            if settings.random_rotation {
                let position = [
                    (p.x - rect.left()) / rect.width(),
                    (p.y - rect.top()) / rect.height(),
                ];
                Some(texelith_gpu::compare::tile_uv(position, settings).0)
            } else {
                Some(uv)
            }
        });
        if response.hovered() && self.inspectors.armed.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            if pressed
                && let (Some(address), Some(uv)) = (self.inspectors.armed.take(), uv)
                && let Err(e) = self.request_color_pick(address, uv)
            {
                self.messages.command = e;
            }
            return;
        }
        self.inspectors.pen.observe(ui.ctx());
        let cloning = self.active_paint_tool() == Some(PaintTool::Clone);
        if cloning
            && pressed
            && response.hovered()
            && ui.input(|i| i.modifiers.alt)
            && let Some(uv) = uv
        {
            self.inspectors.clone.set_source(uv);
            self.messages.command.clear();
        } else if painting
            && let (Some(uv), Some(pos)) = (uv, position)
            && (response.hovered() || self.session.history().active_stroke.is_some())
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            let radius = self.inspectors.brush.radius;
            let radii = rect.size() * radius / tiles.max(1) as f32;
            let painter = ui.painter().with_clip_rect(rect);
            painter.add(egui::epaint::EllipseShape::stroke(
                pos,
                radii,
                egui::Stroke::new(1.5, crate::theme::TEXT),
            ));
            painter.add(egui::epaint::EllipseShape::stroke(
                pos,
                radii * self.inspectors.brush.hardness,
                egui::Stroke::new(1.0, crate::theme::BACKGROUND),
            ));
            if pressed && response.hovered() {
                self.paint_at(uv, PaintPhase::Begin);
            } else if down && self.session.history().active_stroke.is_some() {
                self.paint_at(uv, PaintPhase::Append);
            }
        }
        if released && (painting || self.session.history().active_stroke.is_some()) {
            self.paint_at(uv.unwrap_or([0.0, 0.0]), PaintPhase::End);
        }
        if cloning && let Some([u, v]) = self.inspectors.clone.marker(uv) {
            let center = rect.min + egui::vec2(u, v) * rect.size();
            let painter = ui.painter().with_clip_rect(rect);
            for (width, color) in [(3., crate::theme::BACKGROUND), (1., crate::theme::TEXT)] {
                for arm in [egui::vec2(5., 0.), egui::vec2(0., 5.)] {
                    painter.line_segment(
                        [center - arm, center + arm],
                        egui::Stroke::new(width, color),
                    );
                }
            }
        }
    }
    pub fn inspector_parameter_rects(&self, address: ParameterAddress) -> &[egui::Rect] {
        self.inspectors
            .parameter_rects
            .iter()
            // Prefer the complete editor when Advanced also exposes a simplified key control.
            .rev()
            .find(|(a, _)| *a == address)
            .map_or(&[], |(_, rects)| rects.as_slice())
    }
    pub fn set_inspector_advanced(&mut self, open: bool) {
        self.inspectors.advanced = open;
    }
    pub(crate) fn note_inspector_evaluation(&mut self, success: bool) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let mut stack = vec![snapshot.graph.selected_output_ref().node];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(node) = snapshot.graph.material_node(id) {
                if matches!(node.params, MaterialNodeParams::HeightFromNormal { .. }) {
                    self.inspectors.quality_status = crate::inspectors::labels::text(if success {
                        "poisson-converged"
                    } else {
                        "poisson-failed"
                    });
                    return;
                }
                stack.extend(node.inputs.iter().map(|e| e.source.node));
            }
        }
        self.inspectors.quality_status = crate::inspectors::labels::text("poisson-not-run");
    }
    pub(crate) fn set_inspector_error(&mut self, error: String) {
        self.messages.command = error;
    }
    pub fn thumbnail_generation(&self, map: MapKind) -> Option<u64> {
        self.workspace.thumbnails.get(&map).map(|t| t.generation)
    }
}
impl Controls {
    pub(crate) fn paint_tools(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let selected = snapshot.graph.selected_output_ref().port.map_kind();
        if !matches!(
            selected,
            MapKind::Metallic | MapKind::Roughness | MapKind::Mask
        ) {
            return;
        }
        let has_mask = snapshot
            .graph
            .material_outputs()
            .is_some_and(|m| m.contains_key(&MapKind::Mask));
        egui::CollapsingHeader::new(crate::inspectors::labels::text("paint-mask"))
            .default_open(selected == MapKind::Mask)
            .open((selected == MapKind::Mask).then_some(true))
            .show_unindented(ui, |ui| {
                if !has_mask {
                    if ui
                        .add_enabled(
                            !self.selected_locked(),
                            egui::Button::new(crate::inspectors::labels::text("enable-mask")),
                        )
                        .clicked()
                    {
                        let (seamless, _) = crate::material_ui::options(&snapshot.graph);
                        self.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                            seamless,
                            painted_mask: true,
                        }));
                    }
                    return;
                }
                ui.add_enabled_ui(!self.selected_locked(), |ui| {
                    let mut enabled = self.active_paint_tool() == Some(PaintTool::Brush);
                    if ui
                        .checkbox(
                            &mut enabled,
                            crate::inspectors::labels::text("paint-enabled"),
                        )
                        .changed()
                    {
                        self.set_brush_enabled(enabled);
                    }
                    for (mode, key) in [
                        (texelith_core::MaskMode::Replace, "replace"),
                        (texelith_core::MaskMode::Add, "add"),
                        (texelith_core::MaskMode::Subtract, "subtract"),
                    ] {
                        ui.selectable_value(
                            &mut self.inspectors.brush.mode,
                            mode,
                            crate::inspectors::labels::text(key),
                        );
                    }
                });
                ui.small(crate::inspectors::labels::text("paint-help"));
            });
    }
}
