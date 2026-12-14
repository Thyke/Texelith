//! Keeps the mask paint target and mask view in step with the selection.
use super::*;

impl Controls {
    /// The selected layer's open mask row, when it is a Paint component: the
    /// brush and the eraser paint it.
    pub(crate) fn mask_paint_target(&self) -> Option<(NodeId, u64)> {
        let view = self.session.view_state();
        let node = self.workspace.mix.mask_view?;
        if !self.layer_properties_available() || view.selected_layer != Some(node) {
            return None;
        }
        let item = self.workspace.mix.mask_item?;
        let document = self.session.layer_document()?;
        let stack = document.layers.layer(LayerId(node.0))?.mask.as_ref()?;
        stack.paint_node(item).map(|_| (node, item))
    }

    /// Entering a Paint row picks the brush and shows the layer's mask in the
    /// viewport; leaving it puts the tool down and restores the map.
    pub(crate) fn sync_mask_paint(&mut self) {
        let target = self.mask_paint_target();
        let previous = self.workspace.mix.mask_paint;
        if target == previous {
            return;
        }
        self.workspace.mix.mask_paint = target;
        let same_layer = matches!((previous, target), (Some((a, _)), Some((b, _))) if a == b);
        if !same_layer && std::mem::take(&mut self.workspace.mix.mask_paint_view) {
            self.end_mask_view();
        }
        let Some((node, _)) = target else {
            if matches!(
                self.inspectors.paint_tool,
                Some(PaintTool::Brush | PaintTool::Eraser | PaintTool::Fill)
            ) {
                self.set_paint_tool(None);
            }
            return;
        };
        if !same_layer
            && let Some(snapshot) = self.session.snapshot()
            && let Some(output) = snapshot.graph.layer_mask_output(node)
            && snapshot.graph.selected_output_ref() != output
        {
            self.select_mask_view(output);
            self.workspace.mix.mask_paint_view = self.messages.command.is_empty();
        }
        if !matches!(
            self.active_paint_tool(),
            Some(PaintTool::Brush | PaintTool::Eraser | PaintTool::Fill)
        ) {
            self.set_paint_tool(Some(PaintTool::Brush));
        }
    }

    /// The selected layer, in Mix, when it can carry a mask.
    pub(crate) fn paint_mask_layer(&self) -> Option<NodeId> {
        let view = self.session.view_state();
        if !self.layer_properties_available() {
            return None;
        }
        let node = view.selected_layer?;
        let layer = self
            .session
            .layer_document()?
            .layers
            .layer(LayerId(node.0))?;
        (!matches!(layer.kind, LayerKind::Paint { .. })).then_some(node)
    }

    /// N and Alt+N: add a white or black Paint component to the selected
    /// layer's mask (creating the mask), open it and pick the brush.
    pub(crate) fn add_paint_mask(&mut self, white: bool) {
        if !self.layer_properties_available() {
            return;
        }
        let Some(node) = self.paint_mask_layer() else {
            self.messages.command = label("mask-paint-needs-layer");
            return;
        };
        let history = self.session.history();
        if history.active_gesture.is_some() || history.active_stroke.is_some() {
            return;
        }
        let items = self.mask_items(node);
        let id = items.iter().map(|item| item.id).max().map_or(1, |m| m + 1);
        let first = !items
            .iter()
            .any(|item| matches!(item.kind, MaskItemKind::Component { .. }));
        self.mask_edit(
            node,
            MaskItemEdit::Add {
                id,
                index: items.len(),
                kind: paint_component(white, first),
            },
        );
        if self.messages.command.is_empty() {
            self.workspace.inspector_open = Some(true);
            self.open_mask_view(node);
            self.workspace.mix.mask_item = Some(id);
            self.sync_mask_paint();
        }
    }

    /// The mask view belongs to the selected layer and ends with its mask.
    pub(super) fn sync_mask_view(&mut self) {
        let selected = self.session.view_state().selected_layer;
        if let Some(open) = self.workspace.mix.mask_view
            && (selected != Some(open)
                || self.is_mix_base(open)
                || !has_layer_mask(&self.session, open))
        {
            self.workspace.mix.mask_view = None;
        }
        if self.workspace.mix.mask_view.is_none() {
            self.workspace.mix.mask_item = None;
        }
    }

    /// Select the layer and show its mask in the Properties area.
    pub(in crate::workspace) fn open_mask_view(&mut self, node: NodeId) {
        if self.is_mix_base(node) {
            return;
        }
        if self.session.view_state().selected_layer != Some(node) {
            self.action(UiAction::Request(CommandRequest::SelectLayer {
                node: Some(node),
            }));
        }
        if self.session.view_state().selected_layer == Some(node) {
            self.workspace.mix.mask_view = Some(node);
        }
    }

    /// "+ Mask": add the mask, then show it.
    pub(in crate::workspace) fn add_mask_and_open(&mut self, node: NodeId) {
        self.action(UiAction::Request(CommandRequest::AddMask { node }));
        if self.messages.command.is_empty() {
            self.open_mask_view(node);
        }
    }
}
