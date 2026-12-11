use super::*;
use crate::{input_locale::labels as input_labels, material_ui::ImportKind};
use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, Rect, Shape, ViewportCommand};
use texelith_core::{CommandId, MapKind, NormalConvention, ViewMode, WorkspaceMode};

#[path = "mix_tests.rs"]
mod mix_tests;
#[path = "mode_tests.rs"]
mod mode_tests;
#[path = "tool_bar_tests.rs"]
mod tool_bar_tests;

struct Studio {
    controls: Controls,
    context: egui::Context,
    bounds: Rect,
}

impl Studio {
    fn new_mix(size: [f32; 2], scale: f32) -> Self {
        let mut studio = Self::new(size, scale);
        studio.start_mix();
        studio
    }

    fn start_mix(&mut self) {
        self.controls.start_mix(crate::library::SOLIDS[0].1, 2048);
        self.settle();
    }

    fn new(size: [f32; 2], scale: f32) -> Self {
        let mut controls = Controls::new_material();
        controls.open_image("fixture.png".into());
        let Effect::LoadImage { token, .. } = controls.take_effects().remove(0) else {
            panic!("expected image load");
        };
        controls
            .complete_import(
                token,
                SourceDescriptor {
                    content_hash: [11; 32],
                    extent: Extent::new(64, 64).unwrap(),
                    interpretation: InputInterpretation::SrgbPhoto,
                },
            )
            .unwrap();
        controls.export_options_mut().destination =
            std::env::temp_dir().join(format!("texelith-title-bar-{}", std::process::id()));
        let context = egui::Context::default();
        studio::theme(&context);
        context.all_styles_mut(|style| style.animation_time = 0.);
        context.set_pixels_per_point(scale);
        let mut studio = Self {
            controls,
            context,
            bounds: Rect::from_min_size(Pos2::ZERO, egui::Vec2::from(size) / scale),
        };
        studio.settle();
        studio
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let control = &mut self.controls;
        let mut output = self.context.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(self.bounds),
                events,
                ..Default::default()
            },
            |root| {
                control.show(root);
                let center = center_slot(root, |ui| {
                    if control.start_screen {
                        control.show_start_screen(ui);
                        return;
                    }
                    if control.atlas_canvas(ui) {
                        return;
                    }
                    control.viewport_controls(ui);
                    ui.allocate_space(ui.available_size());
                });
                control.workspace.layout.center = Some(center.response.rect);
            },
        );
        output.textures_delta.clear();
        output
    }

    fn settle(&mut self) -> FullOutput {
        for _ in 0..3 {
            self.frame(Vec::new());
        }
        self.frame(Vec::new())
    }

    fn click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.press(pos, true);
        self.press(pos, false);
    }

    fn press(&mut self, pos: Pos2, pressed: bool) -> FullOutput {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ])
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }

    fn open_property_section(&mut self, index: usize) {
        self.settle();
        let (section, open) = self.layout().property_sections[index].expect("property section");
        if !open {
            self.click(section.center());
            self.settle();
            assert!(self.layout().property_sections[index].unwrap().1);
        }
    }

    fn layout(&self) -> &Layout {
        self.controls.workspace_layout()
    }

    fn menu(&mut self) -> FullOutput {
        self.click(self.layout().logo_menu.unwrap().center());
        let menu = self.settle();
        for key in [
            "menu-file",
            "menu-edit",
            "menu-layer",
            "menu-texture",
            "menu-view",
            "menu-help",
        ] {
            workspace_item(&menu, key);
        }
        menu
    }

    fn section(&mut self, key: &str) -> FullOutput {
        self.key(Key::Escape, Modifiers::NONE);
        let menu = self.menu();
        self.click(workspace_item(&menu, key));
        self.settle()
    }
}

fn workspace_item(output: &FullOutput, key: &str) -> Pos2 {
    catalog_item(
        output,
        key,
        [include_str!("en-US.ftl"), include_str!("tr-TR.ftl")],
    )
}

fn input_item(output: &FullOutput, key: &str) -> Pos2 {
    catalog_item(output, key, [input_labels::EN, input_labels::TR])
}

fn material_item(output: &FullOutput, key: &str) -> Pos2 {
    catalog_item(
        output,
        key,
        [
            include_str!("../material_ui/en-US.ftl"),
            include_str!("../material_ui/tr-TR.ftl"),
        ],
    )
}

