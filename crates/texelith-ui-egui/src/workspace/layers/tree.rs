//! Layer tree model, selection state and grouping or clipping edits.
use super::*;

pub(super) const MAX_GROUP_DEPTH: usize = 3;

/// The part of the document tree needed during layout, without copying layer
/// sources or paint strokes. The session can change as a row handles input.
pub(super) struct LayerEntry {
    pub(super) node: NodeId,
    pub(super) tag: Option<TagColour>,
    pub(super) clipped: bool,
    pub(super) children: Option<Vec<Self>>,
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

    pub(super) fn group_depth(&self) -> usize {
        self.children.as_ref().map_or(0, |children| {
            1 + children.iter().map(Self::group_depth).max().unwrap_or(0)
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct LayerLevel<'a> {
    pub(super) entries: &'a [LayerEntry],
    pub(super) parent: Option<NodeId>,
    pub(super) depth: usize,
}

impl<'a> LayerLevel<'a> {
    pub(super) fn root(entries: &'a [LayerEntry]) -> Self {
        Self {
            entries,
            parent: None,
            depth: 0,
        }
    }

    pub(super) fn find(self, node: NodeId) -> Option<LayerPosition<'a>> {
        self.entries.iter().enumerate().find_map(|(index, entry)| {
            let position = LayerPosition { level: self, index };
            if entry.node == node {
                Some(position)
            } else {
                position.children()?.find(node)
            }
        })
    }

    pub(super) fn index_of(self, node: NodeId) -> Option<usize> {
        self.entries.iter().position(|entry| entry.node == node)
    }
}

#[derive(Clone, Copy)]
pub(super) struct LayerPosition<'a> {
    pub(super) level: LayerLevel<'a>,
    pub(super) index: usize,
}

impl<'a> LayerPosition<'a> {
    pub(super) fn entry(self) -> &'a LayerEntry {
        &self.level.entries[self.index]
    }

    pub(super) fn children(self) -> Option<LayerLevel<'a>> {
        Some(LayerLevel {
            entries: self.entry().children.as_deref()?,
            parent: Some(self.entry().node),
            depth: self.level.depth + 1,
        })
    }

    pub(super) fn removal_breaks_clip(self) -> bool {
        self.index == 0 && self.level.entries.get(1).is_some_and(|entry| entry.clipped)
    }
}

#[derive(Default)]
pub(in crate::workspace) struct LayerTreeState {
    pub(super) collapsed: BTreeSet<NodeId>,
    pub(super) selected: BTreeSet<NodeId>,
    primary: Option<NodeId>,
    anchor: Option<NodeId>,
}

impl LayerTreeState {
    pub(super) fn sync_selection(&mut self, primary: Option<NodeId>) {
        if self.primary != primary {
            self.select_single(primary);
        }
    }

    pub(super) fn select_single(&mut self, node: Option<NodeId>) {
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

impl Controls {
    pub(super) fn layer_tree(&self) -> Vec<LayerEntry> {
        self.session
            .layer_document()
            .map_or_else(Vec::new, |doc| LayerEntry::read(&doc.layers.layers))
    }

    pub(super) fn layer_edit_busy(&self) -> bool {
        let history = self.session.history();
        history.active_gesture.is_some() || history.active_stroke.is_some()
    }

    pub(super) fn group_nodes(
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
    pub(super) fn group_nodes_from(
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

    pub(super) fn dispatch_group(&mut self, nodes: Vec<NodeId>) {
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

    pub(super) fn select_single_layer(&mut self, node: Option<NodeId>) {
        if self.session.view_state().selected_layer != node {
            self.action(UiAction::Request(CommandRequest::SelectLayer { node }));
        }
        if self.session.view_state().selected_layer == node {
            self.workspace.layer_tree.select_single(node);
        }
    }

    pub(super) fn select_layer_row(
        &mut self,
        position: LayerPosition<'_>,
        modifiers: egui::Modifiers,
    ) {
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
    pub(super) fn select_for_menu(&mut self, position: LayerPosition<'_>) {
        let node = position.entry().node;
        if !self.workspace.layer_tree.selected.contains(&node) {
            self.select_layer_row(position, egui::Modifiers::NONE);
        }
    }

    pub(super) fn ungroup_disabled(&self, position: LayerPosition<'_>) -> Option<&'static str> {
        if self.layer_edit_busy() {
            return Some("layer-finish-edit");
        }
        (position
            .children()
            .is_some_and(|level| level.entries.is_empty())
            && position.removal_breaks_clip())
        .then_some("layer-would-break-clip")
    }

    pub(super) fn ungroup(&mut self, node: NodeId) {
        self.action(UiAction::Request(CommandRequest::UngroupLayer { node }));
        if self.messages.command.is_empty() {
            self.workspace.layer_tree.collapsed.remove(&node);
        }
    }

    pub(super) fn clip_disabled(&self, position: LayerPosition<'_>) -> Option<&'static str> {
        if position.index == 0 {
            Some("clip-needs-layer-below")
        } else {
            self.layer_edit_busy().then_some("layer-finish-edit")
        }
    }

    pub(super) fn toggle_clip(&mut self, position: LayerPosition<'_>) {
        self.action(UiAction::Request(CommandRequest::SetClip {
            node: position.entry().node,
            clip: !position.entry().clipped,
        }));
    }
}
