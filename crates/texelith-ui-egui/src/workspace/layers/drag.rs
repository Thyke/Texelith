//! Layer drag and drop: payload, drop placement and the move command.
use super::*;

impl Controls {
    pub(super) fn layer_drag(
        &self,
        response: &egui::Response,
    ) -> Option<std::sync::Arc<LayerDrag>> {
        response.dnd_hover_payload::<LayerDrag>().filter(|drag| {
            drag.document_revision == self.session.document_revision() && !self.layer_edit_busy()
        })
    }

    pub(super) fn layer_drop(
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
}

/// The target index is measured after the source has been removed.
pub(super) fn layer_move(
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
pub(super) enum DropPlacement {
    Above,
    Below,
    Into,
}

pub(super) fn drop_on_layer(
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

pub(super) struct LayerDrag {
    pub(super) node: NodeId,
    pub(super) document_revision: u64,
}