fn catalog_item(output: &FullOutput, key: &str, catalogs: [&str; 2]) -> Pos2 {
    let labels = catalogs.map(|catalog| {
        catalog
            .lines()
            .filter_map(|line| line.split_once(" = "))
            .find_map(|(entry, value)| (entry == key).then_some(value))
            .unwrap()
    });
    visible_item(output, &labels)
}

fn item(output: &FullOutput, label: &str) -> Pos2 {
    visible_item(output, &[label])
}

fn visible_item(output: &FullOutput, labels: &[&str]) -> Pos2 {
    output
        .shapes
        .iter()
        .rev()
        .find_map(|clipped| match &clipped.shape {
            Shape::Text(shape) if labels.contains(&shape.galley.text()) => {
                let center = shape.galley.rect.translate(shape.pos.to_vec2()).center();
                clipped.clip_rect.contains(center).then_some(center)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing visible label {labels:?}"))
}

fn export_plan(controls: &mut Controls) -> texelith_core::ExportPlan {
    let effects = controls.take_effects();
    let [Effect::Export { plan, .. }] = effects.as_slice() else {
        panic!("expected one export effect, got {effects:?}");
    };
    plan.clone()
}

#[test]
fn file_menu_retains_open_save_export_and_batch_routes_and_closes_documents() {
    let mut studio = Studio::new([1280., 800.], 1.);
    let file = studio.section("menu-file");
    for key in [
        "file-new-material",
        "file-new-mix",
        "file-open-project",
        "close-document",
    ] {
        workspace_item(&file, key);
    }
    for key in ["save", "save-as", "batch-title"] {
        input_item(&file, key);
    }
    studio.click(workspace_item(&file, "file-new-material"));
    assert!(studio.controls.take_effects().is_empty());
    let file = studio.section("menu-file");
    studio.click(workspace_item(&file, "file-open-project"));
    assert!(studio.controls.input.project_picker);
    studio.key(Key::Escape, Modifiers::NONE);
    for key in ["save", "save-as", "batch-title"] {
        let file = studio.section("menu-file");
        studio.click(input_item(&file, key));
        match key {
            "batch-title" => assert!(studio.controls.projects.batch_open),
            _ => assert!(studio.controls.project_save_picker_open()),
        }
        studio.key(Key::Escape, Modifiers::NONE);
        studio.settle();
    }

    studio.click(studio.layout().title_bar_export.unwrap().center());
    studio.settle();
    assert_eq!(
        studio.controls.session.view_state().workspace,
        texelith_core::WorkspaceMode::Generate
    );
    assert!(studio.controls.take_effects().is_empty());
    studio.click(studio.layout().export_material.unwrap().center());
    export_plan(&mut studio.controls);
    studio.controls.workspace.export_open = false;
    studio.settle();
    let file = studio.section("menu-file");
    studio.click(workspace_item(&file, "close-document"));
    if studio.controls.session().has_unsaved_project() {
        let dialog = studio.settle();
        studio.click(input_item(&dialog, "discard"));
    }
    assert!(studio.controls.session().snapshot().is_none());
}

#[test]
fn edit_and_layer_menus_dispatch_their_commands() {
    let available = |studio: &Studio, id| {
        studio
            .controls
            .session()
            .availability()
            .iter()
            .any(|entry| entry.id == id && entry.enabled)
    };
    let mut studio = Studio::new([1280., 800.], 1.);
    let edit = studio.section("menu-edit");
    let revision = studio.controls.session().document_revision();
    for (key, id) in [("undo", CommandId::Undo), ("redo", CommandId::Redo)] {
        assert!(!available(&studio, id));
        studio.click(workspace_item(&edit, key));
        assert_eq!(studio.controls.session().document_revision(), revision);
    }
    studio.click(workspace_item(&edit, "search"));
    input_item(&studio.settle(), "commands");
    studio.key(Key::Escape, Modifiers::NONE);

    let snapshot = studio.controls.session().snapshot().unwrap();
    let layer_count = texelith_core::layer_stack(&snapshot.graph).len();
    let layer = studio.section("menu-layer");
    studio.click(workspace_item(&layer, "add-layer"));
    let add = studio.settle();
    studio.click(workspace_item(&add, "paint-layer-type"));
    let original = studio.controls.session.view_state().selected_layer.unwrap();
    let layer = studio.section("menu-layer");
    studio.click(workspace_item(&layer, "duplicate-layer"));
    let duplicate = studio.controls.session.view_state().selected_layer.unwrap();
    assert_ne!(original, duplicate);
    let layer = studio.section("menu-layer");
    studio.click(workspace_item(&layer, "delete-layer"));
    let snapshot = studio.controls.session().snapshot().unwrap();
    assert_eq!(
        texelith_core::layer_stack(&snapshot.graph).len(),
        layer_count + 1
    );

    studio.key(Key::Escape, Modifiers::NONE);
    let (seamless, painted_mask) = texelith_core::material_options(&snapshot.graph);
    studio
        .controls
        .action(UiAction::Request(CommandRequest::ConfigureMaterial {
            seamless: !seamless,
            painted_mask,
        }));
    for (key, command, available_next, expected_seamless) in [
        ("undo", CommandId::Undo, CommandId::Redo, seamless),
        ("redo", CommandId::Redo, CommandId::Undo, !seamless),
    ] {
        assert!(available(&studio, command));
        if available_next == CommandId::Redo {
            assert!(!available(&studio, available_next));
        }
        let edit = studio.section("menu-edit");
        studio.click(workspace_item(&edit, key));
        let snapshot = studio.controls.session().snapshot().unwrap();
        assert_eq!(
            texelith_core::material_options(&snapshot.graph),
            (expected_seamless, painted_mask),
            "{key} must replay the material edit"
        );
        assert!(available(&studio, available_next));
        if command == CommandId::Redo {
            assert!(!available(&studio, command));
        }
    }
}

#[test]
fn texture_view_and_help_keep_their_controls_and_actions() {
    let mut studio = Studio::new([1280., 800.], 1.);
    let texture = studio.section("menu-texture");
    input_item(&texture, "native-open-image");
    for (key, kind) in [
        ("import-height", ImportKind::Height),
        ("import-photo", ImportKind::Photo),
        ("import-normal", ImportKind::Normal),
    ] {
        let texture = studio.settle();
        studio.click(input_item(&texture, key));
        assert_eq!(studio.controls.import_kind, kind);
        assert!(studio.controls.take_effects().is_empty());
    }
    let texture = studio.section("menu-texture");
    item(&texture, "OpenGl");
    studio.click(item(&texture, "DirectX"));
    assert_eq!(studio.controls.normal_convention, NormalConvention::DirectX);

    assert_eq!(studio.controls.session().view_state().tiles.count, 1);
    for (label, count) in [("2 x 2", 2), ("1 x 1", 1), ("3 x 3", 3)] {
        let texture = studio.section("menu-texture");
        studio.click(item(&texture, label));
        assert_eq!(studio.controls.session().view_state().tiles.count, count);
    }
    let texture = studio.section("menu-texture");
    studio.click(material_item(&texture, "m1-seam-heatmap"));
    let effects = studio.controls.take_effects();
    let [Effect::InspectSeams { enabled }] = effects.as_slice() else {
        panic!("expected the seam heatmap effect, got {effects:?}");
    };
    // The native material runtime applies this effect back to Controls.
    studio.controls.heatmap = *enabled;
    assert!(studio.controls.heatmap);
    for expected in [false, true] {
        let texture = studio.section("menu-texture");
        studio.click(material_item(&texture, "m1-seamless"));
        let snapshot = studio.controls.session().snapshot().unwrap();
        assert_eq!(
            crate::material_ui::options(&snapshot.graph),
            (expected, false)
        );
    }
    let texture = studio.section("menu-texture");
    studio.click(material_item(&texture, "m1-use-painted-mask"));
    let snapshot = studio.controls.session().snapshot().unwrap();
    assert_eq!(crate::material_ui::options(&snapshot.graph), (true, true));
    for (map, key) in [
        (MapKind::Mask, "m1-painted-mask"),
        (MapKind::Curvature, "m1-curvature"),
        (MapKind::Cavity, "m1-cavity"),
    ] {
        let snapshot = studio.controls.session().snapshot().unwrap();
        if crate::material_ui::supported(&snapshot, map) {
            let texture = studio.section("menu-texture");
            studio.click(material_item(&texture, key));
            let snapshot = studio.controls.session().snapshot().unwrap();
            assert_eq!(snapshot.graph.selected_output_ref().port.map_kind(), map);
        }
    }

    studio.key(Key::Escape, Modifiers::NONE);
    let view = studio.section("menu-view");
    studio.click(workspace_item(&view, "map-channel"));
    assert_eq!(studio.controls.workspace.maps_open, Some(false));
    let view = studio.settle();
    studio.click(workspace_item(&view, "show-right-panel"));
    assert_eq!(studio.controls.workspace.inspector_open, Some(false));
    for (label, mode, split) in [
        ("2D", ViewMode::TwoD, false),
        ("3D", ViewMode::ThreeD, false),
        ("Split", ViewMode::ThreeD, true),
    ] {
        let view = studio.settle();
        let pos = if split {
            workspace_item(&view, "split")
        } else {
            item(&view, label)
        };
        studio.click(pos);
        assert_eq!(studio.controls.session().view_state().mode, mode);
        assert_eq!(studio.controls.preview.split_view, split);
    }
    let view = studio.settle();
    studio.click(workspace_item(&view, "view-settings"));
    assert!(studio.controls.workspace.view_settings);
    studio.controls.workspace.view_settings = false;
    studio.settle();

    let help = studio.section("menu-help");
    studio.click(workspace_item(&help, "about"));
    assert!(studio.controls.workspace.about);
}

#[test]
fn uv_texture_choice_hint_and_tile_controls_follow_document_intent() {
    use texelith_core::{MaterialIntent, OpaqueLocator, PreviewMesh};
    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.controls = Controls::new_material();
    studio
        .controls
        .mesh_loaded(OpaqueLocator("first".into()), "first.fbx".into());
    assert_eq!(
        studio.controls.default_image_intent(),
        MaterialIntent::UvTexture
    );
    studio.controls.drop_paths(vec!["atlas.png".into()]);
    let choice = studio.settle();
    input_item(&choice, "intent-tileable");
    studio.click(input_item(&choice, "intent-uv"));
    let Effect::LoadImage { token, .. } = studio.controls.take_effects().remove(0) else {
        panic!("expected image import");
    };
    studio
        .controls
        .complete_import(
            token,
            SourceDescriptor {
                content_hash: [22; 32],
                extent: Extent::new(32, 16).unwrap(),
                interpretation: InputInterpretation::SrgbPhoto,
            },
        )
        .unwrap();
    assert_eq!(
        studio.controls.session.material_intent(),
        MaterialIntent::UvTexture
    );
    assert_eq!(studio.controls.session.history().undo_entries, 0);
    assert_eq!(
        studio.controls.session.view_state().mesh,
        PreviewMesh::Custom(OpaqueLocator("first".into()))
    );
    studio
        .controls
        .action(UiAction::Request(CommandRequest::SetMaterialIntent {
            intent: MaterialIntent::Tileable,
        }));
    studio
        .controls
        .mesh_loaded(OpaqueLocator("second".into()), "second.glb".into());
    let before = studio.controls.session.history().undo_entries;
    let hint = studio.settle();
    studio.click(input_item(&hint, "uv-mesh-hint"));
    assert_eq!(studio.controls.session.history().undo_entries, before + 1);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Tile)
            .unwrap()
            .center(),
    );
    let tile = studio.settle();
    input_item(&tile, "uv-pixels");
    studio.click(input_item(&tile, "seamless-switch"));
    studio.click(item(&tile, "3×"));
    assert_eq!(studio.controls.session.view_state().tiles.count, 1);
    assert_eq!(studio.controls.session.history().undo_entries, before + 1);
    studio
        .controls
        .action(UiAction::Request(CommandRequest::Undo));
    assert_eq!(
        studio.controls.session.material_intent(),
        MaterialIntent::Tileable
    );
    studio
        .controls
        .mesh_loaded(OpaqueLocator("third".into()), "third.obj".into());
    assert_eq!(
        studio.controls.preview.mesh_hint,
        crate::compare::MeshHint::Dismissed
    );
}

#[test]
fn start_screen_opens_from_the_logo_and_can_start_a_mix() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let menu = studio.menu();
    studio.click(workspace_item(&menu, "start-screen"));
    let start = studio.settle();
    workspace_item(&start, "start-heading");
    workspace_item(&start, "start-open-project");
    assert!(studio.layout().workspace_tabs.iter().all(Option::is_none));
    assert!(studio.layout().start_cards.iter().all(Option::is_some));
    assert!(!studio.layout().recent_items.is_empty());
    studio.click(studio.layout().start_cards[1].unwrap().center());
    studio.settle();
    assert!(!studio.controls.start_screen);
    assert!(studio.controls.session.has_document());
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Mix
    );
}

