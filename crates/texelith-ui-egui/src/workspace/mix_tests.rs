use super::tool_bar_tests::complete_test_material;
use super::*;
use crate::{controls::LayerPhotoKind, inspectors::PaintTool};
use texelith_core::{
    LayerId, MaskComponent, MaskItem, MaskItemKind, MaskModifier, MaskOp, NodeId, ParameterAddress,
    ParameterId, SavedView, SolidValues, WorkspaceMode,
};

fn mix_studio(size: [f32; 2], scale: f32) -> Studio {
    Studio::new_mix(size, scale)
}

#[test]
fn from_photo_creates_the_base_material() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    let frame = studio.settle();
    studio.controls.workspace.layer_photo_picker_path = Some("brick.jpg".into());
    studio.click(workspace_item(&frame, "mix-from-photo"));
    let layer = complete_test_material(&mut studio, 31);
    let doc = studio.controls.session.layer_document().unwrap();
    assert_eq!(doc.mix_base_layer(), Some(LayerId(layer.0)));
    assert_eq!(stack(&studio), [layer]);
    assert!(matches!(
        layers::material_layer(&studio.controls.session, layer)
            .unwrap()
            .source,
        layers::MaterialPropertiesSource::Photo(_)
    ));
    let frame = studio.settle();
    workspace_item(&frame, "mix-base-covers");
    assert!(studio.layout().height_blend.is_none());
    assert!(studio.layout().property_sections[2].is_none());
    assert!(!studio.layout().layer_rows.contains_key(&None));
    studio.controls.action(UiAction::UndoShortcut);
    assert!(stack(&studio).is_empty());
}

#[test]
fn empty_mix_starts_from_card_or_builtin_smart_material() {
    for from_library in [false, true] {
        let mut studio = Studio::new([1280., 800.], 1.);
        studio.controls = Controls::new_material();
        studio.settle();
        studio.click(
            studio
                .layout()
                .workspace_tab(WorkspaceMode::Mix)
                .unwrap()
                .center(),
        );
        let frame = studio.settle();
        workspace_item(&frame, "mix-start-hint");
        assert!(studio.controls.session.snapshot().is_none());
        if from_library {
            studio.click(workspace_item(&frame, "library-filter-smart"));
            studio.settle();
            let tile = studio.layout().library_items[0].center();
            studio.click(tile);
        } else {
            studio.click(workspace_item(&frame, "mix-start"));
            studio.confirm_new_mix();
        }
        let frame = studio.settle();
        let doc = studio.controls.session.layer_document().unwrap();
        assert!(doc.has_mix_placeholder());
        assert!(!studio.layout().layer_rows.contains_key(&None));
        if from_library {
            assert!(
                matches!(doc.layers.layers.as_slice(), [layer] if matches!(layer.kind, texelith_core::LayerKind::Group { .. }))
            );
        } else {
            assert!(doc.layers.is_empty());
            workspace_item(&frame, "mix-add-material");
        }
        studio.click(studio.layout().workspace_tabs[0].unwrap().center());
        studio.settle();
        for mode in [WorkspaceMode::Generate, WorkspaceMode::Tile] {
            studio.click(studio.layout().workspace_tab(mode).unwrap().center());
            studio.settle();
            assert!(studio.controls.session.snapshot().is_none());
            assert_eq!(studio.controls.session.view_state().workspace, mode);
        }
    }
}

#[test]
fn replacing_material_preserves_the_mix_and_its_history() {
    use crate::input_locale::{DirtyChoice, DropIntent};
    let mut studio = Studio::new([1280., 800.], 1.);
    let original = studio.controls.session.snapshot();
    studio.key(Key::N, Modifiers::CTRL | Modifiers::SHIFT);
    studio.confirm_new_mix();
    assert!(studio.controls.pending_replacement().is_none());
    add_solid(&mut studio);
    let mix = studio.controls.session.snapshot();
    let undo = undo_entries(&studio);
    studio.key(Key::N, Modifiers::CTRL | Modifiers::SHIFT);
    studio.confirm_new_mix();
    assert_eq!(
        studio.controls.pending_replacement(),
        Some(&DropIntent::NewMix)
    );
    studio.controls.resolve_dirty(DirtyChoice::Cancel);
    assert_eq!(studio.controls.session.snapshot(), mix);
    let c = &mut studio.controls;
    assert!(
        c.session
            .layer_document()
            .unwrap()
            .mix_base_layer()
            .is_some()
    );

    let photo = std::path::PathBuf::from("replacement.png");
    c.request_image(photo.clone());
    assert_eq!(c.session.snapshot(), original);
    assert_eq!(c.pending_replacement(), Some(&DropIntent::Image(photo)));
    c.resolve_dirty(DirtyChoice::Discard);
    let [Effect::LoadImage { token, .. }]: [Effect; 1] = c.take_effects().try_into().unwrap()
    else {
        panic!("expected photo import");
    };
    c.complete_import(
        token,
        SourceDescriptor {
            content_hash: [19; 32],
            extent: Extent::new(64, 64).unwrap(),
            interpretation: InputInterpretation::SrgbPhoto,
        },
    )
    .unwrap();
    assert_eq!(c.session.view_state().workspace, WorkspaceMode::Generate);
    assert!(c.session.layer_document().unwrap().base_solid().is_none());
    c.action(UiAction::Request(CommandRequest::SetWorkspace {
        mode: WorkspaceMode::Mix,
    }));
    assert_eq!(c.session.snapshot(), mix);
    assert_eq!(c.session.history().undo_entries, undo);
}

#[test]
fn drop_swatch_on_empty_canvas_then_save_and_reopen_without_uploads() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.controls = Controls::new_material();
    studio
        .controls
        .action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Mix,
        }));
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "library-filter-solids"));
    studio.settle();
    let from = studio.layout().library_items[2].center();
    let to = studio.layout().center.unwrap().center();
    studio.frame(vec![Event::PointerMoved(from)]);
    studio.press(from, true);
    for step in 1..=8 {
        studio.frame(vec![Event::PointerMoved(from.lerp(to, step as f32 / 8.))]);
    }
    studio.press(to, false);
    studio.settle();
    let c = &mut studio.controls;
    let doc = c.session.layer_document().unwrap();
    let base = doc.layers.layer(doc.mix_base_layer().unwrap()).unwrap();
    assert!(matches!(base.kind,
        texelith_core::LayerKind::Material { source: texelith_core::SurfaceSource::Solid(values), .. }
            if values == crate::library::SOLIDS[2].1));
    let graph = c.session.snapshot().unwrap().graph;
    let dir_fixture = crate::test_support::unique_temp_dir("mix-save");
    let dir = dir_fixture.path().to_path_buf();
    let path = dir.join("Clay.texelith.json");
    c.save_project_to(path.clone(), true).unwrap();
    let finish = |c: &mut Controls| {
        let started = std::time::Instant::now();
        while c.project_busy() {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(10),
                "{}",
                c.project_feedback()
            );
            c.poll_project_io();
            std::thread::yield_now();
        }
    };
    finish(c);
    assert!(path.is_file(), "{}", c.project_feedback());
    let mut reopened = Studio::new([1280., 800.], 1.).controls;
    let material = reopened.session.snapshot().unwrap();
    reopened.open_project_path(path.clone());
    finish(&mut reopened);
    assert_eq!(reopened.session.snapshot().unwrap().graph, graph);
    assert_eq!(reopened.session.view_state().workspace, WorkspaceMode::Mix);
    assert!(reopened.take_project_upload().is_none());
    reopened.add_material_solid();
    let edited_mix = reopened.session.snapshot();
    reopened.action(UiAction::Request(CommandRequest::SetWorkspace {
        mode: WorkspaceMode::Generate,
    }));
    assert_eq!(reopened.session.snapshot().unwrap(), material);
    reopened.open_project_path(path.clone());
    finish(&mut reopened);
    assert_eq!(
        reopened.pending_replacement(),
        Some(&crate::input_locale::DropIntent::Project(
            path.canonicalize().unwrap()
        ))
    );
    reopened.resolve_dirty(crate::input_locale::DirtyChoice::Cancel);
    assert_eq!(reopened.session.snapshot(), Some(material));
    reopened.activate_document(crate::controls::DocumentFamily::Mix);
    assert_eq!(reopened.session.snapshot(), edited_mix);
}

fn add_solid(studio: &mut Studio) -> NodeId {
    studio.controls.add_material_solid();
    assert!(
        studio.controls.messages.command.is_empty(),
        "{}",
        studio.controls.messages.command
    );
    studio.settle();
    studio.controls.session.view_state().selected_layer.unwrap()
}

fn selected(studio: &Studio) -> Option<NodeId> {
    studio.controls.session.view_state().selected_layer
}

fn stack(studio: &Studio) -> Vec<NodeId> {
    texelith_core::layer_stack(&studio.controls.session.snapshot().unwrap().graph)
}

fn mask_items(studio: &Studio, node: NodeId) -> Vec<MaskItem> {
    studio
        .controls
        .session
        .layer_document()
        .and_then(|document| document.layers.layer(LayerId(node.0)))
        .and_then(|layer| layer.mask.as_ref())
        .map(|mask| mask.items.clone())
        .unwrap_or_default()
}

#[test]
fn f20_mixer_menus_confirm_flatten_and_identify_external_mask_user() {
    let mut studio = mix_studio([1280., 800.], 1.);
    studio.controls.library.default_folder = Some("target/verify/test-library".into());
    let child = add_solid(&mut studio);
    studio
        .controls
        .action(UiAction::Request(CommandRequest::GroupLayers {
            nodes: vec![child],
        }));
    let group = studio
        .controls
        .session
        .layer_document()
        .unwrap()
        .layers
        .layers[0]
        .id
        .node();
    studio.settle();
    let grip = studio.layout().layer_grips[&group];
    studio.click(egui::pos2(
        grip.left() - crate::theme::XS - 11.,
        grip.center().y,
    ));
    workspace_item(&studio.settle(), "flatten-group");
    studio.key(Key::Escape, Modifiers::NONE);
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "layer-actions"));
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "flatten-all"));
    let frame = studio.settle();
    workspace_item(&frame, "flatten-confirm");
    studio.click(workspace_item(&frame, "library-bake-cancel"));
    studio.settle();
    assert!(studio.controls.library.flatten.confirm.is_none());
    studio
        .controls
        .action(UiAction::Request(CommandRequest::SelectLayer {
            node: Some(group),
        }));
    let user = add_solid(&mut studio);
    studio
        .controls
        .action(UiAction::Request(CommandRequest::EditMaskItem {
            node: user,
            edit: texelith_core::MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: MaskItemKind::Component {
                    source: MaskComponent::Layer {
                        layer: LayerId(child.0),
                        channel: texelith_core::LayerMaskChannel::Coverage,
                        adjustments: Default::default(),
                    },
                    op: MaskOp::Normal,
                    opacity: 1.,
                },
            },
        }));
    let reason = studio.controls.flatten_disabled(Some(group)).unwrap();
    assert!(reason.contains(&studio.controls.flatten_layer_name(user)));
    studio.controls.open_mask_view(user);
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "mask-presets"));
    let frame = studio.settle();
    workspace_item(&frame, "mask-preset-save");
    workspace_item(&frame, "mask-preset-load");
}

fn undo_entries(studio: &Studio) -> usize {
    studio.controls.session.history().undo_entries
}

/// A solid layer with a mask, its stack open and settled.
fn masked_solid(studio: &mut Studio) -> NodeId {
    let node = add_solid(studio);
    studio.controls.add_mask_and_open(node);
    assert!(
        studio.controls.messages.command.is_empty(),
        "{}",
        studio.controls.messages.command
    );
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    node
}

#[test]
fn mask_preset_library_context_stays_open_in_the_preset_menu() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    masked_solid(&mut studio);
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "mask-presets"));
    let menu = studio.settle();
    studio.click(workspace_item(&menu, "mask-preset-load"));
    let presets = studio.settle();
    let pos = workspace_item(&presets, "preset-edges");
    studio.frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        studio.frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    let context = studio.settle();
    studio.click(workspace_item(&context, "library-hide-item"));
    assert!(studio.controls.library.management.is_some());
    let dialog = studio.settle();
    studio.click(workspace_item(&dialog, "library-hide-item"));
    assert!(
        studio
            .controls
            .library
            .settings
            .hidden
            .contains("builtin:preset-edges")
    );
}

fn mask_row(studio: &Studio, id: u64) -> layers::MaskRowRects {
    studio
        .layout()
        .mask_rows
        .iter()
        .find(|row| row.id == id)
        .cloned()
        .expect("mask row")
}

fn open_mask_menu(studio: &mut Studio, component: bool, entry: &str) {
    let button = studio.layout().mask_add[usize::from(!component)].unwrap();
    studio.click(button.center());
    let mut menu = studio.settle();
    if matches!(entry, "mask-image" | "mask-from-layer") {
        studio.click(workspace_item(&menu, "mask-item-texture"));
        menu = studio.settle();
    }
    studio.click(workspace_item(&menu, entry));
    studio.settle();
}

