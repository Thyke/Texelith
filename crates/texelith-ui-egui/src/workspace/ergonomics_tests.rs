use crate::{
    command_adapter::UiAction,
    controls::Controls,
    input_locale::contract::{fixture, key},
    inspectors::{PaintPhase, PaintTool},
    workspace::{labels, layers, studio},
};
use egui::{Event, FullOutput, Id, Key, Modifiers, Pos2, Rect};
use texelith_core::{CommandRequest, NodeId, WorkspaceMode, layer_stack};

struct Studio {
    controls: Controls,
    ctx: egui::Context,
}

impl Studio {
    fn new() -> Self {
        let ctx = egui::Context::default();
        studio::theme(&ctx);
        let mut studio = Self {
            controls: fixture().unwrap(),
            ctx,
        };
        studio.settle();
        studio
    }

    fn draw(&mut self, events: Vec<Event>, mut extra: impl FnMut(&mut egui::Ui)) -> FullOutput {
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1440., 900.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                self.controls.show(ui);
                self.controls.show_workspace_center(ui, |_| {});
                extra(ui);
            },
        );
        output.textures_delta.clear();
        output
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.draw(events, |_| {})
    }

    fn settle(&mut self) -> FullOutput {
        for _ in 0..2 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn key(&mut self, key_code: Key, modifiers: Modifiers) -> FullOutput {
        let event = key(key_code, modifiers);
        let mut release = event.clone();
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        self.frame(vec![event, release])
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.button(pos, true);
        self.button(pos, false);
    }

    fn mode(&mut self, mode: WorkspaceMode) {
        self.controls
            .action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
    }

    fn add_layer(&mut self) -> NodeId {
        self.controls.add_paint_layer();
        self.controls.session.view_state().selected_layer.unwrap()
    }
}

fn text_position(output: &FullOutput, label: &str) -> Option<Pos2> {
    fn find(shape: &egui::Shape, label: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.visual_bounding_rect().center())
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, label))
}

#[test]
fn tool_shortcuts_switch_workspace_without_editing_the_document() {
    let mut studio = Studio::new();
    let revision = studio.controls.session.document_revision();
    let history = studio.controls.session.history();
    for (key, hint) in [
        (Key::E, "eraser-needs-paint-layer"),
        (Key::S, "clone-needs-paint-layer"),
    ] {
        let output = studio.key(key, Modifiers::NONE);
        assert_eq!(studio.controls.message, labels::text(hint));
        assert!(text_position(&output, &labels::text(hint)).is_some());
        assert_eq!(
            studio.controls.session.view_state().workspace,
            WorkspaceMode::Generate,
        );
        assert_eq!(studio.controls.active_paint_tool(), None);
    }
    studio.key(Key::B, Modifiers::NONE);
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Paint,
    );
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert!(
        studio
            .controls
            .session
            .view_state()
            .selected_layer
            .is_none()
    );
    assert_eq!(studio.controls.session.document_revision(), revision);
    assert_eq!(studio.controls.session.history(), history);

    studio.add_layer();
    let revision = studio.controls.session.document_revision();
    let history = studio.controls.session.history();
    for (key, tool) in [(Key::E, PaintTool::Eraser), (Key::S, PaintTool::Clone)] {
        studio.mode(WorkspaceMode::Tile);
        studio.key(key, Modifiers::NONE);
        assert_eq!(
            studio.controls.session.view_state().workspace,
            WorkspaceMode::Paint,
        );
        assert_eq!(studio.controls.active_paint_tool(), Some(tool));
        assert_eq!(studio.controls.session.document_revision(), revision);
        assert_eq!(studio.controls.session.history(), history);
    }
}

#[test]
fn decal_shortcut_and_selection_gate_paint_tools() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    let paint = studio.add_layer();
    studio.key(Key::V, Modifiers::NONE);
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert_eq!(
        studio.controls.message,
        labels::text("transform-needs-decal")
    );
    studio.controls.request_layer_photo(
        crate::controls::LayerPhotoKind::Decal,
        "stamp.png".into(),
        None,
    );
    let decal = super::super::layer_tests::complete_test_decal(&mut studio.controls, 55);
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );
    for (key, tool) in [
        (Key::B, PaintTool::Brush),
        (Key::E, PaintTool::Eraser),
        (Key::S, PaintTool::Clone),
    ] {
        assert!(!studio.controls.paint_tool_enabled(tool));
        studio.key(key, Modifiers::NONE);
        assert_eq!(
            studio.controls.active_paint_tool(),
            Some(PaintTool::Transform)
        );
    }
    let select = |s: &mut Studio, node| {
        s.controls
            .action(UiAction::Request(CommandRequest::SelectLayer {
                node: Some(node),
            }))
    };
    select(&mut studio, paint);
    studio.key(Key::B, Modifiers::NONE);
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    select(&mut studio, decal);
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );
    studio.controls.set_paint_tool(None);
    studio.key(Key::V, Modifiers::NONE);
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );
}

