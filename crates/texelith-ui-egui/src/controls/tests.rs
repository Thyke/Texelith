use super::*;

#[test]
fn scripted_smoke_input_is_independent_of_native_focus_loss() {
    for scripted in [false, true] {
        let mut controls = Controls::new(true);
        if scripted {
            controls.use_scripted_input();
        }
        let address = ParameterAddress {
            node: texelith_core::NodeId(4),
            parameter: ParameterId::Strength,
        };
        controls.action(UiAction::DragBegin { address });
        controls.action(UiAction::Change {
            address,
            value: ParameterValue::Float(3.0),
        });
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            focused: false,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| controls.show(ui));
        output.textures_delta.clear();
        assert_eq!(
            controls.session.history().active_gesture.is_some(),
            scripted
        );
        assert_eq!(
            controls.session.history().undo_entries,
            usize::from(!scripted)
        );
    }
}

#[test]
fn release_without_a_change_and_view_selection_still_request_new_renders() {
    let mut controls = Controls::new(true);
    let address = ParameterAddress {
        node: texelith_core::NodeId(4),
        parameter: ParameterId::Strength,
    };
    let generation = controls.session.snapshot().unwrap().generation;
    controls.action(UiAction::DragBegin { address });
    let dragging = controls.render_revision;
    assert_eq!(controls.render_quality, texelith_gpu::Quality::Proxy);
    controls.action(UiAction::DragRelease);
    assert!(controls.render_revision > dragging);
    assert_eq!(controls.render_quality, texelith_gpu::Quality::Full);
    assert_eq!(controls.session.snapshot().unwrap().generation, generation);
    assert_eq!(controls.session.history().undo_entries, 0);
    let released = controls.render_revision;
    controls.action(UiAction::Request(CommandRequest::SelectOutput {
        output: texelith_core::NodeId(3),
    }));
    assert!(controls.render_revision > released);
    assert_eq!(controls.session.snapshot().unwrap().generation, generation);
}

#[test]
fn command_adapter_palette_begin_focuses_parameter() {
    let mut controls = Controls::new(true);
    controls.invoke(CommandId::BeginGesture, ActionOrigin::Palette);
    assert_eq!(controls.focus, Some(CommandId::BeginGesture));
    assert!(controls.session.history().active_gesture.is_none());
}

#[test]
fn command_adapter_escape_during_egui_drag_restores_and_preserves_redo() {
    let mut controls = Controls::new(true);
    let address = ParameterAddress {
        node: texelith_core::NodeId(2),
        parameter: ParameterId::Gamma,
    };
    controls.action(UiAction::Change {
        address,
        value: ParameterValue::Float(2.0),
    });
    controls.action(UiAction::UndoShortcut);
    let ctx = egui::Context::default();
    let frame = |controls: &mut Controls, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| controls.show(ui));
        output.textures_delta.clear();
    };
    frame(&mut controls, vec![]);
    let rect = controls.slider_rect.unwrap();
    let start = egui::pos2(rect.left() + 30.0, rect.center().y);
    let end = egui::pos2(rect.left() + 90.0, rect.center().y);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(
        &mut controls,
        vec![egui::Event::PointerMoved(start), button(start, true)],
    );
    frame(&mut controls, vec![egui::Event::PointerMoved(end)]);
    assert!(controls.session.history().active_gesture.is_some());
    frame(
        &mut controls,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    frame(&mut controls, vec![button(end, false)]);
    let value = controls
        .session
        .snapshot()
        .unwrap()
        .graph
        .node(address.node)
        .unwrap()
        .params
        .parameter(address.parameter)
        .unwrap();
    assert_eq!(value, 1.0);
    assert_eq!(controls.session.history().undo_entries, 0);
    assert_eq!(controls.session.history().redo_entries, 1);
    assert!(controls.session.history().active_gesture.is_none());
}

struct DragHarness {
    controls: Controls,
    ctx: egui::Context,
    pointer: egui::Pos2,
}

impl DragHarness {
    fn new() -> Self {
        let mut harness = Self {
            controls: Controls::new(true),
            ctx: egui::Context::default(),
            pointer: egui::Pos2::ZERO,
        };
        harness.frame(vec![], egui::Modifiers::NONE);
        harness
    }

    fn address(&self) -> ParameterAddress {
        ParameterAddress {
            node: texelith_core::NodeId(2),
            parameter: ParameterId::Gamma,
        }
    }

    fn value(&self) -> f32 {
        let address = self.address();
        self.controls
            .session
            .snapshot()
            .unwrap()
            .graph
            .node(address.node)
            .unwrap()
            .params
            .parameter(address.parameter)
            .unwrap()
    }