#[test]
fn mix_layer_toolbar_adds_direct_types_in_one_undo_step() {
    let mut studio = mix_studio([1920., 1400.], 1.);
    add_solid(&mut studio);
    for tool in [3, 4, 5, 6, 7] {
        studio.settle();
        let before = undo_entries(&studio);
        studio.click(studio.layout().mix_layer_tools[tool].unwrap().center());
        let node = studio.controls.session.view_state().selected_layer.unwrap();
        let doc = studio.controls.session.layer_document().unwrap();
        let layer = doc.layers.layer(LayerId(node.0)).unwrap();
        match (tool, &layer.kind) {
            (
                3,
                texelith_core::LayerKind::Material {
                    source: texelith_core::SurfaceSource::Solid(_),
                    ..
                },
            )
            | (
                4,
                texelith_core::LayerKind::Material {
                    source: texelith_core::SurfaceSource::Liquid(_),
                    ..
                },
            )
            | (
                5,
                texelith_core::LayerKind::Material {
                    source: texelith_core::SurfaceSource::Noise(_),
                    ..
                },
            )
            | (6, texelith_core::LayerKind::Paint { .. })
            | (7, texelith_core::LayerKind::Group { .. }) => {}
            (tool, kind) => panic!("tool {tool} added {kind:?}"),
        }
        assert_eq!(undo_entries(&studio), before + 1);
        studio.controls.action(UiAction::UndoShortcut);
    }
    for (tool, entry) in [(0, "material-from-photo"), (1, "decal-layer-type")] {
        studio.settle();
        let before = undo_entries(&studio);
        studio.controls.workspace.layer_photo_picker_path = Some("layer.png".into());
        studio.click(studio.layout().mix_layer_tools[tool].unwrap().center());
        let chooser = studio.settle();
        studio.click(workspace_item(&chooser, entry));
        assert_eq!(undo_entries(&studio), before);
        if tool == 0 {
            complete_test_material(&mut studio, 71);
        } else {
            crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 72);
        }
        assert_eq!(undo_entries(&studio), before + 1);
        studio.controls.action(UiAction::UndoShortcut);
    }
    studio.settle();
    let before = undo_entries(&studio);
    studio.click(studio.layout().mix_layer_tools[2].unwrap().center());
    assert_eq!(
        studio.controls.workspace.library_filter,
        super::library::LibraryFilter::Smart
    );
    let frame = studio.settle();
    studio.click(workspace_item(
        &frame,
        crate::library::smart::BUILTINS[0].label,
    ));
    assert_eq!(undo_entries(&studio), before + 1);
}

#[test]
fn mix_imports_mask_image_and_lists_only_earlier_layers() {
    let mut studio = mix_studio([1920., 1400.], 1.);
    let lower = add_solid(&mut studio);
    let node = masked_solid(&mut studio);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/smart/edge-wear.png");
    studio.controls.workspace.layer_photo_picker_path = Some(path.clone());
    open_mask_menu(&mut studio, true, "mask-image");
    let [
        Effect::LoadMaterialMap {
            token,
            channel: texelith_core::OutputPort::Mask,
            ..
        },
    ]: [Effect; 1] = studio.controls.take_effects().try_into().unwrap()
    else {
        panic!("expected mask image import")
    };
    let upload = crate::material_ui::decode_source(
        &path,
        crate::material_ui::ImportKind::Height,
        texelith_core::NormalConvention::OpenGl,
        true,
    )
    .unwrap();
    studio
        .controls
        .complete_material_surface(
            token,
            crate::material_ui::SurfaceImport::Map {
                channel: texelith_core::OutputPort::Mask,
                convention: None,
                library_map: None,
                item: (path, upload.descriptor),
            },
        )
        .unwrap();
    assert!(matches!(
        mask_items(&studio, node).last().unwrap().kind,
        MaskItemKind::Component {
            source: MaskComponent::TextureMap { .. },
            ..
        }
    ));
    studio.settle();
    open_mask_menu(&mut studio, true, "mask-from-layer");
    let targets = &studio.layout().mask_targets;
    assert_eq!(
        targets.keys().copied().collect::<Vec<_>>(),
        [LayerId(lower.0)]
    );
    studio.click(targets[&LayerId(lower.0)].center());
    studio.settle();
    assert_eq!(
        mask_items(&studio, node)
            .last()
            .unwrap()
            .kind
            .layer_target(),
        Some(LayerId(lower.0))
    );
    studio
        .controls
        .action(UiAction::Request(CommandRequest::RemoveLayer {
            node: lower,
        }));
    let frame = studio.settle();
    workspace_item(&frame, "mask-layer-unavailable");
}

/// Drags a slider from `from` to `to` and checks that nothing is committed before the release.
fn drag_in_one_gesture(studio: &mut Studio, from: egui::Pos2, to: egui::Pos2) {
    let history = undo_entries(studio);
    studio.press(from, true);
    for amount in [0.25, 0.5, 0.75, 1.] {
        studio.frame(vec![Event::PointerMoved(from.lerp(to, amount))]);
        assert_eq!(undo_entries(studio), history);
    }
    studio.press(to, false);
    studio.settle();
}

#[test]
fn channel_controls_toggle_and_tag_the_selected_layer() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    studio.open_property_section(0);
    let before = undo_entries(&studio);
    studio.click(studio.layout().channel_enable[1].unwrap().center());
    assert!(
        !layers::material_layer(&studio.controls.session, node)
            .unwrap()
            .channels
            .enabled[1]
    );
    assert_eq!(undo_entries(&studio), before + 1);
    studio.settle();
    let albedo = studio.layout().channel_enable[0].unwrap();
    studio.click(egui::pos2(albedo.left() - 6., albedo.center().y));
    studio.settle();
    let slider = studio
        .controls
        .inspectors
        .parameter_rects
        .iter()
        .find(|(a, rects)| a.parameter == ParameterId::LayerChannels && rects.len() == 2)
        .expect("expanded brightness row")
        .1[0];
    drag_in_one_gesture(
        &mut studio,
        slider.center(),
        egui::pos2(slider.left() + 2., slider.center().y),
    );
    assert_eq!(undo_entries(&studio), before + 2);
    assert!(
        layers::material_layer(&studio.controls.session, node)
            .unwrap()
            .channels
            .albedo
            .brightness
            < 0.
    );
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "channel-reset"));
    assert_eq!(
        layers::material_layer(&studio.controls.session, node)
            .unwrap()
            .channels
            .albedo,
        Default::default()
    );
    studio.settle();
    let grip = studio.layout().layer_grips[&node];
    studio.click(egui::pos2(
        grip.left() - crate::theme::XS - 11.,
        grip.center().y,
    ));
    let menu = studio.settle();
    studio.click(workspace_item(&menu, "colour-tag"));
    studio.settle();
    let swatch = studio
        .layout()
        .tag_swatches
        .iter()
        .find(|(tag, _)| *tag == texelith_core::TagColour::Teal)
        .unwrap()
        .1;
    studio.click(swatch.center());
    let frame = studio.settle();
    let layer = studio
        .controls
        .session
        .layer_document()
        .unwrap()
        .layers
        .layer(LayerId(node.0))
        .unwrap();
    assert_eq!(layer.tag, Some(texelith_core::TagColour::Teal));
    let row = studio.layout().layer_rows[&Some(node)];
    assert!(frame.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::LineSegment { points, stroke }
            if stroke.color == egui::Color32::from_rgb(67, 183, 172)
                && points.iter().all(|p| row.contains(*p)))));
}

#[test]
fn placement_controls_link_scale_warn_reset_and_switch_modes() {
    use texelith_core::{Placement, PlacementMode};
    let mut studio = mix_studio([1920., 1080.], 1.);
    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Material, "wood.jpg".into(), None);
    let node = complete_test_material(&mut studio, 35);
    studio.open_property_section(1);
    let placement = |s: &Studio| {
        layers::material_layer(&s.controls.session, node)
            .unwrap()
            .placement
    };
    let history = undo_entries(&studio);
    let address = ParameterAddress {
        node,
        parameter: ParameterId::LayerPlacement,
    };
    let slider = studio
        .controls
        .inspectors
        .parameter_rects
        .iter()
        .find(|(a, _)| *a == address)
        .unwrap()
        .1[0];
    let from = egui::pos2(slider.left() + 1., slider.center().y);
    let to = egui::pos2(slider.left() + slider.width() * 0.37, from.y);
    drag_in_one_gesture(&mut studio, from, to);
    let scaled = placement(&studio);
    assert_eq!(scaled.scale[0], scaled.scale[1]);
    assert_ne!(scaled.scale, [1.; 2]);
    assert_eq!(undo_entries(&studio), history + 1);
    // Use a fractional repeat count to exercise the rendered warning regardless
    // of pixel rounding in the test slider.
    studio.controls.action(UiAction::Change {
        address: ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        },
        value: texelith_core::ParameterValue::Placement(Placement {
            scale: [1.5; 2],
            ..scaled
        }),
    });
    let frame = studio.settle();
    workspace_item(&frame, "placement-warning");
    studio.click(workspace_item(&frame, "placement-freeform"));
    assert_eq!(placement(&studio).mode, PlacementMode::Freeform);
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "placement-reset"));
    assert_eq!(placement(&studio), Placement::default());
}

#[test]
fn double_click_renames_a_layer_and_control_d_duplicates_it() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let original = add_solid(&mut studio);
    let name = studio.controls.flatten_layer_name(original);
    let frame = studio.settle();
    let position = item(&frame, &name);
    let history = undo_entries(&studio);
    studio.click(position);
    studio.click(position);
    let dialog = studio.settle();
    workspace_item(&dialog, "rename-layer");
    studio.frame(vec![Event::Text("Weathered stone".into())]);
    studio.key(Key::Enter, Modifiers::NONE);
    studio.settle();
    assert_eq!(
        studio.controls.flatten_layer_name(original),
        "Weathered stone"
    );
    assert_eq!(undo_entries(&studio), history + 1);

    studio.key(Key::D, Modifiers::CTRL);
    studio.settle();
    let duplicate = selected(&studio).unwrap();
    assert_ne!(original, duplicate);
    assert_eq!(
        studio.controls.flatten_layer_name(duplicate),
        "Weathered stone"
    );
    assert_eq!(undo_entries(&studio), history + 2);
    studio.key(Key::Z, Modifiers::CTRL);
    assert_eq!(stack(&studio), [original]);
    studio.key(Key::Z, Modifiers::CTRL);
    assert_eq!(studio.controls.flatten_layer_name(original), name);
}

fn group_selected(studio: &mut Studio) -> NodeId {
    let history = undo_entries(studio);
    studio.key(Key::G, Modifiers::CTRL);
    studio.settle();
    assert_eq!(undo_entries(studio), history + 1);
    let group = selected(studio).unwrap();
    assert!(studio.layout().layer_disclosures.contains_key(&group));
    group
}

fn group_children(studio: &Studio, group: NodeId) -> Vec<NodeId> {
    let doc = studio.controls.session.layer_document().unwrap();
    let texelith_core::LayerKind::Group { children } =
        &doc.layers.layer(LayerId(group.0)).unwrap().kind
    else {
        panic!("expected group");
    };
    children.iter().map(|child| child.id.node()).collect()
}

fn drag_layer(studio: &mut Studio, source: NodeId, target: Pos2) {
    let grip = studio.layout().layer_grips[&source].center();
    studio.frame(vec![Event::PointerMoved(grip)]);
    drag_in_one_gesture(studio, grip, target);
}

#[test]
fn group_disclosure_and_mask_slot_work_in_mix() {
    let mut studio = mix_studio([1280., 800.], 1.);
    let layer = add_solid(&mut studio);
    let group = group_selected(&mut studio);
    assert_eq!(group_children(&studio, group), [layer]);
    assert!(
        studio.layout().layer_rows[&Some(group)].top()
            < studio.layout().layer_rows[&Some(layer)].top()
    );

    let history = undo_entries(&studio);
    studio.click(studio.layout().layer_disclosures[&group].center());
    studio.settle();
    assert!(!studio.layout().layer_rows.contains_key(&Some(layer)));
    studio.click(studio.layout().layer_disclosures[&group].center());
    studio.settle();
    assert!(studio.layout().layer_rows.contains_key(&Some(layer)));
    assert_eq!(undo_entries(&studio), history);

    let thumb = studio.layout().mask_thumbs[&group];
    studio.click(thumb.center());
    studio.settle();
    let doc = studio.controls.session.layer_document().unwrap();
    assert!(doc.layers.layer(LayerId(group.0)).unwrap().mask.is_some());
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(group));
    assert_eq!(undo_entries(&studio), history + 1);
}

#[test]
fn dragging_onto_group_middle_and_top_level_edge_changes_parent() {
    let mut studio = mix_studio([1280., 800.], 1.);
    let anchor = add_solid(&mut studio);
    let child = add_solid(&mut studio);
    let group = group_selected(&mut studio);
    let loose = add_solid(&mut studio);
    let history = undo_entries(&studio);
    let revision = studio.controls.render_revision;

    let target = studio.layout().layer_rows[&Some(group)].center();
    drag_layer(&mut studio, loose, target);
    assert_eq!(stack(&studio), [anchor, group]);
    assert_eq!(group_children(&studio, group), [child, loose]);
    assert_eq!(undo_entries(&studio), history + 1);
    assert_eq!(studio.controls.render_revision, revision + 1);

    let row = studio.layout().layer_rows[&Some(group)];
    drag_layer(
        &mut studio,
        loose,
        Pos2::new(row.center().x, row.top() + 2.),
    );
    assert_eq!(stack(&studio), [anchor, group, loose]);
    assert_eq!(group_children(&studio, group), [child]);
    assert_eq!(undo_entries(&studio), history + 2);
    assert_eq!(studio.controls.render_revision, revision + 2);
}

