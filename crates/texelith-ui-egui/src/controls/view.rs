//! Viewport, mask view and blend view state kept in step with the session.
use super::*;

impl Controls {
    /// A flat diagnostic view of a layer: its mask or its blend weight.
    pub(crate) fn mask_view_active(&self) -> bool {
        (self.mask_view.is_some() || self.blend_view.is_some())
            && self.session.view_state().selected_layer.is_some()
    }

    /// The blend diagnostic belongs to the selected material layer.
    pub(crate) fn sync_blend_view(&mut self) {
        let Some(layer) = self.blend_view else {
            return;
        };
        let valid = self.session.view_state().selected_layer == Some(layer)
            && self.layer_properties_available()
            && self.session.snapshot().is_some_and(|snapshot| {
                snapshot
                    .graph
                    .material_node(layer)
                    .is_some_and(|node| node.has_output(texelith_core::OutputPort::BlendMask))
            });
        if !valid {
            self.blend_view = None;
        }
    }

    pub(crate) fn map_under_mask(&self, output: OutputRef) -> MapKind {
        self.mask_view
            .filter(|(mask, _)| *mask == output)
            .map_or_else(|| output.port.map_kind(), |(_, map)| map)
    }

    pub(crate) fn reset_viewport_inspection(&mut self) {
        self.mask_view = None;
        self.blend_view = None;
        self.preview.inspect_map = None;
        self.preview.navigation = Default::default();
    }

    pub(crate) fn project_snapshot(&self) -> Option<EvaluationSnapshot> {
        let snapshot = self.session.snapshot()?;
        let Some((mask, map)) = self.mask_view else {
            return Some(snapshot);
        };
        if snapshot.graph.selected_output_ref() != mask {
            return Some(snapshot);
        }
        // The layer selection is transient. Save the named map beneath the mask view.
        let mut project = Session::from_snapshot(snapshot);
        project
            .dispatch(CommandRequest::SelectMap { map })
            .ok()
            .and_then(|outcome| outcome.snapshot)
            .or_else(|| project.snapshot())
    }

    pub(crate) fn select_mask_view(&mut self, output: OutputRef) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let previous = snapshot.graph.selected_output_ref();
        if previous == output {
            return;
        }
        self.action(UiAction::Request(CommandRequest::SelectOutput {
            output: output.node,
        }));
        if self.messages.command.is_empty() {
            self.mask_view = Some((output, previous.port.map_kind()));
        }
    }

    /// Leave the mask view `select_mask_view` opened and show the map that was
    /// selected before it, unless something else is selected by now.
    pub(crate) fn end_mask_view(&mut self) {
        let Some((output, map)) = self.mask_view.take() else {
            return;
        };
        if self.session.snapshot().is_some_and(|snapshot| {
            snapshot.graph.selected_output_ref() == output
                && snapshot
                    .graph
                    .material_outputs()
                    .is_some_and(|maps| maps.contains_key(&map))
        }) {
            self.action(UiAction::Request(CommandRequest::SelectMap { map }));
        }
    }

    pub(super) fn restore_map_if_mask_view_ended(&mut self) {
        let Some((output, previous_map)) = self.mask_view else {
            return;
        };
        let Some(snapshot) = self.session.snapshot() else {
            self.mask_view = None;
            return;
        };
        let graph = &snapshot.graph;
        let selected_mask = self
            .session
            .view_state()
            .selected_layer
            .filter(|&layer| !self.is_mix_base(layer))
            .and_then(|layer| graph.layer_mask_output(layer));
        if selected_mask == Some(output) && graph.selected_output_ref() == output {
            return;
        }
        self.mask_view = None;
        if graph
            .material_outputs()
            .is_some_and(|maps| maps.contains_key(&previous_map))
        {
            self.action(UiAction::Request(CommandRequest::SelectMap {
                map: previous_map,
            }));
        }
    }
}