#[test]
fn bracket_shortcuts_scale_and_clamp_shared_brush_settings() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    studio.add_layer();
    let extent = studio.controls.brush_extent().unwrap();
    let size =
        |studio: &Studio| layers::diameter_px(studio.controls.inspectors.brush.radius, extent);
    let initial = studio.controls.inspectors.brush;
    studio.key(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(
        size(&studio),
        layers::diameter_px(initial.radius, extent) + 1
    );
    studio.key(Key::E, Modifiers::NONE);
    studio.key(Key::OpenBracket, Modifiers::NONE);
    assert_eq!(size(&studio), layers::diameter_px(initial.radius, extent));

    studio.key(Key::S, Modifiers::NONE);
    studio.controls.inspectors.brush.radius = layers::radius_uv(50, extent);
    studio.key(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(size(&studio), 55);
    studio.key(Key::OpenBracket, Modifiers::NONE);
    assert_eq!(size(&studio), 49);
    studio.controls.inspectors.brush.radius = layers::radius_uv(1, extent);
    studio.key(Key::OpenBracket, Modifiers::NONE);
    assert_eq!(size(&studio), 1);
    studio.controls.inspectors.brush.radius =
        layers::radius_uv(layers::max_diameter_px(extent), extent);
    studio.key(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(size(&studio), layers::max_diameter_px(extent));

    studio.frame(vec![Event::Key {
        key: Key::Plus,
        physical_key: Some(Key::CloseBracket),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    }]);
    assert!((studio.controls.inspectors.brush.hardness - 0.6).abs() < 1e-6);
    studio.key(Key::OpenBracket, Modifiers::SHIFT);
    assert!((studio.controls.inspectors.brush.hardness - 0.5).abs() < 1e-6);
    studio.controls.inspectors.brush.hardness = 0.95;
    studio.key(Key::CloseBracket, Modifiers::SHIFT);
    assert_eq!(studio.controls.inspectors.brush.hardness, 1.);
    studio.controls.inspectors.brush.hardness = 0.05;
    studio.key(Key::OpenBracket, Modifiers::SHIFT);
    assert_eq!(studio.controls.inspectors.brush.hardness, 0.);
    assert_eq!(studio.controls.inspectors.brush.opacity, initial.opacity);
    assert!(
        studio
            .controls
            .workspace_layout()
            .brush_sliders
            .iter()
            .all(Option::is_some)
    );
}

#[test]
fn turkish_q_bracket_positions_adjust_brush_during_key_repeat() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    studio.add_layer();
    let extent = studio.controls.brush_extent().unwrap();
    studio.controls.inspectors.brush.radius = layers::radius_uv(50, extent);
    // egui-winit emits a positional key fallback alongside the Turkish text.
    let input = |position, modifiers, text: &str| {
        vec![
            Event::Key {
                key: position,
                physical_key: Some(position),
                pressed: true,
                repeat: false,
                modifiers,
            },
            Event::Text(text.to_owned()),
        ]
    };
    // Consecutive presses without a release let egui detect key repeat.
    for expected in [45, 40, 36] {
        studio.frame(input(Key::OpenBracket, Modifiers::NONE, "ğ"));
        let size = layers::diameter_px(studio.controls.inspectors.brush.radius, extent);
        assert_eq!(size, expected);
    }
    for expected in [0.6, 0.7, 0.8] {
        studio.frame(input(Key::CloseBracket, Modifiers::SHIFT, "Ü"));
        assert!((studio.controls.inspectors.brush.hardness - expected).abs() < 1e-6);
    }
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
}

#[test]
fn held_tool_and_tab_keys_act_once() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    studio.add_layer();
    studio.frame(vec![key(Key::E, Modifiers::NONE)]);
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Eraser));
    studio.controls.set_paint_tool(Some(PaintTool::Clone));
    studio.frame(vec![key(Key::E, Modifiers::NONE)]);
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Clone));

    studio.frame(vec![key(Key::Tab, Modifiers::NONE)]);
    assert!(studio.controls.workspace.interface_hidden);
    studio.frame(vec![key(Key::Tab, Modifiers::NONE)]);
    assert!(studio.controls.workspace.interface_hidden);
    assert_eq!(studio.ctx.memory(|memory| memory.focused()), None);
}