#[test]
fn the_bottom_sibling_cannot_clip_and_clipped_rows_share_the_base() {
    let mut studio = mix_studio([1280., 800.], 1.);
    add_solid(&mut studio);
    let bottom = add_solid(&mut studio);
    let middle = add_solid(&mut studio);
    let top = add_solid(&mut studio);
    studio
        .controls
        .action(UiAction::Request(CommandRequest::GroupLayers {
            nodes: vec![bottom, middle, top],
        }));
    studio.settle();
    let history = undo_entries(&studio);
    let revision = studio.controls.render_revision;
    let (clip, enabled) = studio.layout().layer_clips[&bottom];
    assert!(!enabled);
    studio.click(clip.center());
    studio.settle();
    assert_eq!(undo_entries(&studio), history);
    assert!(studio.controls.messages.command.is_empty());

    for node in [middle, top] {
        let (clip, enabled) = studio.layout().layer_clips[&node];
        assert!(enabled);
        studio.click(clip.center());
        studio.settle();
        assert!(studio.layout().layer_clip_marks.contains(&node));
        let snapshot = studio.controls.session.snapshot().unwrap();
        let clip = snapshot
            .graph
            .material_node(node)
            .unwrap()
            .inputs
            .iter()
            .find(|edge| edge.port == texelith_core::InputPort::Clip)
            .expect("clipping edge");
        assert_eq!(clip.source.node, bottom);
    }
    assert_eq!(undo_entries(&studio), history + 2);
    assert_eq!(studio.controls.render_revision, revision + 2);
}

#[test]
fn a_third_level_group_rejects_grouping_its_child_and_receiving_a_group() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let child = add_solid(&mut studio);
    let inner = group_selected(&mut studio);
    let middle = group_selected(&mut studio);
    let outer = group_selected(&mut studio);
    add_solid(&mut studio);
    let loose_group = group_selected(&mut studio);
    let history = undo_entries(&studio);

    studio
        .controls
        .action(UiAction::Request(CommandRequest::SelectLayer {
            node: Some(child),
        }));
    studio.settle();
    assert!(!studio.layout().group_layers.unwrap().1);
    studio.key(Key::G, Modifiers::CTRL);
    assert_eq!(undo_entries(&studio), history);

    let target = studio.layout().layer_rows[&Some(inner)].center();
    drag_layer(&mut studio, loose_group, target);
    assert_eq!(undo_entries(&studio), history);
    assert_eq!(stack(&studio), [outer, loose_group]);
    assert_eq!(group_children(&studio, inner), [child]);
    assert_eq!(group_children(&studio, middle), [inner]);
    assert!(studio.controls.messages.command.is_empty());
}

#[test]
fn mix_tab_switches_mode_and_the_project_view_keeps_it() {
    let mut studio = Studio::new([1280., 800.], 1.);
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Generate
    );
    let [material, mix, _pack] = studio.layout().workspace_tabs.map(Option::unwrap);
    assert!(material.right() <= mix.left());
    assert!(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Export)
            .is_none()
    );
    studio.click(mix.center());
    studio.settle();
    let view = studio.controls.session.view_state().clone();
    assert_eq!(view.workspace, WorkspaceMode::Mix);
    assert!(studio.layout().library.is_some() && studio.controls.empty_mix());
    assert!(studio.layout().layer_list_area.is_none());
    let saved = SavedView::from(view);
    assert_eq!(saved.workspace, WorkspaceMode::Mix);
    assert_eq!(
        texelith_core::ViewState::from(saved).workspace,
        WorkspaceMode::Mix
    );
}

#[test]
fn l_and_the_chevron_toggle_the_library_and_the_viewport_grows() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let open_center = studio.layout().center.unwrap();
    let open_library = studio.layout().library.unwrap();
    assert!(open_library.width() >= 220.);

    studio.key(Key::L, Modifiers::NONE);
    studio.settle();
    let closed_center = studio.layout().center.unwrap();
    assert!(studio.layout().library.unwrap().width() < 60.);
    assert!(closed_center.width() > open_center.width() + 150.);
    assert_eq!(studio.layout().library_buttons, [None; 3]);

    studio.key(Key::L, Modifiers::NONE);
    studio.settle();
    assert_eq!(studio.layout().center, Some(open_center));

    // The same toggle is reachable by mouse, and a hidden library can be restored.
    studio.click(studio.layout().library_toggle.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.workspace.library_open, Some(false));
    assert!(studio.layout().center.unwrap().width() > open_center.width());
    studio.click(studio.layout().library_toggle.unwrap().center());
    studio.settle();
    assert_eq!(studio.layout().center, Some(open_center));

    // Only Mix has a library: L does nothing elsewhere.
    studio.click(studio.layout().workspace_tabs[0].unwrap().center());
    studio.key(Key::L, Modifiers::NONE);
    studio.settle();
    assert!(studio.layout().library.is_none());
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    assert_eq!(studio.controls.workspace.library_open, Some(true));
}

#[test]
fn library_actions_dispatch_the_material_flows() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let buttons = studio.layout().library_buttons.map(Option::unwrap);
    assert!(studio.layout().library.unwrap().contains_rect(buttons[0]));

    studio.click(buttons[2].center());
    let solid = selected(&studio).unwrap();
    let Some(layers::MaterialLayer {
        source: layers::MaterialPropertiesSource::Solid(values),
        ..
    }) = layers::material_layer(&studio.controls.session, solid)
    else {
        panic!("expected a solid material layer");
    };
    assert_eq!(values, SolidValues::default());
    assert_eq!(stack(&studio), [solid]);

    studio.controls.workspace.layer_photo_picker_path = Some("rock.jpg".into());
    studio.click(buttons[0].center());
    let node = complete_test_material(&mut studio, 71);
    studio.settle();
    assert_eq!(stack(&studio), [solid, node]);
    let Some(layers::MaterialLayer {
        source: layers::MaterialPropertiesSource::Photo(_),
        ..
    }) = layers::material_layer(&studio.controls.session, node)
    else {
        panic!("expected a photo material layer");
    };

    // The set picker is modal, so it comes last.
    studio.controls.native_files.set_picker_paths =
        vec!["rock_nor_dx_2k.png".into(), "a.png".into()];
    studio.click(buttons[1].center());
    let picker = studio.settle();
    input_item(&picker, "native-material-ignore");
    assert!(studio.controls.take_effects().is_empty());
}

#[test]
fn library_search_filters_and_empty_state_are_present() {
    let mut studio = mix_studio([1280., 800.], 1.);
    assert_eq!(
        studio.controls.workspace.library_filter,
        crate::workspace::library::LibraryFilter::All
    );
    for locale in [false, true] {
        crate::material_ui::labels::set_turkish(locale);
        let frame = studio.settle();
        for key in [
            "library-filter-all",
            "library-filter-materials",
            "library-filter-smart",
            "library-filter-solids",
            "library-filter-procedural",
        ] {
            workspace_item(&frame, key);
        }
        studio.click(workspace_item(&frame, "library-filter-procedural"));
        let frame = studio.settle();
        workspace_item(&frame, "material-source-noise");
        workspace_item(&frame, "material-source-liquid");
        studio.click(workspace_item(&frame, "library-filter-materials"));
        workspace_item(&studio.settle(), "library-empty-materials");
    }
    crate::material_ui::labels::set_turkish(false);
}

#[test]
fn base_row_is_last_and_can_neither_be_dragged_nor_deleted() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    let rows = &studio.layout().layer_rows;
    assert_eq!(rows.len(), 2);
    let base = rows[&None];
    assert!(base.top() > rows[&Some(node)].top());
    // Only real layers have a drag grip.
    assert_eq!(
        studio
            .layout()
            .layer_grips
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [node]
    );
    studio.click(base.center());
    assert_eq!(selected(&studio), None);
    studio.settle();
    // Selecting the base shows a hint instead of blend controls.
    assert!(studio.layout().height_blend.is_none() && studio.layout().mask_button.is_none());
    let history = studio.controls.session.history().undo_entries;
    studio.click(studio.layout().delete_layer.unwrap().center());
    assert_eq!(stack(&studio), [node]);
    assert_eq!(studio.controls.session.history().undo_entries, history);
    // Deleting a real layer still works from the same button.
    studio.click(studio.layout().layer_rows[&Some(node)].center());
    assert_eq!(selected(&studio), Some(node));
    studio.settle();
    studio.click(studio.layout().delete_layer.unwrap().center());
    assert!(stack(&studio).is_empty());
}

#[test]
fn mask_thumbnail_opens_the_mask_view_and_back_returns() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    // A layer that can carry a mask always shows its slot, empty until it has one.
    assert!(studio.layout().mask_thumbs.contains_key(&node));
    assert!(studio.layout().mask_rows.is_empty());
    assert!(studio.controls.workspace.mix.mask_view.is_none());
    // Without a mask, expanding Mask offers "+ Mask".
    assert!(!studio.layout().property_sections[2].unwrap().1);
    studio.open_property_section(2);
    let history = studio.controls.session.history().undo_entries;
    studio.click(studio.layout().mask_button.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    assert!(!studio.layout().mask_rows.is_empty() && studio.layout().mask_back.is_some());
    assert!(studio.layout().height_blend.is_none());
    assert!(studio.layout().mask_thumbs.contains_key(&node));

    studio.click(studio.layout().mask_back.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, None);
    assert!(studio.layout().mask_rows.is_empty() && studio.layout().height_blend.is_some());

    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    assert!(!studio.layout().mask_rows.is_empty());
    // A new selection leaves the mask view of the previous layer.
    let other = add_solid(&mut studio);
    assert_eq!(studio.controls.workspace.mix.mask_view, None);
    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    assert_eq!(selected(&studio), Some(node));
    assert_ne!(other, node);
    assert!(!studio.layout().mask_rows.is_empty());
    // Changing the selection leaves the mask view; removing the mask does too.
    studio.click(studio.layout().layer_rows[&Some(other)].center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, None);
    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    studio.click(studio.layout().mask_remove.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, None);
    // The slot stays, empty again.
    assert!(studio.layout().mask_thumbs.contains_key(&node));
    assert!(studio.layout().mask_rows.is_empty());
}

#[test]
fn the_empty_mask_slot_in_a_layer_row_adds_a_mask_and_opens_it() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    let history = studio.controls.session.history().undo_entries;
    assert!(mask_items(&studio, node).is_empty());
    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    assert!(!mask_items(&studio, node).is_empty());
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    // Paint layers cannot carry a mask, so their rows have no slot.
    studio.controls.add_paint_layer();
    studio.settle();
    let paint = selected(&studio).unwrap();
    assert!(!studio.layout().mask_thumbs.contains_key(&paint));
}

#[test]
fn mask_stack_menus_dispatch_the_item_commands_one_undo_step_each() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = masked_solid(&mut studio);
    let start = mask_items(&studio, node);
    assert!(start.len() >= 2);
    assert_eq!(studio.layout().mask_rows.len(), start.len());
    assert!(studio.layout().mask_add.iter().all(Option::is_some));
    let history = undo_entries(&studio);

    // A later component multiplies into the mask built so far.
    open_mask_menu(&mut studio, true, "mask-item-solid");
    assert!(studio.controls.messages.command.is_empty());
    let items = mask_items(&studio, node);
    assert_eq!(items.len(), start.len() + 1);
    let added = items.last().unwrap();
    assert!(matches!(
        added.kind,
        MaskItemKind::Component {
            source: MaskComponent::Solid { .. },
            op: MaskOp::Multiply,
            ..
        }
    ));
    assert_eq!(undo_entries(&studio), history + 1);
    // The new row opens so its parameters are at hand.
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(added.id));

    open_mask_menu(&mut studio, false, "mask-clamp");
    let items = mask_items(&studio, node);
    assert_eq!(items.len(), start.len() + 2);
    assert_eq!(
        items.last().unwrap().kind,
        MaskItemKind::Modifier(MaskModifier::Clamp { min: 0., max: 1. })
    );
    assert_eq!(undo_entries(&studio), history + 2);

    studio.controls.action(UiAction::UndoShortcut);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_items(&studio, node), start);
}

#[test]
fn projection_controls_edit_the_mask_field_in_one_gesture() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = masked_solid(&mut studio);
    open_mask_menu(&mut studio, false, "mask-projection");
    let item = mask_items(&studio, node).pop().unwrap();
    let slider = studio.layout().mask_item_fields[&(item.id, "placement-offset-x")][0];
    let history = undo_entries(&studio);
    drag_in_one_gesture(
        &mut studio,
        slider.center(),
        egui::pos2(slider.right() - 4., slider.center().y),
    );
    let MaskItemKind::Modifier(MaskModifier::Projection { offset, .. }) =
        mask_items(&studio, node).pop().unwrap().kind
    else {
        panic!("expected projection")
    };
    assert!(offset[0] > 0.5);
    assert_eq!(offset[1], 0.);
    assert_eq!(undo_entries(&studio), history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_items(&studio, node).last(), Some(&item));
}

