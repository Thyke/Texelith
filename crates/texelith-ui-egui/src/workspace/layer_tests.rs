use super::{layers, studio};
use crate::{
    command_adapter::UiAction,
    controls::{Controls, LayerPhotoKind},
    inspectors::{PaintPhase, PaintTool},
};
use texelith_core::*;

fn material() -> Controls {
    let mut c = Controls::new_material();
    c.open_image("paint-fixture.png".into());
    let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
        panic!("import")
    };
    c.complete_import(
        token,
        SourceDescriptor {
            content_hash: [3; 32],
            extent: Extent {
                width: 231,
                height: 137,
            },
            interpretation: InputInterpretation::SrgbPhoto,
        },
    )
    .unwrap();
    c.action(UiAction::Request(CommandRequest::SetWorkspace {
        mode: WorkspaceMode::Paint,
    }));
    c
}

fn add(c: &mut Controls) -> NodeId {
    c.add_paint_layer();
    assert!(c.messages.command.is_empty(), "{}", c.messages.command);
    assert_eq!(c.active_paint_tool(), Some(PaintTool::Brush));
    c.session.view_state().selected_layer.unwrap()
}

struct PaintLayers {
    controls: Controls,
    context: egui::Context,
}

impl PaintLayers {
    fn new() -> Self {
        let context = egui::Context::default();
        studio::theme(&context);
        Self {
            controls: material(),
            context,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.controls.workspace.layout = Default::default();
        let mut output = self.context.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(360., 600.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                self.controls.global_input(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| self.controls.show_layers(ui));
            },
        );
        output.textures_delta.clear();
    }

    fn click(&mut self, pos: egui::Pos2, modifiers: egui::Modifiers) {
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                },
            ]);
        }
        self.frame(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
    }

    fn select(&mut self, node: NodeId, modifiers: egui::Modifiers) {
        self.click(
            self.controls.workspace.layout.layer_rows[&Some(node)].center(),
            modifiers,
        );
    }
}

#[test]
fn group_adjacent_paint_rows_and_restore_them_with_one_undo() {
    use egui::Modifiers;

    let mut panel = PaintLayers::new();
    let bottom = add(&mut panel.controls);
    let top = add(&mut panel.controls);
    panel.frame(vec![]);
    panel.select(bottom, Modifiers::NONE);
    panel.select(top, Modifiers::CTRL);
    assert_eq!(
        panel.controls.session.view_state().selected_layer,
        Some(top)
    );
    let before = panel.controls.session.history().undo_entries;
    let revision = panel.controls.render_revision;
    let (button, enabled) = panel.controls.workspace.layout.group_layers.unwrap();
    assert!(enabled);
    panel.click(button.center(), Modifiers::NONE);

    let session = &panel.controls.session;
    let root = &session.layer_document().unwrap().layers.layers;
    let [group] = root.as_slice() else {
        panic!("expected one group");
    };
    assert_eq!(session.view_state().selected_layer, Some(group.id.node()));
    let LayerKind::Group { children } = &group.kind else {
        panic!("expected group children");
    };
    assert_eq!(
        children
            .iter()
            .map(|child| child.id.node())
            .collect::<Vec<_>>(),
        [bottom, top]
    );
    assert_eq!(session.history().undo_entries, before + 1);
    assert_eq!(panel.controls.render_revision, revision + 1);
    assert!(
        !panel.controls.workspace.layout.property_sections[2]
            .unwrap()
            .1
    );
    panel.controls.action(UiAction::UndoShortcut);
    assert_eq!(panel.controls.session.history().undo_entries, before);
    assert_eq!(
        layer_stack(&panel.controls.session.snapshot().unwrap().graph),
        [bottom, top]
    );
}