#[test]
fn command_field_and_shortcut_open_the_same_palette() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.click(studio.layout().command_field.unwrap().center());
    input_item(&studio.settle(), "commands");
    studio.key(Key::Escape, Modifiers::NONE);
    studio.key(Key::K, Modifiers::CTRL | Modifiers::COMMAND);
    input_item(&studio.settle(), "commands");
}

#[test]
fn hiding_interface_expands_the_viewport_and_restores_without_editing() {
    let mut studio = Studio::new([1280., 800.], 1.);
    let before = studio.layout().center.unwrap();
    let revision = studio.controls.session().document_revision();
    studio.key(Key::Tab, Modifiers::NONE);
    studio.settle();
    let layout = studio.layout();
    assert!(layout.title_bar.is_none());
    assert!(layout.inspector.is_none());
    assert!(layout.tool_rail.is_none());
    assert!(layout.maps.is_none());
    assert!(layout.viewport_toolbar.is_none());
    assert!(layout.view_bar.is_none());
    assert!(layout.center.unwrap().contains_rect(before));
    assert!(
        layout
            .center
            .unwrap()
            .contains_rect(layout.hide_ui.unwrap())
    );

    studio.click(layout.hide_ui.unwrap().center());
    studio.settle();
    assert_eq!(studio.layout().center, Some(before));
    studio.key(Key::Tab, Modifiers::NONE);
    studio.key(Key::Escape, Modifiers::NONE);
    studio.settle();
    assert_eq!(studio.layout().center, Some(before));
    assert_eq!(studio.controls.session().document_revision(), revision);
}