#[test]
fn weathering_items_are_in_the_menus_and_dragging_a_remap_stop_is_one_step() {
    let mut studio = mix_studio([1920., 1400.], 1.);
    let node = masked_solid(&mut studio);
    for (component, key) in [
        (true, "mask-position-gradient"),
        (true, "mask-normal-direction"),
        (false, "mask-distort"),
        (false, "mask-gradient-remap"),
    ] {
        let history = undo_entries(&studio);
        open_mask_menu(&mut studio, component, key);
        assert_eq!(undo_entries(&studio), history + 1);
        assert!(studio.controls.messages.command.is_empty());
    }
    let item = mask_items(&studio, node).pop().unwrap();
    let bar = studio.layout().mask_item_fields[&(item.id, "mask-remap-bar")][0];
    let history = undo_entries(&studio);
    let from = egui::pos2(bar.left() + 6.0, bar.bottom() - 5.0);
    let to = egui::pos2(bar.left() + bar.width() * 0.3, from.y);
    drag_in_one_gesture(&mut studio, from, to);
    let MaskItemKind::Modifier(MaskModifier::GradientRemap { stops }) =
        mask_items(&studio, node).pop().unwrap().kind
    else {
        panic!("expected a gradient remap");
    };
    assert!((0.25..0.35).contains(&stops[0].position));
    assert_eq!(undo_entries(&studio), history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_items(&studio, node).last(), Some(&item));
}

#[test]
fn mask_item_op_and_opacity_edits_are_one_undo_step_each() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = masked_solid(&mut studio);
    let start = mask_items(&studio, node);
    let component = start
        .iter()
        .find(|item| matches!(item.kind, MaskItemKind::Component { .. }))
        .unwrap()
        .clone();
    let MaskItemKind::Component { op, opacity, .. } = component.kind else {
        unreachable!()
    };
    assert_eq!((op, opacity), (MaskOp::Normal, 1.));
    let history = undo_entries(&studio);

    let combo = mask_row(&studio, component.id).op.unwrap();
    studio.click(combo.center());
    let popup = studio.settle();
    studio.click(workspace_item(&popup, "mask-op-subtract"));
    studio.settle();
    let edited = |studio: &Studio| {
        let items = mask_items(studio, node);
        let item = items.iter().find(|i| i.id == component.id).unwrap();
        let MaskItemKind::Component { op, opacity, .. } = item.kind else {
            unreachable!()
        };
        (op, opacity)
    };
    assert_eq!(edited(&studio), (MaskOp::Subtract, 1.));
    assert_eq!(undo_entries(&studio), history + 1);

    // Opening the row shows the opacity slider; one drag is one gesture.
    studio.click(mask_row(&studio, component.id).name.center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(component.id));
    let slider = studio.layout().mask_item_fields[&(component.id, "opacity")][0];
    let from = egui::pos2(slider.right() - 1., slider.center().y);
    let to = egui::pos2(slider.left() + slider.width() * 0.25, from.y);
    drag_in_one_gesture(&mut studio, from, to);
    let (op, opacity) = edited(&studio);
    assert_eq!(op, MaskOp::Subtract);
    assert!(opacity < 0.6, "opacity {opacity}");
    assert_eq!(undo_entries(&studio), history + 2);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(edited(&studio), (MaskOp::Subtract, 1.));
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(edited(&studio), (MaskOp::Normal, 1.));
}

#[test]
fn mask_rows_toggle_reorder_expand_one_at_a_time_and_delete() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = masked_solid(&mut studio);
    let start = mask_items(&studio, node);
    let ids: Vec<_> = start.iter().map(|item| item.id).collect();
    let history = undo_entries(&studio);

    // The eye disables one item.
    studio.click(mask_row(&studio, ids[0]).eye.center());
    studio.settle();
    assert!(!mask_items(&studio, node)[0].enabled);
    assert_eq!(undo_entries(&studio), history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert!(mask_items(&studio, node)[0].enabled);

    // One row is open at a time; clicking it again closes it.
    assert_eq!(studio.controls.workspace.mix.mask_item, None);
    studio.click(mask_row(&studio, ids[0]).name.center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(ids[0]));
    studio.click(mask_row(&studio, ids[1]).name.center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(ids[1]));
    studio.click(mask_row(&studio, ids[1]).name.center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_item, None);
    assert_eq!(undo_entries(&studio), history);

    // Dragging the first row's grip onto the second moves it there.
    let grip = mask_row(&studio, ids[0]).grip.center();
    let target = mask_row(&studio, ids[1]).row.center();
    studio.frame(vec![Event::PointerMoved(grip)]);
    studio.press(grip, true);
    studio.frame(vec![Event::PointerMoved(target)]);
    studio.press(target, false);
    studio.settle();
    let moved: Vec<_> = mask_items(&studio, node).iter().map(|i| i.id).collect();
    assert_eq!(moved[..2], [ids[1], ids[0]]);
    assert_eq!(undo_entries(&studio), history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_items(&studio, node), start);
    // Lay the restored order out again before reading row rects.
    studio.settle();

    // The trash appears on hover and deletes the item; the menu offers the same.
    let trash = mask_row(&studio, ids[1]).trash.center();
    studio.click(trash);
    studio.settle();
    assert_eq!(mask_items(&studio, node).len(), start.len() - 1);
    assert!(mask_items(&studio, node).iter().all(|i| i.id != ids[1]));
    assert_eq!(undo_entries(&studio), history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_items(&studio, node), start);
}

#[test]
fn wrap_and_preserve_details_are_one_undo_step_and_follow_height_blend() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    let values = |studio: &Studio| {
        let layer = layers::material_layer(&studio.controls.session, node).unwrap();
        (layer.wrap, layer.preserve_details, layer.height_blend)
    };
    if !values(&studio).2 {
        studio.click(studio.layout().height_blend.unwrap().center());
        studio.settle();
    }
    assert_eq!(values(&studio), (0., 0., true));
    assert_eq!(studio.layout().height_slider_enabled, [true; 3]);
    let history = undo_entries(&studio);
    let slider = studio.controls.inspector_parameter_rects(ParameterAddress {
        node,
        parameter: ParameterId::HeightWrap,
    })[0];
    let from = slider.center();
    let to = egui::pos2(slider.right() - 4., from.y);
    drag_in_one_gesture(&mut studio, from, to);
    assert!(values(&studio).0 > 0.5);
    assert_eq!(undo_entries(&studio), history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(values(&studio).0, 0.);

    studio.click(studio.layout().preserve_details.unwrap().center());
    studio.settle();
    assert_eq!(values(&studio).1, 1.);
    assert_eq!(undo_entries(&studio), history + 1);
    studio.click(studio.layout().preserve_details.unwrap().center());
    studio.settle();
    assert_eq!(values(&studio).1, 0.);
    assert_eq!(undo_entries(&studio), history + 2);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(values(&studio).1, 1.);
    let address = ParameterAddress {
        node,
        parameter: ParameterId::PreserveDetails,
    };
    assert!(
        studio
            .controls
            .inspector_parameter_rects(address)
            .is_empty()
    );
    studio.open_property_section(3);
    assert_eq!(studio.controls.inspector_parameter_rects(address).len(), 1);

    // Both only act in height-blend mode, so they are off with it.
    studio.click(studio.layout().height_blend.unwrap().center());
    studio.settle();
    assert!(!values(&studio).2);
    assert!(studio.layout().height_slider_enabled.is_empty());
    assert!(studio.layout().preserve_details.is_none());
    assert!(studio.layout().height_invert.is_some());
    let wrap = studio.controls.inspector_parameter_rects(ParameterAddress {
        node,
        parameter: ParameterId::HeightWrap,
    });
    assert!(wrap.is_empty());
}

#[test]
fn the_blend_eye_shows_the_blend_weight_and_off_restores_the_map() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    let snapshot = studio.controls.session.snapshot().unwrap();
    let map = snapshot.graph.selected_output_ref();
    let history = undo_entries(&studio);
    assert!(!studio.controls.mask_view_active());

    studio.open_property_section(3);
    studio.click(studio.layout().blend_eye.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.blend_view, Some(node));
    assert!(studio.controls.mask_view_active());
    assert!(crate::compare::active(&studio.controls));
    // A view change: the session keeps its map, so nothing is saved or undone.
    let shown = studio.controls.session.snapshot().unwrap();
    assert_eq!(shown.graph.selected_output_ref(), map);
    assert_eq!(undo_entries(&studio), history);
    let request = crate::compare::blend_request(shown, node, 1).unwrap();
    assert_eq!(
        request.outputs,
        [(
            MapKind::Mask,
            texelith_core::OutputRef {
                node,
                port: texelith_core::OutputPort::BlendMask,
            }
        )]
        .into()
    );

    // The eye turns it off again.
    studio.click(studio.layout().blend_eye.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.blend_view, None);
    assert!(!studio.controls.mask_view_active());
    assert_eq!(
        studio
            .controls
            .session
            .snapshot()
            .unwrap()
            .graph
            .selected_output_ref(),
        map
    );

    // Picking a map or selecting another layer clears the blend diagnostic.
    for end in 0..3 {
        studio.click(studio.layout().blend_eye.unwrap().center());
        studio.settle();
        assert_eq!(studio.controls.blend_view, Some(node));
        match end {
            0 => studio
                .controls
                .action(UiAction::Request(CommandRequest::SelectMap {
                    map: MapKind::Albedo,
                })),
            1 => studio.click(studio.layout().layer_rows[&None].center()),
            _ => {
                studio.click(studio.layout().workspace_tabs[0].unwrap().center());
                studio.settle();
                studio.click(studio.layout().material_steps[2].unwrap().center());
            }
        }
        studio.settle();
        assert_eq!(studio.controls.blend_view, None, "ending {end}");
        studio.click(
            studio
                .layout()
                .workspace_tab(WorkspaceMode::Mix)
                .unwrap()
                .center(),
        );
        studio.settle();
        if end == 2 {
            assert_eq!(studio.controls.blend_view, Some(node));
            studio.click(studio.layout().blend_eye.unwrap().center());
            studio.settle();
        }
        studio.click(studio.layout().layer_rows[&Some(node)].center());
        studio.settle();
    }
}

#[test]
fn mix_tool_strip_is_visible_and_tools_follow_the_layer() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));
    let material = add_solid(&mut studio);
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));
    assert_eq!(studio.controls.active_paint_tool(), None);

    studio.controls.add_paint_layer();
    studio.settle();
    assert!(studio.layout().tool_rail.is_some());
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    let rail = studio.layout().tool_rail.unwrap();
    let library = studio.layout().library.unwrap();
    let center = studio.layout().center.unwrap();
    assert!(library.right() <= rail.left() && center.contains_rect(rail));

    studio.click(studio.layout().layer_rows[&Some(material)].center());
    studio.settle();
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));
    assert_eq!(studio.controls.active_paint_tool(), None);

    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Decal, "stamp.png".into(), None);
    crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 61);
    studio.settle();
    assert!(studio.layout().tool_rail.is_some());
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );

    // With the base selected the shortcut explains why the brush is disabled.
    studio.click(studio.layout().layer_rows[&None].center());
    studio.settle();
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));
    studio.key(Key::B, Modifiers::NONE);
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Mix
    );
    assert_eq!(studio.controls.active_paint_tool(), None);
    assert_eq!(
        studio.controls.messages.command,
        labels::text("mix-tools-need-layer")
    );
}

#[test]
fn material_paint_edits_decal_properties_and_mask_in_place() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Paint)
            .unwrap()
            .center(),
    );
    studio.settle();
    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Decal, "stamp.png".into(), None);
    let decal = crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 61);
    studio.settle();
    assert_eq!(selected(&studio), Some(decal));
    studio.open_property_section(2);
    let layout = studio.layout();
    assert!(layout.mask_rows.is_empty() && layout.mask_add == [None; 2]);
    let mask = layout.mask_button.unwrap();
    // The transform and channel values stay in Paint.
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );
    assert!(layout.replace_layer_photo.is_some());
    assert!(!layout.decal_options.is_empty());
    studio.click(mask.center());
    studio.settle();
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Paint
    );
    assert_eq!(selected(&studio), Some(decal));
    assert!(studio.layout().mask_add.iter().all(Option::is_some));
}

fn paint_strokes(studio: &Studio, node: NodeId, item: u64) -> Vec<texelith_core::BrushStroke> {
    let document = studio.controls.session.layer_document().unwrap();
    let layer = document.layers.layer(LayerId(node.0)).unwrap();
    let (paint, _) = layer.mask.as_ref().unwrap().paint_node(item).unwrap();
    match &paint.params {
        texelith_core::MaterialNodeParams::PaintMask { strokes, .. } => strokes.clone(),
        _ => unreachable!("paint node"),
    }
}

fn viewport_output(studio: &Studio) -> texelith_core::OutputRef {
    studio
        .controls
        .session
        .snapshot()
        .unwrap()
        .graph
        .selected_output_ref()
}

fn shows_mask(studio: &Studio, node: NodeId) -> bool {
    let graph = studio.controls.session.snapshot().unwrap().graph;
    graph.layer_mask_output(node) == Some(graph.selected_output_ref())
}