#[test]
fn group_rejects_gaps_and_accepts_a_shift_range() {
    use egui::{Event, Key, Modifiers};

    let mut panel = PaintLayers::new();
    let bottom = add(&mut panel.controls);
    add(&mut panel.controls);
    let top = add(&mut panel.controls);
    panel.frame(vec![]);
    panel.select(bottom, Modifiers::NONE);
    panel.select(top, Modifiers::CTRL);
    let before = panel.controls.session.history().undo_entries;
    let (button, enabled) = panel.controls.workspace.layout.group_layers.unwrap();
    assert!(!enabled);
    panel.click(button.center(), Modifiers::NONE);
    assert_eq!(panel.controls.session.history().undo_entries, before);
    assert!(panel.controls.messages.command.is_empty());

    panel.select(bottom, Modifiers::NONE);
    panel.select(top, Modifiers::SHIFT);
    assert!(panel.controls.workspace.layout.group_layers.unwrap().1);
    let shortcut = |shift| Event::Key {
        key: Key::G,
        physical_key: Some(Key::G),
        repeat: false,
        pressed: true,
        modifiers: Modifiers {
            shift,
            ..Modifiers::CTRL
        },
    };
    panel.frame(vec![shortcut(false)]);
    assert_eq!(panel.controls.session.history().undo_entries, before + 1);
    panel.frame(vec![Event::Key {
        key: Key::G,
        physical_key: Some(Key::G),
        repeat: false,
        pressed: false,
        modifiers: Modifiers::NONE,
    }]);
    panel.frame(vec![shortcut(true)]);
    assert_eq!(panel.controls.session.history().undo_entries, before + 2);
    assert_eq!(
        panel
            .controls
            .session
            .layer_document()
            .unwrap()
            .layers
            .layers
            .len(),
        3
    );
}

pub(super) fn complete_test_decal(c: &mut Controls, hash: u8) -> NodeId {
    let Some(Effect::LoadDecalImage { token, .. }) = c
        .take_effects()
        .into_iter()
        .find(|effect| matches!(effect, Effect::LoadDecalImage { .. }))
    else {
        panic!("expected decal image load");
    };
    c.complete_layer_photo(
        LayerPhotoKind::Decal,
        token,
        SourceDescriptor {
            content_hash: [hash; 32],
            extent: Extent::new(48, 32).unwrap(),
            interpretation: InputInterpretation::SrgbPhoto,
        },
    )
    .unwrap();
    c.session.view_state().selected_layer.unwrap()
}