#[test]
fn tab_toggles_interface_and_escape_cancels_stroke_before_restoring_it() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    studio.add_layer();
    studio.key(Key::Tab, Modifiers::NONE);
    assert!(studio.controls.workspace.interface_hidden);
    assert!(studio.controls.workspace_layout().title_bar.is_none());
    studio.key(Key::Tab, Modifiers::NONE);
    assert!(!studio.controls.workspace.interface_hidden);
    assert!(studio.controls.workspace_layout().title_bar.is_some());

    studio.key(Key::Tab, Modifiers::NONE);
    studio.controls.paint_at([0.5; 2], PaintPhase::Begin);
    assert!(studio.controls.session.history().active_stroke.is_some());
    studio.key(Key::Escape, Modifiers::NONE);
    assert!(studio.controls.session.history().active_stroke.is_none());
    assert!(studio.controls.workspace.interface_hidden);
    studio.key(Key::Escape, Modifiers::NONE);
    assert!(!studio.controls.workspace.interface_hidden);
}

#[test]
fn paint_shortcuts_leave_text_input_and_tab_traversal_to_widgets() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    studio.add_layer();
    let original = studio.controls.inspectors.brush;
    let first = Id::unique("ergonomics-first-text");
    let second = Id::unique("ergonomics-second-text");
    let mut buffer = String::new();
    let mut other = String::new();
    let mut form = |ui: &mut egui::Ui| {
        egui::Window::new("Form").show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut buffer).id(first));
            ui.add(egui::TextEdit::singleline(&mut other).id(second));
        });
    };
    studio.draw(vec![], &mut form);
    studio.ctx.memory_mut(|memory| memory.request_focus(first));
    studio.draw(
        vec![
            key(Key::B, Modifiers::NONE),
            key(Key::E, Modifiers::NONE),
            key(Key::S, Modifiers::NONE),
            key(Key::OpenBracket, Modifiers::NONE),
            key(Key::CloseBracket, Modifiers::SHIFT),
            Event::Text("bes[}".into()),
        ],
        &mut form,
    );
    studio.draw(vec![key(Key::Tab, Modifiers::NONE)], &mut form);
    assert_eq!(studio.ctx.memory(|memory| memory.focused()), Some(second));
    assert_eq!(buffer, "bes[}");
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert_eq!(studio.controls.inspectors.brush, original);
    assert!(!studio.controls.workspace.interface_hidden);
}

#[test]
fn paint_shortcuts_leave_an_open_palette_unchanged() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    studio.add_layer();
    let original = studio.controls.inspectors.brush;
    studio.key(Key::K, Modifiers::CTRL);
    assert!(studio.controls.input.palette_focus || studio.ctx.text_edit_focused());
    if let Some(focused) = studio.ctx.memory(|memory| memory.focused()) {
        studio
            .ctx
            .memory_mut(|memory| memory.surrender_focus(focused));
    }
    studio.frame(vec![
        key(Key::E, Modifiers::NONE),
        key(Key::S, Modifiers::NONE),
        key(Key::B, Modifiers::NONE),
        key(Key::CloseBracket, Modifiers::NONE),
        key(Key::CloseBracket, Modifiers::SHIFT),
        key(Key::Tab, Modifiers::NONE),
    ]);
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert_eq!(studio.controls.inspectors.brush, original);
    assert!(!studio.controls.workspace.interface_hidden);
}