#[test]
fn n_and_alt_n_add_paint_components_and_pick_the_brush() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    // The base has no mask to paint.
    studio.key(Key::N, Modifiers::NONE);
    assert_eq!(
        studio.controls.messages.command,
        labels::text("mask-paint-needs-layer")
    );
    let node = add_solid(&mut studio);
    let before = viewport_output(&studio);
    let history = undo_entries(&studio);

    // N creates the mask with a white paint item, in one step, and opens it.
    studio.key(Key::N, Modifiers::NONE);
    studio.settle();
    assert!(
        studio.controls.messages.command.is_empty(),
        "{}",
        studio.controls.messages.command
    );
    let items = mask_items(&studio, node);
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].kind,
        MaskItemKind::Component {
            source: MaskComponent::Paint { white: true },
            op: MaskOp::Normal,
            opacity: 1.,
        }
    );
    assert_eq!(undo_entries(&studio), history + 1);
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(items[0].id));
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert!(studio.layout().tool_rail.is_some());
    assert!(studio.layout().mask_paint_hint.is_some());
    assert!(shows_mask(&studio, node));

    // Alt+N adds a black one below it, which adds what is painted.
    studio.key(Key::N, Modifiers::ALT);
    studio.settle();
    let items = mask_items(&studio, node);
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[1].kind,
        MaskItemKind::Component {
            source: MaskComponent::Paint { white: false },
            op: MaskOp::Add,
            opacity: 1.,
        }
    );
    assert_eq!(undo_entries(&studio), history + 2);
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(items[1].id));
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));

    // Undoing both removes the mask; the brush is put down and the map returns.
    studio.controls.action(UiAction::UndoShortcut);
    studio.controls.action(UiAction::UndoShortcut);
    studio.settle();
    assert!(mask_items(&studio, node).is_empty());
    assert_eq!(studio.controls.active_paint_tool(), None);
    assert_eq!(viewport_output(&studio), before);
}

#[test]
fn a_paint_row_targets_the_brush_and_mask_view_and_leaving_it_restores_both() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let material_output = viewport_output(&studio);
    studio.start_mix();
    let node = masked_solid(&mut studio);
    let before = viewport_output(&studio);
    assert!(!shows_mask(&studio, node));
    open_mask_menu(&mut studio, true, "mask-add-paint-white");
    let item = mask_items(&studio, node).last().unwrap().clone();
    // Later in the stack white multiplies, so it changes nothing until erased.
    assert!(matches!(
        item.kind,
        MaskItemKind::Component {
            source: MaskComponent::Paint { white: true },
            op: MaskOp::Multiply,
            ..
        }
    ));
    // The new row opens, so the brush is ready on the mask.
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(item.id));
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert!(studio.layout().tool_rail.is_some());
    assert!(shows_mask(&studio, node));
    assert!(mask_row(&studio, item.id).clear.is_some());

    // Closing the row puts the brush down and shows the map again.
    studio.click(mask_row(&studio, item.id).name.center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_item, None);
    assert_eq!(studio.controls.active_paint_tool(), None);
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));
    assert_eq!(viewport_output(&studio), before);

    // Other rows keep the tool strip visible without arming the brush.
    let other = mask_items(&studio, node)[0].id;
    studio.click(mask_row(&studio, other).name.center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_item, Some(other));
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));

    // Reopening the paint row picks the brush again; E takes the eraser,
    // and cloning has nothing to sample on a mask.
    studio.click(mask_row(&studio, item.id).name.center());
    studio.settle();
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    assert!(shows_mask(&studio, node));
    studio.key(Key::E, Modifiers::NONE);
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Eraser));
    assert!(!studio.controls.paint_tool_enabled(PaintTool::Clone));

    // Leaving Mix leaves the mask view too.
    studio.click(studio.layout().workspace_tabs[0].unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_paint, None);
    assert_eq!(viewport_output(&studio), material_output);
}

#[test]
fn painting_a_mask_row_dispatches_mask_strokes_and_clear_is_one_undo_step() {
    use crate::inspectors::PaintPhase;
    use texelith_core::MaskMode;
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    studio.key(Key::N, Modifiers::NONE);
    studio.settle();
    let item = studio.controls.workspace.mix.mask_item.unwrap();
    let history = undo_entries(&studio);

    // The brush reveals: on a white item the stored raster (what is hidden)
    // goes down. One stroke is one step.
    studio.controls.paint_at([0.3, 0.5], PaintPhase::Begin);
    assert!(
        studio.controls.messages.command.is_empty(),
        "{}",
        studio.controls.messages.command
    );
    assert!(studio.controls.session.history().active_stroke.is_some());
    studio.controls.paint_at([0.6, 0.5], PaintPhase::Append);
    studio.controls.paint_at([0.6, 0.5], PaintPhase::End);
    assert_eq!(undo_entries(&studio), history + 1);
    let strokes = paint_strokes(&studio, node, item);
    assert_eq!(strokes.len(), 1);
    assert_eq!(strokes[0].brush.mode, MaskMode::Subtract);
    assert!(strokes[0].points.len() > 2);

    // The eraser hides.
    studio.key(Key::E, Modifiers::NONE);
    studio.controls.paint_at([0.5, 0.2], PaintPhase::Begin);
    studio.controls.paint_at([0.5, 0.2], PaintPhase::End);
    assert_eq!(undo_entries(&studio), history + 2);
    assert_eq!(
        paint_strokes(&studio, node, item)[1].brush.mode,
        MaskMode::Add
    );

    // Escape cancels a stroke in progress.
    studio.controls.paint_at([0.1, 0.1], PaintPhase::Begin);
    studio.controls.paint_at([0.2, 0.1], PaintPhase::Append);
    studio.controls.action(UiAction::Escape);
    assert!(studio.controls.session.history().active_stroke.is_none());
    assert_eq!(paint_strokes(&studio, node, item).len(), 2);
    assert_eq!(undo_entries(&studio), history + 2);

    // Clear removes every stroke in one step.
    studio.settle();
    studio.click(mask_row(&studio, item).clear.unwrap().center());
    studio.settle();
    assert!(paint_strokes(&studio, node, item).is_empty());
    assert_eq!(undo_entries(&studio), history + 3);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(paint_strokes(&studio, node, item).len(), 2);
}

#[test]
fn no_stray_map_label_sits_in_mixs_tool_bar() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    add_solid(&mut studio);
    assert!(studio.layout().tool_options.is_none());
    assert!(studio.layout().mix_tools.iter().all(Option::is_some));
}

#[test]
fn mix_layout_fits_both_sizes_and_locales_in_every_state() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        for size in [[960., 600.], [1920., 1080.]] {
            for state in 0..4 {
                let mut studio = mix_studio(size, 1.);
                let node = add_solid(&mut studio);
                if state >= 1 {
                    studio
                        .controls
                        .action(UiAction::Request(CommandRequest::AddMask { node }));
                }
                if state == 2 {
                    studio.controls.open_mask_view(node);
                }
                if state == 3 {
                    studio.controls.workspace.library_open = Some(false);
                }
                studio.settle();
                let layout = studio.layout();
                let tag = format!("{size:?} tr={turkish} state={state}");
                let center = layout.center.unwrap();
                let library = layout.library.unwrap();
                let panel = layout.inspector.expect("Mix opens the right column");
                for rect in [library, center, panel] {
                    assert!(studio.bounds.contains_rect(rect), "{tag}: {rect:?}");
                }
                assert!(
                    library.right() <= center.left() && center.right() <= panel.left(),
                    "{tag}"
                );
                assert!(
                    center.width() > 120. && center.height() > 100.,
                    "{tag}: {center:?}"
                );
                if state != 3 {
                    for rect in layout.library_buttons.map(Option::unwrap) {
                        assert!(
                            library.contains_rect(rect),
                            "{tag}: button {rect:?} outside {library:?}"
                        );
                    }
                }
                let area = layout.mix_panel.unwrap().expand(0.5);
                let rows = layout.layer_rows.values();
                for rect in rows.chain(layout.mask_thumbs.values()) {
                    assert!(
                        area.x_range().contains(rect.left())
                            && area.x_range().contains(rect.right()),
                        "{tag}: row {rect:?} outside {area:?}"
                    );
                }
                for rect in layout
                    .mask_back
                    .iter()
                    .chain(layout.mask_button.iter())
                    .chain(layout.height_blend.iter())
                    .chain(layout.replace_layer_photo.iter())
                    .chain(layout.height_invert.iter())
                    .chain(layout.mask_add.iter().flatten())
                    .chain(layout.mask_remove.iter())
                    .chain(layout.blend_eye.iter())
                {
                    assert!(
                        area.x_range().contains(rect.left())
                            && area.x_range().contains(rect.right()),
                        "{tag}: {rect:?} clipped horizontally by {area:?}"
                    );
                }
                for row in &layout.mask_rows {
                    for rect in [row.row, row.eye, row.name, row.trash, row.grip]
                        .into_iter()
                        .chain(row.op)
                    {
                        assert!(
                            area.x_range().contains(rect.left())
                                && area.x_range().contains(rect.right()),
                            "{tag}: mask row {rect:?} clipped horizontally by {area:?}: {row:?}"
                        );
                    }
                }
                for (_, rects) in &studio.controls.inspectors.parameter_rects {
                    for rect in rects {
                        assert!(
                            area.x_range().contains(rect.left())
                                && area.x_range().contains(rect.right()),
                            "{tag}: slider {rect:?} outside {area:?}"
                        );
                    }
                }
            }
        }
    }
    crate::material_ui::labels::set_turkish(false);
}

mod library {
    //! The Mix library (F-8b): projects baked into project-linked sets.
    use super::*;
    use crate::library::{
        BakeJob, BakePurpose, Baked, SOLIDS, SourceState, normal_path, project_digest, same_path,
    };
    use std::{fs, path::Path, path::PathBuf, time::Instant};
    use texelith_core::OutputPort;