#[test]
fn decal_gizmo_moves_scales_rotates_and_cancels_with_one_undo_per_drag() {
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, vec2};
    let mut c = material();
    c.request_layer_photo(LayerPhotoKind::Decal, "stamp.png".into(), None);
    let node = complete_test_decal(&mut c, 34);
    let ctx = egui::Context::default();
    let rect = Rect::from_min_size(Pos2::new(80., 80.), vec2(400., 400.));
    let history = c.session.history().undo_entries;
    let draw = |c: &mut Controls, modifiers, mut events: Vec<Event>| {
        events.insert(0, Event::ModifiersChanged(modifiers));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(560., 560.))),
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                c.global_input(ui.ctx());
                c.viewport_gestures(ui, rect);
            },
        );
        output.textures_delta.clear();
    };
    let numbers = |c: &Controls| {
        let s = c.session.snapshot().unwrap();
        let d = crate::test_support::layers::compiled_decal(&s.graph, node).unwrap();
        (d.center, d.size, d.rotation)
    };
    let button = |pos, pressed, modifiers| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    };
    let start = |c: &mut Controls, from, modifiers| {
        draw(c, modifiers, vec![Event::PointerMoved(from)]);
        draw(c, modifiers, vec![button(from, true, modifiers)]);
        assert!(c.session.history().active_gesture.is_some());
    };
    let finish = |c: &mut Controls, to, modifiers| {
        draw(c, modifiers, vec![Event::PointerMoved(to)]);
        draw(c, modifiers, vec![button(to, false, modifiers)]);
        assert_eq!(c.session.history().undo_entries, history + 1);
        assert!(c.session.history().active_gesture.is_none());
    };
    let (center, size, angle) = numbers(&c);
    let center_at = rect.center();
    let corner = center_at + rect.size() * egui::Vec2::from(size) / 2.;
    let none = Modifiers::NONE;
    start(&mut c, center_at, none);
    finish(&mut c, center_at + vec2(40., -24.), none);
    let (moved, _, _) = numbers(&c);
    assert!((moved[0] - center[0] - 0.10).abs() < 1e-5);
    assert!((moved[1] - center[1] + 0.06).abs() < 1e-5);
    c.action(UiAction::UndoShortcut);
    assert_eq!(numbers(&c), (center, size, angle));

    let ratio = size[0] / size[1];
    let shift = Modifiers {
        shift: true,
        ..none
    };
    for modifiers in [none, shift, Modifiers { alt: true, ..none }] {
        start(&mut c, corner, modifiers);
        finish(&mut c, corner + vec2(32., 0.), modifiers);
        let (new_center, resized, _) = numbers(&c);
        assert_eq!(
            (resized[0] / resized[1] - ratio).abs() > 1e-4,
            modifiers.shift
        );
        for axis in 0..2 {
            let expected = if modifiers.alt {
                center[axis]
            } else {
                center[axis] + (resized[axis] - size[axis]) / 2.
            };
            assert!((new_center[axis] - expected).abs() < 1e-5);
        }
        c.action(UiAction::UndoShortcut);
    }

    let radius = rect.height() * size[1] / 2. + 24.;
    let rotate = center_at - vec2(0., radius);
    let radians = 24_f32.to_radians();
    start(&mut c, rotate, shift);
    finish(
        &mut c,
        center_at + vec2(radians.sin(), -radians.cos()) * radius,
        shift,
    );
    assert!((numbers(&c).2.to_degrees() - 30.).abs() < 1e-4);
    c.action(UiAction::UndoShortcut);

    start(&mut c, center_at, none);
    let to = center_at + vec2(40., 40.);
    draw(&mut c, none, vec![Event::PointerMoved(to)]);
    assert_ne!(numbers(&c).0, center);
    draw(
        &mut c,
        none,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: none,
        }],
    );
    draw(&mut c, none, vec![button(to, false, none)]);
    assert_eq!(numbers(&c), (center, size, angle));
    assert_eq!(c.session.history().undo_entries, history);

    let mut tiles = Tiles {
        count: 2,
        ..Default::default()
    };
    c.action(UiAction::Request(CommandRequest::SetTiles { tiles }));
    let tiled_center = rect.min + rect.size() * vec2(0.25, 0.75);
    start(&mut c, tiled_center, none);
    finish(&mut c, tiled_center + vec2(120., 0.), none);
    assert!((numbers(&c).0[0] - center[0] - 0.6).abs() < 1e-5);
    c.action(UiAction::UndoShortcut);

    tiles.random_rotation = true;
    c.action(UiAction::Request(CommandRequest::SetTiles { tiles }));
    draw(&mut c, none, vec![Event::PointerMoved(tiled_center)]);
    draw(&mut c, none, vec![button(tiled_center, true, none)]);
    assert!(c.session.history().active_gesture.is_none());
    draw(&mut c, none, vec![button(tiled_center, false, none)]);
    assert_eq!(numbers(&c), (center, size, angle));
    assert_eq!(
        c.paint_status(),
        Some(super::labels::text("transform-random-rotation"))
    );
}

fn frame(c: &mut Controls, ctx: &egui::Context, size: egui::Vec2, events: Vec<egui::Event>) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| c.show(ui),
    );
    output.textures_delta.clear();
}

fn text_position(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
    match shape {
        egui::epaint::Shape::Text(text) if text.galley.text() == label => {
            Some(text.visual_bounding_rect().center())
        }
        egui::epaint::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_position(s, label)),
        _ => None,
    }
}