#[test]
fn title_bar_controls_fit_supported_sizes() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        assert_title_bar_fits();
    }
}

fn assert_title_bar_fits() {
    for size in [[960., 600.], [1920., 1080.]] {
        for scale in [1., 1.5, 2.] {
            let mut studio = Studio::new(size, scale);
            studio.controls.path = format!("{}.png", "Very long fixture name ".repeat(12));
            studio.settle();
            let layout = studio.layout();
            let title = layout.title_bar.unwrap();
            assert!(
                studio.bounds.contains_rect(title),
                "{size:?} / {scale}: {title:?}"
            );
            let mut controls = vec![
                layout.logo_menu,
                layout.workspace_tabs[0],
                layout.workspace_tabs[1],
                layout.command_field,
                layout.title_bar_export,
                layout.window_buttons[0],
                layout.window_buttons[1],
                layout.window_buttons[2],
            ]
            .into_iter()
            .map(Option::unwrap)
            .collect::<Vec<_>>();
            if let Some(document) = layout.document_name {
                controls.insert(1, document);
            }
            for &control in &controls {
                assert!(
                    title.contains_rect(control),
                    "{size:?} / {scale}: {control:?}"
                );
            }
            for pair in controls.windows(2) {
                assert!(
                    pair[0].right() <= pair[1].left()
                        || pair[0].bottom() <= pair[1].top()
                        || pair[1].bottom() <= pair[0].top(),
                    "{size:?} / {scale}: {pair:?}"
                );
            }
        }
    }
}

