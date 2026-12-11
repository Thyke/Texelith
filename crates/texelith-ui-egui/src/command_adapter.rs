use texelith_core::{
    CommandId, CommandRequest, GestureId, MaskItemEdit, MaskItemKind, NodeId, ParameterAddress,
    ParameterValue, Session, StrokeId, command_descriptors,
};

#[derive(Clone, Copy, Debug)]
pub enum ActionOrigin {
    Menu,
    Palette,
}
#[derive(Clone, Debug)]
pub enum UiAction {
    DragBegin {
        address: ParameterAddress,
    },
    Change {
        address: ParameterAddress,
        value: ParameterValue,
    },
    /// A slider drag on one mask item opens a gesture that its `MaskItemSet`
    /// updates share; `DragRelease` commits it as one history entry.
    MaskItemDragBegin {
        node: NodeId,
        id: u64,
    },
    MaskItemSet {
        node: NodeId,
        id: u64,
        kind: MaskItemKind,
    },
    DragRelease,
    Escape,
    FocusLost,
    UndoShortcut,
    RedoShortcut,
    Invoke {
        origin: ActionOrigin,
        id: CommandId,
    },
    Request(CommandRequest),
}
#[derive(Clone, Debug)]
pub struct PaletteEntry {
    pub id: CommandId,
    pub label: String,
    pub enabled: bool,
}
#[derive(Clone, Default)]
pub struct CommandAdapter {
    active: Option<(GestureId, ParameterAddress)>,
    /// The open mask item gesture; exclusive with `active`.
    item: Option<(GestureId, NodeId, u64)>,
    stroke: Option<StrokeId>,
    next: u64,
}
impl CommandAdapter {
    pub(crate) fn active_address(&self) -> Option<ParameterAddress> {
        self.active.map(|(_, address)| address)
    }

    /// The mask item whose slider gesture is open.
    pub(crate) fn item_gesture(&self) -> Option<(NodeId, u64)> {
        self.item.map(|(_, node, id)| (node, id))
    }

    fn next_gesture(&mut self) -> GestureId {
        self.next = self.next.checked_add(1).expect("gesture IDs exhausted");
        GestureId(self.next)
    }

    fn open_gesture(&mut self) -> Option<GestureId> {
        self.active
            .take()
            .map(|(gesture, _)| gesture)
            .or_else(|| self.item.take().map(|(gesture, ..)| gesture))
    }

    pub fn handle(&mut self, action: UiAction) -> Vec<CommandRequest> {
        match action {
            UiAction::MaskItemDragBegin { node, id }
                if self.active.is_none() && self.item.is_none() =>
            {
                let gesture = self.next_gesture();
                self.item = Some((gesture, node, id));
                vec![CommandRequest::EditMaskItem {
                    node,
                    edit: MaskItemEdit::BeginGesture { id, gesture },
                }]
            }
            UiAction::MaskItemSet { node, id, kind } => vec![CommandRequest::EditMaskItem {
                node,
                edit: MaskItemEdit::Set {
                    id,
                    kind,
                    gesture: self
                        .item
                        .filter(|&(_, n, i)| n == node && i == id)
                        .map(|(gesture, ..)| gesture),
                },
            }],
            UiAction::DragBegin { address } if self.active.is_none() && self.item.is_none() => {
                let gesture = self.next_gesture();
                self.active = Some((gesture, address));
                vec![CommandRequest::BeginGesture { gesture, address }]
            }
            UiAction::Change {
                address,
                value: ParameterValue::Solid(values),
            } => vec![CommandRequest::SetBaseSolid {
                values,
                gesture: self.active.filter(|(_, a)| *a == address).map(|(g, _)| g),
            }],
            UiAction::Change { address, value } => vec![CommandRequest::SetParameter {
                address,
                value,
                gesture: self.active.filter(|(_, a)| *a == address).map(|(g, _)| g),
            }],
            UiAction::DragRelease
            | UiAction::Invoke {
                id: CommandId::CommitGesture,
                ..
            } => self
                .open_gesture()
                .map(|gesture| CommandRequest::CommitGesture { gesture })
                .into_iter()
                .collect(),
            UiAction::FocusLost if self.stroke.is_some() => vec![CommandRequest::CommitStroke {
                stroke_id: self.stroke.take().unwrap(),
            }],
            UiAction::Escape if self.stroke.is_some() => vec![CommandRequest::CancelStroke {
                stroke_id: self.stroke.take().unwrap(),
            }],
            UiAction::FocusLost => self
                .open_gesture()
                .map(|gesture| CommandRequest::CommitGesture { gesture })
                .into_iter()
                .collect(),
            UiAction::Escape
            | UiAction::Invoke {
                id: CommandId::CancelGesture,
                ..
            } => self
                .open_gesture()
                .map(|gesture| CommandRequest::CancelGesture { gesture })
                .into_iter()
                .collect(),
            UiAction::UndoShortcut
            | UiAction::Invoke {
                id: CommandId::Undo,
                ..
            } => {
                self.active = None;
                self.item = None;
                vec![CommandRequest::Undo]
            }
            UiAction::RedoShortcut
            | UiAction::Invoke {
                id: CommandId::Redo,
                ..
            } => {
                self.active = None;
                self.item = None;
                vec![CommandRequest::Redo]
            }
            UiAction::Invoke {
                id: CommandId::RequestExport,
                ..
            } => vec![CommandRequest::RequestExport {}],
            UiAction::Request(request) => vec![request],
            UiAction::Invoke {
                id: CommandId::SendToMix,
                ..
            } => vec![CommandRequest::SendToMix {}],
            UiAction::Invoke {
                id: CommandId::BatchStart,
                ..
            } => vec![CommandRequest::BatchStart {}],
            UiAction::Invoke {
                id: CommandId::BatchCancel,
                ..
            } => vec![CommandRequest::BatchCancel {}],
            UiAction::Invoke {
                id: CommandId::BatchRetryFailed,
                ..
            } => vec![CommandRequest::BatchRetryFailed {}],
            _ => vec![],
        }
    }
    pub fn sync(&mut self, session: &Session) {
        self.stroke = session.history().active_stroke;
        if session.history().active_gesture != self.active.map(|(id, _)| id) {
            self.active = None;
        }
        if session.history().active_gesture != self.item.map(|(id, ..)| id) {
            self.item = None;
        }
    }
    pub fn palette(&self, session: &Session) -> Vec<PaletteEntry> {
        command_descriptors()
            .iter()
            .zip(session.availability())
            .map(|(d, a)| PaletteEntry {
                id: d.id,
                label: crate::input_locale::labels::command(d.id),
                enabled: a.enabled,
            })
            .collect()
    }
}