#[test]
fn blend_picker_requires_a_selected_layer_and_sends_one_parameter_edit() {
    let mut c = material();
    let ctx = egui::Context::default();
    studio::theme(&ctx);
    let draw = |c: &Controls, events| {
        let mut response = None;
        let mut requests = Vec::new();
        let selection = c.session.view_state().selected_layer.map(|node| {
            let snapshot = c.session.snapshot().unwrap();
            (
                node,
                crate::test_support::layers::compiled_paint(&snapshot.graph, node)
                    .unwrap()
                    .blend,
            )
        });
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640., 480.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let picker = layers::blend_picker(ui, selection);
                requests.extend(picker.inner);
                response = Some(picker.response);
            },
        );
        output.textures_delta.clear();
        (response.unwrap(), requests, output)
    };
    let click = |c: &Controls, pos| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, mut requests, _) = draw(c, vec![egui::Event::PointerMoved(pos), button(true)]);
        let (_, released, output) = draw(c, vec![button(false)]);
        requests.extend(released);
        (requests, output)
    };

    let (disabled, _, _) = draw(&c, vec![]);
    assert!(!disabled.enabled());
    assert!(click(&c, disabled.rect.center()).0.is_empty());
    assert!(!egui::ComboBox::is_open(&ctx, disabled.id));

    let node = add(&mut c);
    let before = c.session.history().undo_entries;
    let (enabled, _, _) = draw(&c, vec![]);
    assert!(enabled.enabled());
    assert!(click(&c, enabled.rect.center()).0.is_empty());
    assert!(egui::ComboBox::is_open(&ctx, enabled.id));
    let (_, _, menu) = draw(&c, vec![]);
    let multiply = super::labels::text("blend-multiply");
    let position = menu
        .shapes
        .iter()
        .find_map(|s| text_position(&s.shape, &multiply))
        .expect("Multiply menu item");
    let (requests, _) = click(&c, position);
    assert_eq!(
        requests,
        [CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::LayerBlend,
            },
            value: ParameterValue::LayerBlend(LayerBlend::Multiply),
            gesture: None,
        }]
    );
    for request in requests {
        c.action(UiAction::Request(request));
    }
    assert_eq!(c.session.history().undo_entries, before + 1);
    let snapshot = c.session.snapshot().unwrap();
    assert_eq!(
        crate::test_support::layers::compiled_paint(&snapshot.graph, node)
            .unwrap()
            .blend,
        LayerBlend::Multiply
    );
    assert!(draw(&c, vec![]).1.is_empty());
}

#[test]
fn brush_paints_selected_channels_live_and_commits_once() {
    let mut c = material();
    let node = add(&mut c);
    assert_eq!(layer_stack(&c.session.snapshot().unwrap().graph), [node]);
    let before = c.session.history().undo_entries;
    let revision = c.render_revision;
    c.inspectors.paint.roughness_on = true;
    c.inspectors.paint.roughness = 0.72;
    c.paint_at([0.2, 0.3], PaintPhase::Begin);
    assert!(c.render_revision > revision);
    c.paint_at([0.5, 0.3], PaintPhase::Append);
    let during = c.session.snapshot().unwrap();
    let layer = crate::test_support::layers::compiled_paint(&during.graph, node).unwrap();
    assert_eq!(layer.strokes.len(), 1);
    assert!(layer.strokes[0].stroke.points.len() > 1);
    assert_eq!(
        layer.strokes[0].paint,
        PaintValues {
            color: Some([0x5a, 0x7d, 0x2a].map(egui::ecolor::linear_f32_from_gamma_u8)),
            roughness: Some(0.72),
            metallic: None,
            height: None,
            height_mode: Default::default(),
        }
    );
    c.paint_at([0.5, 0.3], PaintPhase::End);
    assert_eq!(c.session.history().undo_entries, before + 1);
    c.paint_at([0.7, 0.8], PaintPhase::Begin);
    c.paint_at([0.8, 0.8], PaintPhase::Append);
    c.action(UiAction::Escape);
    c.paint_at([0.8, 0.8], PaintPhase::End);
    assert_eq!(c.session.history().undo_entries, before + 1);
    let after = c.session.snapshot().unwrap();
    assert_eq!(
        crate::test_support::layers::compiled_paint(&after.graph, node)
            .unwrap()
            .strokes,
        layer.strokes
    );
    c.action(UiAction::UndoShortcut);
    assert!(
        crate::test_support::layers::compiled_paint(&c.session.snapshot().unwrap().graph, node)
            .unwrap()
            .strokes
            .is_empty()
    );
    c.action(UiAction::RedoShortcut);
    assert_eq!(
        crate::test_support::layers::compiled_paint(&c.session.snapshot().unwrap().graph, node)
            .unwrap()
            .strokes,
        layer.strokes
    );
}