    #[test]
    fn library_context_actions_confirm_rename_and_hide() {
        use egui::{Event, PointerButton};
        let (mut studio, root, project) = library_studio("library-context");
        let external = root.join("External");
        fs::create_dir_all(&external).unwrap();
        let external_project = external.join("Outside.texelith");
        fs::copy(&project, &external_project).unwrap();
        studio.controls.add_library_folder(external);
        studio.controls.remember_recent_project(&project);
        wait_for_scan(&mut studio);
        let right_click = |studio: &mut Studio, index: usize| {
            let pos = studio.layout().library_items[index].center();
            studio.frame(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                studio.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            studio.settle()
        };

        let menu = right_click(&mut studio, 0);
        if cfg!(windows) {
            // Delete goes to the Recycle Bin, which only Windows offers; the
            // confirmation dialog closes with Escape.
            studio.click(workspace_item(&menu, "library-delete"));
            assert!(studio.controls.library.management.is_some());
        }
        // Elsewhere the menu is still open and Escape closes it, so the next
        // right click does not land on one of its items.
        studio.key(Key::Escape, Modifiers::NONE);
        assert!(studio.controls.library.management.is_none());
        assert!(project.is_file());
        let menu = right_click(&mut studio, 0);
        studio.click(workspace_item(&menu, "library-rename"));
        assert!(studio.controls.library.management.is_some());
        studio.settle();
        studio.frame(vec![Event::Text("Updated Brick".into())]);
        let dialog = studio.settle();
        studio.click(workspace_item(&dialog, "library-rename"));
        wait_for_scan(&mut studio);
        let renamed = project.with_file_name("Updated Brick.texelith.json");
        assert!(!project.exists());
        assert!(renamed.is_file());
        assert!(crate::library::thumbnail_path(&renamed).is_file());
        assert_eq!(
            studio.controls.library.settings.recent,
            std::slice::from_ref(&renamed)
        );
        let provenance = texelith_core::SurfaceProvenance {
            path: project.to_string_lossy().into_owned(),
            relative_path: None,
            digest: [0; 32],
            flattened_from: None,
        };
        assert_eq!(
            studio.controls.resolve_provenance(&provenance),
            Some(renamed)
        );

        let menu = right_click(&mut studio, 1);
        studio.click(workspace_item(&menu, "library-hide-item"));
        assert!(studio.controls.library.management.is_some());
        let dialog = studio.settle();
        studio.click(workspace_item(&dialog, "library-hide-item"));
        assert!(external_project.is_file());
        assert_eq!(studio.controls.library.settings.hidden.len(), 1);
        let library_menu = studio.layout().library_menu.unwrap().center();
        studio.click(library_menu);
        let header_menu = studio.settle();
        studio.click(workspace_item(&header_menu, "library-show-hidden"));
        assert!(studio.controls.library.settings.show_hidden);
        studio.key(Key::Escape, Modifiers::NONE);
        let menu = right_click(&mut studio, 1);
        studio.click(workspace_item(&menu, "library-restore"));
        assert!(studio.controls.library.settings.hidden.is_empty());
    }

    #[test]
    fn sending_edits_overwrites_one_copy_and_updates_one_layer() {
        let mut studio = Studio::new([1280., 800.], 1.);
        let folder_fixture = crate::test_support::unique_temp_dir("mix-library-import");
        let folder = folder_fixture.path().to_path_buf();
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/smart/edge-wear.png");
        let descriptor = crate::material_ui::decode_source(
            &source,
            crate::material_ui::ImportKind::Photo,
            NormalConvention::OpenGl,
            false,
        )
        .unwrap()
        .descriptor;
        studio.controls.open_image(source);
        let Effect::LoadImage { token, .. } = studio.controls.take_effects().remove(0) else {
            panic!("expected photo load")
        };
        studio.controls.complete_import(token, descriptor).unwrap();
        studio.controls.library.default_folder = Some(folder);
        let send = |studio: &mut Studio| {
            studio.key(Key::M, Modifiers::CTRL | Modifiers::SHIFT);
            let started = Instant::now();
            while studio.controls.project_busy() {
                assert!(started.elapsed().as_secs() < 10);
                studio.controls.poll_project_io();
                std::thread::yield_now();
            }
            studio
                .controls
                .library
                .queue
                .pop_front()
                .expect("committed copy queues a bake")
        };
        let add = send(&mut studio);
        assert_eq!(add.purpose, BakePurpose::Send { above: None });
        let copy = add.source.clone();
        assert!(copy.is_file());
        let history = undo_entries(&studio);
        let node = finish_bake(&mut studio, add, 31);
        assert_eq!(stack(&studio), [node]);
        assert_eq!(undo_entries(&studio), history + 1);
        studio.controls.action(UiAction::UndoShortcut);
        assert!(stack(&studio).is_empty());
        studio
            .controls
            .action(UiAction::Request(CommandRequest::Redo));
        studio
            .controls
            .action(UiAction::Request(CommandRequest::SetWorkspace {
                mode: WorkspaceMode::Tile,
            }));
        studio.controls.add_paint_layer();
        let update = send(&mut studio);
        assert_eq!(update.purpose, BakePurpose::Update { node });
        assert!(same_path(&update.source, &copy));
        assert_eq!(finish_bake(&mut studio, update, 42), node);
        assert_eq!(stack(&studio), [node]);
        assert_eq!(undo_entries(&studio), history + 2);
        assert_eq!(
            studio.controls.messages.toast.as_ref().unwrap().0,
            labels::text("send-updated")
        );
    }

    fn wait_for_scan(studio: &mut Studio) {
        let deadline = Instant::now() + std::time::Duration::from_secs(20);
        loop {
            studio.frame(Vec::new());
            if studio.controls.library.scanned && !studio.controls.library_scanning() {
                break;
            }
            assert!(Instant::now() < deadline, "library scan timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        studio.settle();
    }

    /// Mix with a library folder holding one saved project, `Brick`.
    fn library_studio(name: &str) -> (Studio, crate::test_support::TempDir, PathBuf) {
        let root = crate::test_support::unique_temp_dir(name);
        fs::create_dir_all(root.join("Library")).unwrap();
        let library = normal_path(&root.join("Library"));
        let project = library.join("Brick.texelith.json");
        fs::write(&project, r#"{"assets":[]}"#).unwrap();
        // A saved thumbnail, so no background thumbnail bake is queued.
        crate::library::write_thumbnail(
            &library.join("Brick.texelith.thumb.png"),
            &egui::ColorImage::new([8, 8], vec![egui::Color32::from_rgb(150, 70, 40); 64]),
        )
        .unwrap();
        let mut studio = mix_studio([1920., 1080.], 1.);
        studio.controls.library.default_folder = Some(library);
        studio.controls.library.scanned = false;
        wait_for_scan(&mut studio);
        (studio, root, project)
    }

    /// Stands in for the GPU bake: maps in a cache folder, the completion the
    /// baker calls, then the decoded set as the material runtime reports it.
    fn finish_bake(studio: &mut Studio, job: BakeJob, hash: u8) -> NodeId {
        let digest = project_digest(&job.source, &mut Default::default()).unwrap();
        let folder = job
            .source
            .parent()
            .unwrap()
            .join(".cache")
            .join(crate::library::hex(&digest));
        fs::create_dir_all(&folder).unwrap();
        for name in ["albedo", "height"] {
            fs::write(folder.join(format!("{name}.png")), b"baked").unwrap();
        }
        let maps = crate::library::baked_maps(&folder, &job.source, digest);
        studio
            .controls
            .finish_library_bake(job, Ok(Baked { folder, maps }));
        let effects = studio.controls.take_effects();
        let Some(Effect::LoadMaterialSet { token, files }) = effects
            .into_iter()
            .find(|e| matches!(e, Effect::LoadMaterialSet { .. }))
        else {
            panic!("expected a set load: {}", studio.controls.messages.command);
        };
        assert_eq!(files.provenance.as_ref().unwrap().digest, digest);
        let decoded = files
            .try_map(|channel, file| {
                let path = studio.controls.take_path(file.clone()).unwrap();
                let (offset, interpretation) = if channel == OutputPort::Albedo {
                    (0, InputInterpretation::SrgbPhoto)
                } else {
                    (1, InputInterpretation::LinearHeight)
                };
                Ok::<_, ()>((
                    path,
                    SourceDescriptor {
                        content_hash: [hash + offset; 32],
                        extent: Extent::new(64, 64).unwrap(),
                        interpretation,
                    },
                ))
            })
            .unwrap();
        studio
            .controls
            .complete_material_surface(
                token,
                crate::material_ui::SurfaceImport::Set(Box::new(decoded)),
            )
            .unwrap();
        studio.settle();
        selected(studio).unwrap()
    }

    #[test]
    fn library_texture_map_loads_the_requested_channel_from_the_bake() {
        let (mut studio, root, project) = library_studio("mask-library-bake");
        let node = masked_solid(&mut studio);
        let before = undo_entries(&studio);
        let index = studio
            .controls
            .library
            .items
            .iter()
            .position(|item| item.path == project)
            .unwrap();
        studio
            .controls
            .add_library_mask_texture(index, node, None, OutputPort::Height);
        let job = studio.controls.library.queue.pop_front().unwrap();
        assert!(matches!(
            job.purpose,
            BakePurpose::MaskTexture {
                channel: OutputPort::Height,
                ..
            }
        ));
        let cache = root.join("baked");
        fs::create_dir_all(&cache).unwrap();
        let height_path = cache.join("height.png");
        fs::write(&height_path, b"baked").unwrap();
        let maps = crate::library::baked_maps(&cache, &job.source, [42; 32]);
        studio.controls.finish_library_bake(
            job,
            Ok(Baked {
                folder: cache,
                maps,
            }),
        );
        let effect = studio
            .controls
            .take_effects()
            .into_iter()
            .find_map(|effect| match effect {
                Effect::LoadMaterialMap {
                    token,
                    source,
                    channel: OutputPort::Mask,
                    ..
                } => Some((token, source)),
                _ => None,
            })
            .expect("baked height requested through the mask image loader");
        assert_eq!(studio.controls.take_path(effect.1).unwrap(), height_path);
        let descriptor = texelith_core::SourceDescriptor {
            content_hash: [42; 32],
            extent: texelith_core::Extent::new(8, 8).unwrap(),
            interpretation: texelith_core::InputInterpretation::LinearHeight,
        };
        studio
            .controls
            .complete_material_surface(
                effect.0,
                crate::material_ui::SurfaceImport::Map {
                    channel: OutputPort::Mask,
                    convention: None,
                    library_map: Some(OutputPort::Height),
                    item: (height_path, descriptor.clone()),
                },
            )
            .unwrap();
        assert!(matches!(
            &mask_items(&studio, node).last().unwrap().kind,
            MaskItemKind::Component {
                source: MaskComponent::TextureMap { library: true, image, .. }, ..
            } if image.source == descriptor
        ));
        assert_eq!(undo_entries(&studio), before + 1);
    }

    fn count_text(output: &FullOutput, text: &str) -> usize {
        output
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, Shape::Text(s) if s.galley.text() == text))
            .count()
    }

    #[test]
    fn builtins_validate_and_insert_as_one_undoable_group_in_a_1k_photo() {
        use crate::library::smart::{BUILTINS, builtin_manifest};

        fn group_depth(layer: &texelith_core::Layer) -> usize {
            match &layer.kind {
                texelith_core::LayerKind::Group { children } => {
                    1 + children.iter().map(group_depth).max().unwrap_or(0)
                }
                _ => 0,
            }
        }

        for (index, builtin) in BUILTINS.iter().enumerate() {
            let manifest = builtin_manifest(index).unwrap_or_else(|error| {
                panic!("{}: {error}", builtin.id);
            });
            manifest.validate().unwrap();
            assert!(manifest.assets.is_empty());
            assert!(manifest.group.smart_sources().is_empty());
            assert!((1..=3).contains(&group_depth(&manifest.group)));
            let [width, height] = builtin.thumbnail().unwrap().size;
            assert_eq!(width, height);
            assert!((1..=crate::library::THUMB_SIZE).contains(&width));

            let extent = Extent::new(1024, 1024).unwrap();
            let mut controls = Controls::new_material();
            controls.open_image("fixture.png".into());
            let Effect::LoadImage { token, .. } = controls.take_effects().remove(0) else {
                panic!("expected photo load");
            };
            controls
                .complete_import(
                    token,
                    SourceDescriptor {
                        content_hash: [11; 32],
                        extent,
                        interpretation: InputInterpretation::SrgbPhoto,
                    },
                )
                .unwrap();
            let before = controls.session.history().undo_entries;
            controls.insert_builtin_smart(index, None).unwrap();
            let document = controls.session.layer_document().unwrap();
            let [group] = &document.layers.layers[..] else {
                panic!("expected one root layer for {}", builtin.id);
            };
            assert_eq!(group.extent, extent);
            assert_eq!(group_depth(group), group_depth(&manifest.group));
            assert!(
                controls.session.snapshot().unwrap().graph.nodes().len()
                    <= texelith_core::MAX_MATERIAL_NODES
            );
            assert_eq!(controls.session.history().undo_entries, before + 1);
            controls.action(UiAction::UndoShortcut);
            assert!(controls.session.layer_document().unwrap().layers.is_empty());
            assert_eq!(controls.session.history().undo_entries, before);
        }
    }

    #[test]
    fn save_group_from_more_menu_and_apply_it_from_smart_materials() {
        let (mut studio, _fixture, project) = library_studio("smart-group");
        let child = add_solid(&mut studio);
        let group = group_selected(&mut studio);
        let more = |studio: &Studio, node| {
            let grip = studio.layout().layer_grips[&node];
            egui::pos2(grip.left() - crate::theme::XS - 11., grip.center().y)
        };
        studio.click(more(&studio, child));
        let menu = studio.settle();
        assert_eq!(count_text(&menu, &labels::text("smart-save-as")), 0);
        studio.key(Key::Escape, Modifiers::NONE);
        studio.settle();
        studio.click(more(&studio, group));
        let menu = studio.settle();
        studio.click(workspace_item(&menu, "smart-save-as"));
        studio.settle();

        let generation = studio.controls.session.snapshot().unwrap().generation;
        let preview = egui::ColorImage::filled([256, 256], egui::Color32::GRAY);
        for map in [MapKind::Albedo, MapKind::Height] {
            studio
                .controls
                .cache_map_thumbnail(map, generation, &preview);
        }
        let form = studio.settle();
        studio.click(workspace_item(&form, "smart-save"));
        let io = crate::io_worker::IoWorker::spawn().unwrap();
        let pump = |studio: &mut Studio| {
            let deadline = Instant::now() + std::time::Duration::from_secs(20);
            while studio.controls.library.smart.busy() {
                studio.controls.pump_smart_io(&io);
                assert!(Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            wait_for_scan(studio);
        };
        pump(&mut studio);
        let folder = project
            .parent()
            .unwrap()
            .join("Smart materials/Group 1.texelith-smart");
        assert!(
            folder.join("smart.json").is_file(),
            "{}",
            studio.controls.library.feedback
        );
        assert!(folder.join("thumb.png").is_file());
        studio.controls.save_smart(group, "Group 1").unwrap();
        pump(&mut studio);
        assert!(folder.with_file_name("Group 1 (2).texelith-smart").is_dir());
        studio.click(studio.layout().layer_rows[&Some(child)].center());
        let frame = studio.settle();
        studio.click(workspace_item(&frame, "library-filter-smart"));
        let smart = studio.settle();
        let builtins = &crate::library::smart::BUILTINS;
        assert_eq!(studio.layout().library_items.len(), builtins.len() + 2);
        workspace_item(&smart, builtins[0].label);
        studio.click(studio.layout().library_items[0].center());
        studio.settle();
        let dust = selected(&studio).unwrap();
        assert_eq!(group_children(&studio, group), [child, dust]);
        let [dust_layer] = group_children(&studio, dust)[..] else {
            panic!("expected the Dust in cavities child layer");
        };
        assert!(mask_items(&studio, dust_layer).iter().any(|item| matches!(
            item.kind,
            MaskItemKind::Component {
                source: MaskComponent::Curvature { .. },
                ..
            }
        )));
        studio.controls.action(UiAction::UndoShortcut);
        studio.settle();
        assert_eq!(group_children(&studio, group), [child]);
        assert_eq!(selected(&studio), Some(child));
        studio.click(studio.layout().library_items[builtins.len()].center());
        pump(&mut studio);
        let pasted = selected(&studio).unwrap();
        assert_eq!(group_children(&studio, group), [child, pasted]);
        let pasted_child = group_children(&studio, pasted)[0];
        assert!(studio.layout().layer_rows.contains_key(&Some(pasted_child)));
    }

    #[test]
    fn clicking_a_saved_project_bakes_it_into_a_linked_layer_named_after_it() {
        let (mut studio, _fixture, project) = library_studio("add");
        assert_eq!(studio.controls.library.items.len(), 1);
        let tile = studio.layout().library_items[0];
        studio.click(tile.center());
        let queued: Vec<_> = studio.controls.library.queue.iter().cloned().collect();
        assert_eq!(
            queued,
            [BakeJob {
                source: normal_path(&project),
                purpose: BakePurpose::Add { above: None },
            }]
        );
        let job = studio.controls.library.queue.pop_front().unwrap();
        let node = finish_bake(&mut studio, job, 31);
        let provenance = studio.controls.layer_provenance(node).unwrap().clone();
        assert!(same_path(Path::new(&provenance.path), &project));
        assert_eq!(
            studio.controls.layer_source_state(node),
            Some(SourceState::Current)
        );
        assert_eq!(stack(&studio), [node]);
        // The tile and the new layer row both read "Brick".
        let frame = studio.settle();
        assert_eq!(count_text(&frame, "Brick"), 2);
        assert!(studio.layout().update_from_project.is_none());
    }

    #[test]
    fn a_changed_source_offers_update_which_replaces_the_maps_in_one_undo_step() {
        let (mut studio, _fixture, project) = library_studio("update");
        studio.click(studio.layout().library_items[0].center());
        let job = studio.controls.library.queue.pop_front().unwrap();
        let node = finish_bake(&mut studio, job, 31);
        let first = studio.controls.layer_provenance(node).unwrap().digest;

        // The project is saved again; the next refresh sees a new digest.
        fs::write(&project, r#"{"assets":[],"saved":2}"#).unwrap();
        studio.controls.refresh_library();
        wait_for_scan(&mut studio);
        assert_eq!(
            studio.controls.layer_source_state(node),
            Some(SourceState::Changed)
        );
        studio.open_property_section(4);
        let update = studio
            .layout()
            .update_from_project
            .expect("Update is offered in the source section");
        studio.click(update.center());
        let job = studio.controls.library.queue.pop_front().unwrap();
        assert_eq!(job.purpose, BakePurpose::Update { node });
        let history = studio.controls.session.history().undo_entries;
        let updated = finish_bake(&mut studio, job, 41);
        assert_eq!(updated, node, "the same layer gets the new maps");
        assert_eq!(studio.controls.session.history().undo_entries, history + 1);
        let second = studio.controls.layer_provenance(node).unwrap().digest;
        assert_ne!(second, first);
        let albedo = |studio: &Studio| match layers::material_layer(&studio.controls.session, node)
            .unwrap()
            .source
        {
            layers::MaterialPropertiesSource::Set(maps) => maps.albedo.clone().unwrap(),
            _ => panic!("expected a set"),
        };
        assert_eq!(albedo(&studio).content_hash, [41; 32]);
        assert_eq!(
            studio.controls.layer_source_state(node),
            Some(SourceState::Current)
        );
        studio.settle();
        assert!(studio.layout().update_from_project.is_none());

        studio.key(Key::Z, Modifiers::COMMAND);
        studio.settle();
        assert_eq!(albedo(&studio).content_hash, [31; 32]);
        assert_eq!(
            studio.controls.layer_provenance(node).unwrap().digest,
            first
        );
        assert_eq!(
            studio.controls.layer_source_state(node),
            Some(SourceState::Changed)
        );
    }

    #[test]
    fn a_missing_source_project_keeps_the_layer_and_says_so() {
        let (mut studio, _fixture, project) = library_studio("missing");
        studio.click(studio.layout().library_items[0].center());
        let job = studio.controls.library.queue.pop_front().unwrap();
        let node = finish_bake(&mut studio, job, 31);
        fs::remove_file(&project).unwrap();
        studio.open_property_section(4);
        let frame = studio.settle();
        assert_eq!(
            studio.controls.layer_source_state(node),
            Some(SourceState::Missing)
        );
        workspace_item(&frame, "library-source-missing");
        assert!(studio.layout().update_from_project.is_none());
        assert_eq!(stack(&studio), [node], "the layer keeps its cached maps");
    }

    #[test]
    fn legacy_photo_base_shows_its_name_and_editing_note() {
        let mut studio = mix_studio([1920., 1080.], 1.);
        // Simulate a legacy saved Mix with a photo base.
        studio.controls.open_image("fixture.png".into());
        let Effect::LoadImage { token, .. } = studio.controls.take_effects().remove(0) else {
            panic!("expected legacy photo base");
        };
        studio
            .controls
            .complete_import(
                token,
                SourceDescriptor {
                    content_hash: [11; 32],
                    extent: Extent::new(64, 64).unwrap(),
                    interpretation: InputInterpretation::SrgbPhoto,
                },
            )
            .unwrap();
        let frame = studio.settle();
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("filename", "fixture.png");
        let name = crate::workspace::labels::format("base-photo", Some(&args));
        item(&frame, &name);
        workspace_item(&frame, "mix-base-hint");
        studio.controls.projects.path = Some("work/Cobblestone.texelith.json".into());
        let frame = studio.settle();
        item(&frame, &name);
    }

    #[test]
    fn solids_add_on_click_and_a_drop_places_them_above_the_target_row() {
        let mut studio = mix_studio([1920., 1080.], 1.);
        let bottom = add_solid(&mut studio);
        let top = add_solid(&mut studio);
        let chips = studio.settle();
        studio.click(workspace_item(&chips, "library-filter-solids"));
        studio.settle();
        let tiles = studio.layout().library_items.clone();
        assert_eq!(tiles.len(), SOLIDS.len());

        // Steel, dragged onto the bottom row, lands between the two.
        let steel = SOLIDS
            .iter()
            .position(|(key, _)| *key == "library-solid-steel")
            .unwrap();
        let from = tiles[steel].center();
        let to = studio.layout().layer_rows[&Some(bottom)].center();
        studio.frame(vec![Event::PointerMoved(from)]);
        studio.press(from, true);
        for step in 1..=8 {
            studio.frame(vec![Event::PointerMoved(
                from + (to - from) * (step as f32 / 8.),
            )]);
        }
        studio.press(to, false);
        studio.settle();
        let added = selected(&studio).unwrap();
        assert_eq!(stack(&studio), [bottom, added, top]);
        let Some(layers::MaterialLayer {
            source: layers::MaterialPropertiesSource::Solid(values),
            ..
        }) = layers::material_layer(&studio.controls.session, added)
        else {
            panic!("expected a solid");
        };
        assert_eq!(values, SOLIDS[steel].1);

        // A click adds above the selected layer.
        studio.click(studio.layout().library_items[0].center());
        let white = selected(&studio).unwrap();
        assert_eq!(stack(&studio), [bottom, added, white, top]);
    }
}

#[test]
fn clicking_the_layer_row_leaves_its_mask_view_and_the_thumbnail_reopens_it() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = masked_solid(&mut studio);
    let name = studio.layout().layer_rows[&Some(node)].center();
    studio.click(name);
    studio.settle();
    assert_eq!(selected(&studio), Some(node));
    assert_eq!(studio.controls.workspace.mix.mask_view, None);
    assert!(studio.layout().mask_rows.is_empty());
    assert!(studio.layout().height_blend.is_some(), "layer properties");
    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    assert!(!studio.layout().mask_rows.is_empty());
}

fn open_layer_menu(studio: &mut Studio, node: NodeId) {
    studio.controls.workspace.layout.layer_menu_items.clear();
    studio.secondary_click(studio.layout().layer_rows[&Some(node)].center());
    studio.settle();
    assert!(
        !studio.layout().layer_menu_items.is_empty(),
        "layer context menu"
    );
}

fn click_layer_menu(studio: &mut Studio, key: &str) {
    let item = studio.layout().layer_menu_items[key];
    studio.click(item.center());
    studio.settle();
}

#[test]
fn right_click_selects_the_row_and_its_menu_edits_in_one_undo_step_each() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let first = add_solid(&mut studio);
    let second = add_solid(&mut studio);
    assert_eq!(selected(&studio), Some(second));
    open_layer_menu(&mut studio, first);
    assert_eq!(selected(&studio), Some(first));
    for key in [
        "rename",
        "duplicate-layer",
        "delete-layer",
        "layer-hide",
        "layer-add-mask",
        "group-layer",
    ] {
        assert!(studio.layout().layer_menu_items.contains_key(key), "{key}");
    }

    let history = undo_entries(&studio);
    let before = stack(&studio).len();
    click_layer_menu(&mut studio, "duplicate-layer");
    assert_eq!(undo_entries(&studio), history + 1);
    assert_eq!(stack(&studio).len(), before + 1);

    open_layer_menu(&mut studio, first);
    let history = undo_entries(&studio);
    click_layer_menu(&mut studio, "layer-add-mask");
    assert_eq!(undo_entries(&studio), history + 1);
    assert!(!mask_items(&studio, first).is_empty());
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(first));

    open_layer_menu(&mut studio, first);
    assert!(studio.layout().layer_menu_items.contains_key("mask-remove"));
    let history = undo_entries(&studio);
    let before = stack(&studio);
    click_layer_menu(&mut studio, "delete-layer");
    assert_eq!(undo_entries(&studio), history + 1);
    assert_eq!(stack(&studio).len(), before.len() - 1);
    assert!(!stack(&studio).contains(&first));
}

#[test]
fn layer_menu_hides_and_groups_the_clicked_row() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let first = add_solid(&mut studio);
    let _second = add_solid(&mut studio);
    open_layer_menu(&mut studio, first);
    click_layer_menu(&mut studio, "layer-hide");
    let doc = studio.controls.session.layer_document().unwrap();
    assert!(!doc.layers.layer(LayerId(first.0)).unwrap().visible);
    open_layer_menu(&mut studio, first);
    assert!(studio.layout().layer_menu_items.contains_key("layer-show"));
    let history = undo_entries(&studio);
    click_layer_menu(&mut studio, "group-layer");
    assert_eq!(undo_entries(&studio), history + 1);
    let doc = studio.controls.session.layer_document().unwrap();
    assert!(doc.layers.walk().any(|layer| matches!(
        &layer.kind,
        texelith_core::LayerKind::Group { children }
            if children.iter().map(|child| child.id.node()).collect::<Vec<_>>() == [first]
    )));
}

#[test]
fn new_mix_dialog_cancels_or_creates_a_named_mix_at_the_chosen_resolution() {
    let mut studio = Studio::new([1280., 800.], 1.);
    let original = studio.controls.session.snapshot();
    studio.key(Key::N, Modifiers::CTRL | Modifiers::SHIFT);
    studio.settle();
    let draft = studio.controls.input.new_mix.clone().expect("dialog");
    assert_eq!(draft.extent, 2048);
    assert_eq!(draft.canvas_extent(), Extent::square(2048));
    assert!(!draft.name.is_empty());
    studio.key(Key::Escape, Modifiers::NONE);
    studio.settle();
    assert!(studio.controls.input.new_mix.is_none());
    assert_eq!(studio.controls.session.snapshot(), original);

    let frame = {
        studio
            .controls
            .input_action(crate::input_locale::InputAction::NewMix);
        studio.settle()
    };
    studio.click(workspace_item(&frame, "new-mix-cancel"));
    studio.settle();
    assert!(studio.controls.input.new_mix.is_none());
    assert_eq!(studio.controls.session.snapshot(), original);

    studio.key(Key::N, Modifiers::CTRL | Modifiers::SHIFT);
    studio.settle();
    let draft = studio.controls.input.new_mix.as_mut().unwrap();
    draft.name = "Dune study".into();
    draft.extent = 4096;
    draft.aspect = 4;
    draft.tall = true;
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "new-mix-create"));
    studio.settle();
    assert!(studio.controls.input.new_mix.is_none());
    let snapshot = studio.controls.session.snapshot().unwrap();
    let extent = snapshot
        .graph
        .material_output_extent(snapshot.graph.selected_output_ref())
        .unwrap();
    assert_eq!((extent.width, extent.height), (1024, 4096));
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Mix
    );
    assert!(
        studio
            .controls
            .session
            .layer_document()
            .unwrap()
            .layers
            .is_empty()
    );
    assert_eq!(studio.controls.title_document_name(), "Dune study");
    assert_eq!(studio.controls.export_options().material_name, "Dune study");
}