#[test]
fn channel_dots_follow_paint_erase_and_clone_strokes() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    let node = studio.add_layer();
    let channels = |studio: &Studio| {
        let snapshot = studio.controls.session.snapshot().unwrap();
        layers::layer(&snapshot.graph, node)
            .unwrap()
            .painted_channels()
    };
    let dab = |studio: &mut Studio| {
        studio.controls.paint_at([0.5; 2], PaintPhase::Begin);
        assert!(studio.controls.session.history().active_stroke.is_some());
        studio.controls.paint_at([0.5; 2], PaintPhase::End);
    };
    assert_eq!(channels(&studio), [false; 4]);
    studio.key(Key::E, Modifiers::NONE);
    dab(&mut studio);
    assert_eq!(channels(&studio), [false; 4]);
    studio.key(Key::B, Modifiers::NONE);
    studio.controls.inspectors.paint.metallic_on = true;
    dab(&mut studio);
    assert_eq!(channels(&studio), [true, false, true, false]);
    studio.key(Key::E, Modifiers::NONE);
    dab(&mut studio);
    assert_eq!(channels(&studio), [true, false, true, false]);
    studio.key(Key::S, Modifiers::NONE);
    studio.controls.inspectors.clone.set_source([0.25; 2]);
    dab(&mut studio);
    assert_eq!(channels(&studio), [true; 4]);

    studio.ctx.global_style_mut(|style| {
        style.interaction.tooltip_delay = 0.;
        style.interaction.show_tooltips_only_when_still = false;
    });
    studio.settle();
    let row = studio.controls.workspace.layout.layer_rows[&Some(node)];
    studio.frame(vec![Event::PointerMoved(row.center())]);
    let output = studio.settle();
    let tooltip = format!(
        "{}\n{}, {}, {}, {}",
        labels::text("layer-painted-channels"),
        labels::text("paint-color"),
        crate::material_ui::labels::text("roughness"),
        crate::material_ui::labels::text("metallic"),
        crate::material_ui::labels::text("height"),
    );
    assert!(text_position(&output, &tooltip).is_some());
}

#[test]
fn releasing_a_layer_drag_dispatches_one_move_and_base_is_inert() {
    let mut studio = Studio::new();
    studio.mode(WorkspaceMode::Paint);
    let bottom = studio.add_layer();
    let middle = studio.add_layer();
    let top = studio.add_layer();
    studio.settle();
    let history = studio.controls.session.history().undo_entries;
    let revision = studio.controls.render_revision;
    let grip = studio.controls.workspace.layout.layer_grips[&bottom].center();
    let base = studio.controls.workspace.layout.layer_rows[&None].center();
    let target = studio.controls.workspace.layout.layer_rows[&Some(top)].center();

    studio.frame(vec![Event::PointerMoved(grip)]);
    studio.button(grip, true);
    studio.frame(vec![Event::PointerMoved(base)]);
    studio.button(base, false);
    assert_eq!(studio.controls.render_revision, revision);
    assert_eq!(studio.controls.session.history().undo_entries, history);

    studio.frame(vec![Event::PointerMoved(grip)]);
    studio.button(grip, true);
    studio.frame(vec![Event::PointerMoved(target)]);
    assert_eq!(studio.controls.render_revision, revision);
    studio.button(target, false);
    studio.settle();
    assert_eq!(studio.controls.render_revision, revision + 1);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    assert_eq!(
        layer_stack(&studio.controls.session.snapshot().unwrap().graph),
        [middle, top, bottom],
    );
    studio
        .controls
        .action(UiAction::Request(CommandRequest::Undo));
    assert_eq!(
        layer_stack(&studio.controls.session.snapshot().unwrap().graph),
        [bottom, middle, top],
    );

    studio.settle();
    let grip = studio.controls.workspace.layout.layer_grips[&bottom].center();
    studio.frame(vec![Event::PointerMoved(grip)]);
    studio.button(grip, true);
    let added = studio.add_layer();
    studio.settle();
    let target = studio.controls.workspace.layout.layer_rows[&Some(added)].center();
    let revision = studio.controls.render_revision;
    studio.frame(vec![Event::PointerMoved(target)]);
    studio.button(target, false);
    assert_eq!(studio.controls.render_revision, revision);
    assert_eq!(
        layer_stack(&studio.controls.session.snapshot().unwrap().graph),
        [bottom, middle, top, added],
    );
}

#[test]
fn brush_preset_menu_applies_the_four_defaults_without_document_history() {
    let mut studio = Studio::new();
    studio.key(Key::B, Modifiers::NONE);
    studio.settle();
    let original = studio.controls.inspectors.brush;
    let revision = studio.controls.session.document_revision();
    let history = studio.controls.session.history();
    for (preset, radius, hardness) in [
        ("brush-preset-soft", 0.04, 0.2),
        ("brush-preset-hard", 0.04, 1.0),
        ("brush-preset-fine", 0.003, 0.95),
        ("brush-preset-large", 0.12, 0.1),
    ] {
        let button = studio.controls.workspace.layout.brush_presets.unwrap();
        studio.click(button.center());
        let menu = studio.settle();
        studio.click(text_position(&menu, &labels::text(preset)).unwrap());
        assert_eq!(
            studio.controls.inspectors.brush,
            texelith_core::Brush {
                radius,
                hardness,
                ..original
            },
        );
    }
    assert_eq!(studio.controls.session.document_revision(), revision);
    assert_eq!(studio.controls.session.history(), history);
}