#[test]
fn empty_selection_of_channels_and_locked_maps_report_errors() {
    let mut c = material();
    add(&mut c);
    let revision = c.render_revision;
    let before = c.session.history();
    c.inspectors.paint.color_on = false;
    c.inspectors.paint.roughness_on = false;
    c.paint_at([0.1, 0.2], PaintPhase::Begin);
    assert_eq!(
        c.messages.command,
        super::labels::text("choose-paint-channel")
    );
    assert_eq!(c.render_revision, revision);
    assert_eq!(c.session.history(), before);
    c.inspectors.paint.roughness_on = true;
    c.action(UiAction::Request(CommandRequest::SetLocked {
        map: MapKind::Roughness,
        locked: true,
    }));
    c.paint_at([0.1, 0.2], PaintPhase::Begin);
    assert!(
        c.messages.command.contains("locked"),
        "{}",
        c.messages.command
    );
    assert!(c.session.history().active_stroke.is_none());
}

#[test]
fn clone_source_pick_alignment_and_cancel_follow_viewport_gestures() {
    let mut c = material();
    assert!(!c.paint_tool_enabled(PaintTool::Clone));
    c.set_paint_tool(Some(PaintTool::Clone));
    assert_eq!(c.active_paint_tool(), None);
    let layer = add(&mut c);
    c.set_paint_tool(Some(PaintTool::Clone));
    assert!(c.inspectors.clone.aligned);
    let history = c.session.history().undo_entries;
    let revision = c.render_revision;
    c.paint_at([0.5; 2], PaintPhase::Begin);
    assert_eq!(c.messages.command, super::labels::text("clone-source-hint"));
    assert!(c.session.history().active_stroke.is_none());
    assert_eq!(c.render_revision, revision);

    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::pos2(16., 16.), egui::vec2(256., 128.));
    let pos = rect.min + egui::vec2(32., 96.);
    for pressed in [None, Some(true), Some(false)] {
        let mut events = vec![
            egui::Event::ModifiersChanged(egui::Modifiers::ALT),
            egui::Event::PointerMoved(pos),
        ];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::ALT,
            });
        }
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| c.viewport_gestures(ui, rect),
        );
        output.textures_delta.clear();
    }
    assert_eq!(c.inspectors.clone.source, Some([0.125, 0.75]));
    assert_eq!(c.render_revision, revision);
    assert_eq!(c.session.history().undo_entries, history);
    assert!(c.session.history().active_stroke.is_none());
    for (index, (aligned, press, expected)) in [
        (true, [0.625, 0.5], [-0.5, 0.25]),
        (true, [0.25, 0.5], [-0.5, 0.25]),
        (false, [0.625, 0.5], [-0.5, 0.25]),
        (false, [0.25, 0.5], [-0.125, 0.25]),
    ]
    .into_iter()
    .enumerate()
    {
        c.inspectors.clone.aligned = aligned;
        c.paint_at(press, PaintPhase::Begin);
        assert_eq!(c.inspectors.clone.active_offset, Some(expected));
        c.paint_at([0.5, 0.6], PaintPhase::Append);
        c.paint_at([0.5, 0.6], PaintPhase::End);
        let snapshot = c.session.snapshot().unwrap();
        let stroke = crate::test_support::layers::compiled_paint(&snapshot.graph, layer)
            .unwrap()
            .strokes
            .last()
            .unwrap();
        assert_eq!(stroke.clone.unwrap().offset, expected);
        assert_eq!(c.session.history().undo_entries, history + index + 1);
    }
    let before = c.session.snapshot().unwrap().graph;
    c.inspectors.clone.mode = CloneMode::Heal;
    c.paint_at([0.5, 0.5], PaintPhase::Begin);
    c.action(UiAction::Escape);
    c.paint_at([0.5, 0.5], PaintPhase::End);
    assert_eq!(c.session.snapshot().unwrap().graph, before);
    assert_eq!(c.session.history().undo_entries, history + 4);
}