#[test]
fn the_next_mix_name_skips_names_in_use() {
    let mut studio = Studio::new([1280., 800.], 1.);
    let first = studio.controls.next_mix_name();
    studio.controls.create_new_mix("", Extent::square(1024));
    studio.settle();
    assert_eq!(studio.controls.title_document_name(), first);
    assert_ne!(studio.controls.next_mix_name(), first);
}

#[test]
fn the_setup_tab_edits_the_plane_size_and_double_sided_in_the_saved_view() {
    use texelith_core::{CommandRequest, PreviewMesh, PreviewSetup};
    let mut studio = mix_studio([1920., 1080.], 1.);
    studio
        .controls
        .action(crate::command_adapter::UiAction::Request(
            CommandRequest::SetMesh {
                mesh: PreviewMesh::Plane,
            },
        ));
    studio
        .controls
        .action(crate::command_adapter::UiAction::Request(
            CommandRequest::SetMode {
                mode: texelith_core::ViewMode::ThreeD,
            },
        ));
    studio.settle();
    studio.click(studio.layout().viewport_buttons["light"].center());
    studio.settle();
    studio.click(studio.layout().viewport_buttons["setup"].center());
    studio.settle();
    for key in ["setup-model", "setup-plane-size", "setup-double-sided"] {
        assert!(studio.layout().viewport_buttons.contains_key(key), "{key}");
    }
    assert_eq!(
        studio.controls.session.view_state().setup,
        PreviewSetup::default()
    );
    studio.click(studio.layout().viewport_buttons["setup-double-sided"].center());
    studio.settle();
    let slider = studio.layout().viewport_buttons["setup-plane-size"];
    // The response spans the slider and its value field; the rail comes first.
    studio.click(slider.left_center() + egui::vec2(70., 0.));
    studio.settle();
    let setup = studio.controls.session.view_state().setup;
    assert!(setup.double_sided);
    assert!(setup.plane_size > PreviewSetup::DEFAULT_PLANE_SIZE);

    // The settings are part of the project view and survive a save and load.
    let saved = serde_json::to_value(SavedView::from(
        studio.controls.session.view_state().clone(),
    ))
    .unwrap();
    let reopened: SavedView = serde_json::from_value(saved).unwrap();
    assert_eq!(texelith_core::ViewState::from(reopened).setup, setup);

    // Out-of-range sizes are refused and leave the view alone.
    studio
        .controls
        .action(crate::command_adapter::UiAction::Request(
            CommandRequest::SetPreviewSetup {
                setup: PreviewSetup {
                    plane_size: 20.,
                    double_sided: false,
                },
            },
        ));
    assert_eq!(studio.controls.session.view_state().setup, setup);
}