    fn frame(&mut self, mut events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| self.controls.show(ui));
        output.textures_delta.clear();
    }

    fn button(&mut self, pressed: bool) {
        self.frame(
            vec![egui::Event::PointerButton {
                pos: self.pointer,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        );
    }

    fn begin(&mut self) {
        let rect = self.controls.slider_rect.unwrap();
        self.pointer = egui::pos2(rect.left() + 30.0, rect.center().y);
        self.frame(
            vec![egui::Event::PointerMoved(self.pointer)],
            egui::Modifiers::NONE,
        );
        self.button(true);
        self.move_by(40.0);
        assert!(self.controls.session.history().active_gesture.is_some());
    }

    fn move_by(&mut self, dx: f32) {
        self.pointer.x += dx;
        self.frame(
            vec![egui::Event::PointerMoved(self.pointer)],
            egui::Modifiers::NONE,
        );
    }

    fn key(&mut self, key: egui::Key, command: bool) {
        let modifiers = egui::Modifiers {
            ctrl: command,
            command,
            ..Default::default()
        };
        self.frame(
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );
    }

    fn assert_interruption_survives_release(&mut self, value: f32, undo: usize, redo: usize) {
        let generation = self.controls.session.snapshot().unwrap().generation;
        for step in 0..5 {
            assert_eq!(self.value(), value, "step {step}");
            let history = self.controls.session.history();
            assert_eq!(history.undo_entries, undo, "step {step}");
            assert_eq!(history.redo_entries, redo, "step {step}");
            assert!(history.active_gesture.is_none(), "step {step}");
            assert_eq!(
                self.controls.session.snapshot().unwrap().generation,
                generation
            );
            match step {
                0 | 3 => self.frame(vec![], egui::Modifiers::NONE),
                1 => self.move_by(15.0),
                2 => self.button(false),
                _ => {}
            }
        }
        // Suppression ends with this interaction; a fresh drag still commits once.
        self.begin();
        self.move_by(10.0);
        self.button(false);
        assert_eq!(self.controls.session.history().undo_entries, undo + 1);
        assert_eq!(self.controls.session.history().redo_entries, 0);
        assert_ne!(self.value(), value);
        assert!(self.controls.session.history().active_gesture.is_none());
    }
}

#[test]
fn command_adapter_undo_mid_drag_ignores_held_pointer_until_release() {
    let mut harness = DragHarness::new();
    harness.begin();
    assert_ne!(harness.value(), 1.0);
    harness.key(egui::Key::Z, true);
    harness.assert_interruption_survives_release(1.0, 0, 1);
}

#[test]
fn completed_import_mid_drag_suppresses_old_pointer_in_the_new_document() {
    let mut harness = DragHarness::new();
    harness.begin();
    harness.controls.open_image("replacement.png".into());
    let Effect::LoadImage { token, .. } = harness.controls.take_effects().remove(0) else {
        panic!("expected load")
    };
    harness
        .controls
        .complete_import(
            token,
            SourceDescriptor {
                content_hash: [2; 32],
                extent: Extent {
                    width: 4,
                    height: 4,
                },
                interpretation: InputInterpretation::LinearHeight,
            },
        )
        .unwrap();
    harness.assert_interruption_survives_release(1.0, 0, 0);
}

#[test]
fn command_adapter_redo_mid_drag_ignores_held_pointer_until_release() {
    let mut harness = DragHarness::new();
    harness.begin();
    let dragged = harness.value();
    harness.key(egui::Key::Z, true);
    // Redo is available after Undo terminates the gesture, while the same
    // physical drag is still held. It must not be overwritten by that drag.
    harness.key(egui::Key::Y, true);
    harness.assert_interruption_survives_release(dragged, 1, 0);
}

#[test]
fn command_adapter_redo_ends_net_zero_drag_without_reapplying_pointer_value() {
    let mut harness = DragHarness::new();
    harness.begin();
    let dragged = harness.value();
    harness.button(false);
    harness.controls.action(UiAction::Change {
        address: harness.address(),
        value: ParameterValue::Float(2.0),
    });
    harness.controls.action(UiAction::UndoShortcut);
    harness.begin();
    assert_eq!(harness.value(), dragged);
    assert_eq!(harness.controls.session.history().redo_entries, 1);
    // Core permits redo during an active net-zero gesture.
    harness.key(egui::Key::Y, true);
    harness.assert_interruption_survives_release(2.0, 2, 0);
}

#[test]
fn command_adapter_escape_mid_drag_ignores_held_pointer_until_release() {
    let mut harness = DragHarness::new();
    harness.controls.action(UiAction::Change {
        address: harness.address(),
        value: ParameterValue::Float(2.0),
    });
    harness.controls.action(UiAction::UndoShortcut);
    harness.begin();
    harness.key(egui::Key::Escape, false);
    harness.assert_interruption_survives_release(1.0, 0, 1);
}

#[test]
fn command_adapter_palette_cancel_mid_drag_ignores_held_pointer_until_release() {
    let mut harness = DragHarness::new();
    harness.begin();
    harness
        .controls
        .invoke(CommandId::CancelGesture, ActionOrigin::Palette);
    harness.assert_interruption_survives_release(1.0, 0, 0);
}