#[test]
fn eraser_requires_a_layer_and_switches_out_of_brush() {
    let mut c = material();
    assert!(!c.paint_tool_enabled(PaintTool::Eraser));
    c.set_paint_tool(Some(PaintTool::Eraser));
    assert_eq!(c.active_paint_tool(), None);
    add(&mut c);
    assert!(c.paint_tool_enabled(PaintTool::Eraser));
    c.set_paint_tool(Some(PaintTool::Eraser));
    assert_eq!(c.active_paint_tool(), Some(PaintTool::Eraser));
    c.set_brush_enabled(true);
    assert_eq!(c.active_paint_tool(), Some(PaintTool::Brush));
    c.set_paint_tool(Some(PaintTool::Eraser));
    c.action(UiAction::Request(CommandRequest::SelectLayer {
        node: None,
    }));
    assert!(!c.paint_tool_enabled(PaintTool::Eraser));
    assert_eq!(c.active_paint_tool(), None);
}

#[test]
fn eraser_previews_and_commits_once_and_escape_cancels() {
    let mut c = material();
    let node = add(&mut c);
    c.paint_at([0.2, 0.3], PaintPhase::Begin);
    c.paint_at([0.5, 0.3], PaintPhase::Append);
    c.paint_at([0.5, 0.3], PaintPhase::End);
    let before = c.session.history().undo_entries;
    let revision = c.render_revision;
    c.inspectors.paint.color_on = false;
    c.inspectors.paint.roughness_on = false;
    c.set_paint_tool(Some(PaintTool::Eraser));
    c.paint_at([0.2, 0.3], PaintPhase::Begin);
    c.paint_at([0.5, 0.3], PaintPhase::Append);
    assert!(c.messages.command.is_empty(), "{}", c.messages.command);
    assert!(c.render_revision > revision);
    assert_eq!(c.session.history().undo_entries, before);
    let during = c.session.snapshot().unwrap();
    let strokes = crate::test_support::layers::compiled_paint(&during.graph, node)
        .unwrap()
        .strokes;
    assert_eq!(strokes.len(), 2);
    assert!(strokes[1].erase && strokes[1].stroke.points.len() > 1);
    assert_eq!(strokes[1].paint, PaintValues::default());
    c.paint_at([0.5, 0.3], PaintPhase::End);
    assert_eq!(c.session.history().undo_entries, before + 1);

    c.paint_at([0.3, 0.3], PaintPhase::Begin);
    c.paint_at([0.4, 0.3], PaintPhase::Append);
    assert!(c.session.history().active_stroke.is_some());
    c.action(UiAction::Escape);
    c.paint_at([0.4, 0.3], PaintPhase::End);
    assert_eq!(c.session.history().undo_entries, before + 1);
    assert_eq!(c.session.snapshot().unwrap().graph, during.graph);
}

#[test]
fn eraser_hides_channel_rows_and_keeps_brush_settings() {
    let mut c = material();
    add(&mut c);
    let ctx = egui::Context::default();
    studio::theme(&ctx);
    for erasing in [false, true] {
        if erasing {
            c.set_paint_tool(Some(PaintTool::Eraser));
        }
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            c.workspace.layout = Default::default();
            c.show_brush_dock(ui);
            assert!(c.show_layers(ui));
        });
        output.textures_delta.clear();
        let drawn = |key| {
            let label = super::labels::text(key);
            output
                .shapes
                .iter()
                .any(|s| text_position(&s.shape, &label).is_some())
        };
        assert_eq!(
            c.workspace.layout.channel_toggles.len(),
            if erasing { 0 } else { 4 }
        );
        assert_eq!(drawn("paint-albedo"), !erasing);
        for key in ["brush-size", "brush-hardness", "opacity"] {
            assert!(drawn(key));
        }
    }
}

#[test]
fn base_selection_preserves_mask_painting() {
    let mut c = material();
    c.action(UiAction::Request(CommandRequest::ConfigureMaterial {
        seamless: false,
        painted_mask: true,
    }));
    let node = add(&mut c);
    c.action(UiAction::Request(CommandRequest::SelectLayer {
        node: None,
    }));
    let before = c.session.history().undo_entries;
    c.paint_at([0.2, 0.2], PaintPhase::Begin);
    c.paint_at([0.4, 0.2], PaintPhase::Append);
    c.paint_at([0.4, 0.2], PaintPhase::End);
    assert_eq!(c.session.history().undo_entries, before + 1);
    assert!(
        crate::test_support::layers::compiled_paint(&c.session.snapshot().unwrap().graph, node)
            .unwrap()
            .strokes
            .is_empty()
    );
}