#[test]
fn title_bar_sends_drag_double_click_and_resize_commands() {
    let mut studio = Studio::new([1280., 800.], 1.);
    let layout = studio.layout();
    let drag = Pos2::new(
        (layout.document_name.unwrap().right() + layout.workspace_tabs[0].unwrap().left()) / 2.,
        layout.title_bar.unwrap().center().y,
    );
    let first_press = studio.press(drag, true);
    assert!(
        first_press.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::StartDrag)
    );
    studio.press(drag, false);
    let second_press = studio.press(drag, true);
    assert!(
        second_press.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&ViewportCommand::Maximized(true))
    );
    studio.press(drag, false);

    use egui::viewport::ResizeDirection as Direction;
    let Rect { min, max } = studio.bounds.shrink(1.);
    let mid = studio.bounds.center();
    for (x, y, direction) in [
        (min.x, min.y, Direction::NorthWest),
        (mid.x, min.y, Direction::North),
        (max.x, min.y, Direction::NorthEast),
        (min.x, mid.y, Direction::West),
        (max.x, mid.y, Direction::East),
        (min.x, max.y, Direction::SouthWest),
        (mid.x, max.y, Direction::South),
        (max.x, max.y, Direction::SouthEast),
    ] {
        let pos = Pos2::new(x, y);
        studio.frame(vec![Event::PointerMoved(pos)]);
        let output = studio.press(pos, true);
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::BeginResize(direction)),
            "{direction:?}"
        );
        studio.press(pos, false);
    }
}