/// Opens a row's ⋮ menu with a primary click and returns its entries, then
/// closes it again with a second click on ⋮.
fn layer_more_entries(studio: &mut Studio, node: NodeId) -> Vec<&'static str> {
    studio.settle();
    let more = studio.layout().layer_more[&node];
    studio.click(more.center());
    studio.settle();
    let entries: Vec<_> = studio.layout().layer_menu_items.keys().copied().collect();
    if !entries.is_empty() {
        studio.click(more.center());
        studio.settle();
    }
    entries
}

fn drag_pointer(studio: &mut Studio, from: egui::Pos2, to: egui::Pos2) {
    studio.frame(vec![egui::Event::PointerMoved(from)]);
    studio.press(from, true);
    for step in 1..=8 {
        let pos = from + (to - from) * (step as f32 / 8.);
        studio.frame(vec![egui::Event::PointerMoved(pos)]);
    }
    studio.press(to, false);
    studio.settle();
}

/// V-4b: the report's steps from the start screen. The layer panel keeps
/// taking clicks, a new plane size and F frame the whole plane, and the
/// base and a second material each offer the menu entries that apply.
#[test]
fn the_layer_panel_takes_clicks_after_new_mix_drop_plane_size_and_frame() {
    let mut studio = Studio::new([1456., 819.], 1.);
    studio.controls = Controls::new_material();
    studio.controls.start_screen = true;
    studio.settle();
    let mix_card = studio.layout().start_cards[1].expect("Start a mix");
    studio.click(mix_card.center());
    assert!(studio.controls.input.new_mix.is_some(), "New Mix dialog");
    studio.settle();
    studio.frame(vec![egui::Event::Text("Dune".into())]);
    studio.key(Key::Enter, Modifiers::NONE);
    studio.settle();
    assert!(studio.controls.input.new_mix.is_none());
    assert!(!studio.controls.start_screen);
    assert_eq!(studio.controls.title_document_name(), "Dune");

    // A material card (a solid here; the report used a PBR set).
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "library-filter-solids"));
    studio.settle();
    let tile = studio.layout().library_items[0].center();
    let center = studio.layout().center.unwrap().center();
    drag_pointer(&mut studio, tile, center);
    let layers = stack(&studio);
    assert_eq!(layers.len(), 1, "the dropped material");
    let base = layers[0];
    let entries = layer_more_entries(&mut studio, base);
    for key in ["rename", "duplicate-layer", "delete-layer", "layer-hide"] {
        assert!(entries.contains(&key), "base {key}: {entries:?}");
    }
    assert!(!entries.contains(&"group-layer"), "{entries:?}");

    studio.click(studio.layout().viewport_buttons["light"].center());
    studio.settle();
    studio.click(studio.layout().viewport_buttons["setup"].center());
    studio.settle();
    let slider = studio.layout().viewport_buttons["setup-plane-size"];
    let rail = slider.left_center() + egui::vec2(4., 0.);
    drag_pointer(&mut studio, rail, rail + egui::vec2(120., 0.));
    let size = studio.controls.session.view_state().setup.plane_size;
    assert!(size > 5., "plane size {size}");
    let framed = studio.controls.framed_camera();
    assert_eq!(studio.controls.session.view_state().camera, framed);
    let default_plane = crate::compare::frame_camera_with_fov(
        &texelith_core::PreviewMesh::Plane,
        studio.controls.preview.aspect,
        studio.controls.library.settings.viewport.vertical_fov(),
    );
    assert!(framed.distance > default_plane.distance * 2., "{framed:?}");
    studio.key(Key::Escape, Modifiers::NONE);
    studio.settle();
    assert!(!layer_more_entries(&mut studio, base).is_empty());

    // Moved away, then F over the viewport frames instead of picking Fill.
    let mut camera = studio.controls.session.view_state().camera;
    camera.distance *= 0.5;
    studio
        .controls
        .action(UiAction::Request(CommandRequest::SetCamera { camera }));
    studio.frame(vec![egui::Event::PointerMoved(center)]);
    studio.key(Key::F, Modifiers::NONE);
    studio.settle();
    assert_eq!(studio.controls.session.view_state().camera, framed);
    assert!(
        studio.controls.messages.command.is_empty(),
        "{}",
        studio.controls.messages.command
    );
    assert!(!layer_more_entries(&mut studio, base).is_empty());
    let visible = |studio: &Studio| {
        let doc = studio.controls.session.layer_document().unwrap();
        doc.layers.layer(LayerId(base.0)).unwrap().visible
    };
    for expected in [false, true] {
        studio.click(studio.layout().layer_eyes[&Some(base)].center());
        studio.settle();
        assert_eq!(visible(&studio), expected, "eye toggle");
    }
    studio.controls.workspace.layout.layer_menu_items.clear();
    studio.secondary_click(studio.layout().layer_rows[&Some(base)].center());
    studio.settle();
    assert!(
        !studio.layout().layer_menu_items.is_empty(),
        "base context menu"
    );
    studio.key(Key::Escape, Modifiers::NONE);
    studio.settle();

    let second = add_solid(&mut studio);
    let entries = layer_more_entries(&mut studio, second);
    for key in [
        "rename",
        "duplicate-layer",
        "delete-layer",
        "layer-hide",
        "layer-add-mask",
        "group-layer",
    ] {
        assert!(entries.contains(&key), "material {key}: {entries:?}");
    }
}

#[test]
fn blend_modes_pick_from_the_blend_section_channel_rows_and_show_a_badge() {
    // The first material of an empty mix is its base: it always covers, so it
    // offers no blend modes.
    let mut empty = Studio::new([1920., 1080.], 1.);
    empty.controls.start_mix(None, 2048);
    empty.settle();
    let base = add_solid(&mut empty);
    assert!(empty.controls.is_mix_base(base));
    empty.open_property_section(0);
    assert!(empty.layout().blend_mode.is_none());
    assert!(empty.layout().channel_modes.iter().all(Option::is_none));

    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    assert!(!studio.controls.is_mix_base(node));
    studio.open_property_section(0);
    let modes = studio.layout().channel_modes;
    for (i, port) in texelith_core::LayerChannels::CHANNELS.iter().enumerate() {
        assert_eq!(
            modes[i].is_some(),
            *port != texelith_core::OutputPort::Ao,
            "{port:?}"
        );
    }
    assert!(!studio.layout().blend_badges.contains_key(&node));

    let before = undo_entries(&studio);
    let picker = studio.layout().blend_mode.expect("Blend mode dropdown");
    studio.scroll_property_into_view(picker);
    studio.click(studio.layout().blend_mode.unwrap().center());
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "blend-multiply"));
    studio.settle();
    let layer = layers::material_layer(&studio.controls.session, node).unwrap();
    assert_eq!(layer.blend, texelith_core::LayerBlend::Multiply);
    assert_eq!(undo_entries(&studio), before + 1);
    assert!(studio.layout().blend_badges.contains_key(&node));

    let height = texelith_core::LayerChannels::CHANNELS
        .iter()
        .position(|p| *p == texelith_core::OutputPort::Height)
        .unwrap();
    studio.open_property_section(0);
    let row = studio.layout().channel_modes[height].unwrap();
    studio.scroll_property_into_view(row);
    studio.click(studio.layout().channel_modes[height].unwrap().center());
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "blend-max"));
    studio.settle();
    let layer = layers::material_layer(&studio.controls.session, node).unwrap();
    assert_eq!(
        layer.channels.height_mode,
        texelith_core::HeightBlendMode::Max
    );
    assert_eq!(layer.blend, texelith_core::LayerBlend::Multiply);
    assert_eq!(undo_entries(&studio), before + 2);

    studio
        .controls
        .action(UiAction::Request(CommandRequest::Undo));
    studio.settle();
    let layer = layers::material_layer(&studio.controls.session, node).unwrap();
    assert!(layer.channels.height_mode.is_normal());
    assert_eq!(layer.blend, texelith_core::LayerBlend::Multiply);
}

fn layer_mask(studio: &Studio, node: NodeId) -> Option<texelith_core::MaskStack> {
    studio
        .controls
        .session
        .layer_document()
        .and_then(|d| d.layers.layer(LayerId(node.0)))
        .and_then(|l| l.mask.clone())
}

#[test]
fn a_masked_add_arrives_with_its_generator_open_in_one_undo_step() {
    use texelith_core::GeneratorPreset;
    let mut studio = mix_studio([1600., 1000.], 1.);
    add_solid(&mut studio);
    let before = undo_entries(&studio);
    studio
        .controls
        .arm_masked_add(GeneratorPreset::DirtInCavities);
    let frame = studio.settle();
    // The armed add says so and can be cancelled.
    workspace_item(&frame, "masked-add-cancel");
    let node = add_solid(&mut studio);
    assert_eq!(
        undo_entries(&studio),
        before + 1,
        "layer and mask: one step"
    );
    let mask = layer_mask(&studio, node).expect("the layer arrives masked");
    assert_eq!(
        mask.generator.unwrap().preset,
        GeneratorPreset::DirtInCavities
    );
    assert!(studio.controls.workspace.mix.masked_add.is_none());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix.mask_view, Some(node));
    assert!(
        studio
            .layout()
            .generator_sliders
            .contains_key("generator-amount"),
        "the preset's controls come first"
    );
    // The next plain add is not masked.
    let plain = add_solid(&mut studio);
    assert!(layer_mask(&studio, plain).is_none());
    studio.controls.action(UiAction::UndoShortcut);
    studio.controls.action(UiAction::UndoShortcut);
    studio.settle();
    assert!(!stack(&studio).contains(&node), "one undo removes it");
}

#[test]
fn the_masked_layer_tool_picks_a_generator_then_a_source() {
    use texelith_core::GeneratorPreset;
    let mut studio = mix_studio([1920., 1200.], 1.);
    add_solid(&mut studio);
    studio.settle();
    studio.click(studio.layout().mix_layer_tools[8].unwrap().center());
    studio.settle();
    let tile = studio.layout().generator_tiles["snow-top"];
    studio.click(tile.center());
    let frame = studio.settle();
    assert_eq!(
        studio.controls.workspace.mix.last_generator,
        GeneratorPreset::SnowOnTop
    );
    let before = undo_entries(&studio);
    studio.click(workspace_item(&frame, "material-source-solid"));
    studio.settle();
    assert_eq!(undo_entries(&studio), before + 1);
    let node = selected(&studio).unwrap();
    assert_eq!(
        layer_mask(&studio, node).unwrap().generator.unwrap().preset,
        GeneratorPreset::SnowOnTop
    );
}

#[test]
fn the_adjust_tool_adds_a_layer_with_its_own_controls() {
    let mut studio = mix_studio([1600., 1000.], 1.);
    add_solid(&mut studio);
    studio.settle();
    let before = undo_entries(&studio);
    studio.click(studio.layout().mix_layer_tools[9].unwrap().center());
    let frame = studio.settle();
    assert_eq!(undo_entries(&studio), before + 1);
    let node = selected(&studio).unwrap();
    let layer = studio
        .controls
        .session
        .layer_document()
        .and_then(|d| d.layers.layer(LayerId(node.0)).cloned())
        .unwrap();
    assert_eq!(
        texelith_core::AdjustSettings::of_layer(&layer),
        Some(texelith_core::AdjustSettings::default())
    );
    workspace_item(&frame, "adjust-layer-hint");
    workspace_item(&frame, "adjust-roughness");
}

#[test]
fn quick_ground_from_solids_is_one_named_group_and_one_undo_step() {
    let mut studio = mix_studio([1600., 1000.], 1.);
    add_solid(&mut studio);
    studio.settle();
    let before = undo_entries(&studio);
    studio.controls.build_quick_ground();
    studio.settle();
    assert_eq!(undo_entries(&studio), before + 1);
    let doc = studio.controls.session.layer_document().unwrap();
    let group = doc.layers.layers.last().unwrap();
    assert_eq!(
        group.name.as_deref(),
        Some(super::labels::text("quick-ground-name").as_str())
    );
    let texelith_core::LayerKind::Group { children } = &group.kind else {
        panic!("a group")
    };
    assert_eq!(children.len(), 4, "two materials, dirt and puddles");
    // Named after their sources and roles (the default picks: clay and noise).
    let text = super::labels::text;
    assert_eq!(
        children
            .iter()
            .map(|l| l.name.clone().unwrap_or_default())
            .collect::<Vec<_>>(),
        [
            text("library-solid-clay"),
            text("material-source-noise"),
            text("quick-ground-dirt"),
            text("quick-ground-puddles"),
        ]
    );
    studio.controls.action(UiAction::UndoShortcut);
    studio.settle();
    assert_eq!(undo_entries(&studio), before);
}