#[test]
fn opacity_drag_visibility_order_and_delete_use_document_history() {
    let mut c = material();
    let bottom = add(&mut c);
    let top = add(&mut c);
    let ctx = egui::Context::default();
    studio::theme(&ctx);
    let size = egui::vec2(1920., 1080.);
    for _ in 0..4 {
        frame(&mut c, &ctx, size, vec![]);
    }
    let rect = c.inspector_parameter_rects(ParameterAddress {
        node: top,
        parameter: ParameterId::LayerOpacity,
    })[0];
    let start = egui::pos2(rect.right() - 2., rect.center().y);
    let end = rect.center();
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    let before = c.session.history().undo_entries;
    frame(
        &mut c,
        &ctx,
        size,
        vec![egui::Event::PointerMoved(start), pointer(start, true)],
    );
    frame(&mut c, &ctx, size, vec![egui::Event::PointerMoved(end)]);
    frame(&mut c, &ctx, size, vec![pointer(end, false)]);
    assert_eq!(c.session.history().undo_entries, before + 1);
    let graph = c.session.snapshot().unwrap().graph;
    assert!(
        crate::test_support::layers::compiled_paint(&graph, top)
            .unwrap()
            .opacity
            < 0.9
    );
    c.action(UiAction::Change {
        address: ParameterAddress {
            node: top,
            parameter: ParameterId::LayerVisible,
        },
        value: ParameterValue::Bool(false),
    });
    assert!(
        !crate::test_support::layers::compiled_paint(&c.session.snapshot().unwrap().graph, top)
            .unwrap()
            .visible
    );
    for (index, order) in [(0, [top, bottom]), (1, [bottom, top])] {
        c.action(UiAction::Request(CommandRequest::MoveLayer {
            node: top,
            index,
        }));
        assert_eq!(layer_stack(&c.session.snapshot().unwrap().graph), order);
    }
    c.action(UiAction::Request(CommandRequest::RemoveLayer { node: top }));
    assert_eq!(layer_stack(&c.session.snapshot().unwrap().graph), [bottom]);
    c.action(UiAction::UndoShortcut);
    let restored = c.session.snapshot().unwrap();
    assert_eq!(layer_stack(&restored.graph), [bottom, top]);
    assert!(
        !crate::test_support::layers::compiled_paint(&restored.graph, top)
            .unwrap()
            .visible
    );
}

#[test]
fn brush_diameter_round_trips_for_square_and_npot_sources() {
    for extent in [
        Extent {
            width: 2048,
            height: 2048,
        },
        Extent {
            width: 117,
            height: 311,
        },
    ] {
        let max = extent.width.max(extent.height) * 2;
        for size in [1, 48, 131, max - 1, max] {
            let radius = layers::radius_uv(size, extent);
            assert!((radius - size as f32 / max as f32).abs() < 1e-6);
            assert_eq!(layers::diameter_px(radius, extent), size);
        }
        assert_eq!(layers::diameter_px(87.57 / max as f32, extent), 88);
        assert_eq!(layers::diameter_px(87.43 / max as f32, extent), 87);
    }
}

#[test]
fn export_stays_visible_and_leaves_room_for_layers_at_both_densities() {
    for (pixels, scale) in [
        (egui::vec2(1280., 720.), 1.5),
        (egui::vec2(1920., 1080.), 1.),
    ] {
        let mut c = material();
        add(&mut c);
        c.workspace.inspector_open = Some(true);
        let ctx = egui::Context::default();
        studio::theme(&ctx);
        ctx.set_pixels_per_point(scale);
        for _ in 0..5 {
            frame(&mut c, &ctx, pixels / scale, vec![]);
        }
        let layout = c.workspace_layout();
        let export = layout.title_bar_export.unwrap();
        let area = layout.layer_list_area.unwrap();
        assert!(area.is_positive() && area.top() >= export.bottom());
        assert!(layout.inspector.unwrap().contains_rect(area) && export.is_positive());
        assert!(egui::Rect::from_min_size(egui::Pos2::ZERO, pixels / scale).contains_rect(export));
        assert!(layout.destination.is_none());
        assert!(layout.export_channels.is_empty());
    }
}
