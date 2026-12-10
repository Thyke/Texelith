use super::*;
use crate::{
    controls::LayerPhotoKind,
    inspectors::{PaintPhase, PaintTool},
};
use texelith_core::{
    EvaluationSnapshot, Graph, MaskSource, MaterialGraphDto, NodeId, OutputRef, PaintValues,
    ParameterAddress, ParameterId, ParameterValue, Session, WorkspaceMode,
};

fn select_test_decal(studio: &mut Studio) -> texelith_core::NodeId {
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Decal, "stamp.png".into(), None);
    crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 47)
}

#[test]
fn decal_add_and_replace_buttons_use_the_picked_image_and_keep_the_layer_selected() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.settle();
    studio.controls.workspace.layer_photo_picker_path = Some("emblem.png".into());
    studio.click(studio.layout().add_layer.unwrap().center());
    let popup = studio.settle();
    studio.click(workspace_item(&popup, "decal-layer-type"));
    let node = crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 51);
    studio.settle();
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );
    assert!(studio.layout().layer_rows.contains_key(&Some(node)));
    assert_eq!(
        studio.controls.session.view_state().selected_layer,
        Some(node)
    );
    let before = studio.controls.session.snapshot().unwrap();
    let state = layers::decal(&before.graph, node).unwrap();
    assert_eq!(state.image.extent, Extent::new(48, 32).unwrap());
    assert_eq!(
        studio.controls.project_source_path(state.image),
        Some(std::path::Path::new("emblem.png"))
    );

    studio.controls.workspace.layer_photo_picker_path = Some("replacement.jpg".into());
    studio.click(studio.layout().replace_layer_photo.unwrap().center());
    assert_eq!(
        crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 52),
        node
    );
    let after = studio.controls.session.snapshot().unwrap();
    let replacement = layers::decal(&after.graph, node).unwrap();
    assert_eq!(replacement.image.content_hash, [52; 32]);
    assert_eq!(
        studio.controls.project_source_path(replacement.image),
        Some(std::path::Path::new("replacement.jpg"))
    );
    assert_eq!(texelith_core::layer_stack(&after.graph), [node]);
}

pub(super) fn complete_test_material(studio: &mut Studio, hash: u8) -> texelith_core::NodeId {
    let [effect]: [Effect; 1] = studio
        .controls
        .take_effects()
        .try_into()
        .expect("expected one material photo load");
    let Effect::LoadLayerPhoto { token, source } = effect else {
        panic!("expected material photo load");
    };
    assert!(studio.controls.take_path(source).is_some());
    studio
        .controls
        .complete_layer_photo(
            LayerPhotoKind::Material,
            token,
            SourceDescriptor {
                content_hash: [hash; 32],
                extent: Extent::new(48, 32).unwrap(),
                interpretation: InputInterpretation::SrgbPhoto,
            },
        )
        .unwrap();
    studio.controls.session.view_state().selected_layer.unwrap()
}

#[test]
fn material_layer_menu_adds_above_paint_and_replace_keeps_the_layer_selected() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    studio.controls.add_paint_layer();
    let paint = studio.controls.session.view_state().selected_layer.unwrap();
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    studio.settle();
    studio.controls.workspace.layer_photo_picker_path = Some("rock.jpg".into());
    studio.click(studio.layout().add_layer.unwrap().center());
    let popup = studio.settle();
    assert!(studio.layout().add_material_enabled);
    studio.click(workspace_item(&popup, "material-layer-type"));
    let submenu = studio.settle();
    studio.click(workspace_item(&submenu, "material-from-photo"));
    let node = complete_test_material(&mut studio, 55);
    studio.settle();
    assert!(studio.layout().layer_rows.contains_key(&Some(node)));
    let before = studio.controls.session.snapshot().unwrap();
    assert_eq!(texelith_core::layer_stack(&before.graph), [paint, node]);
    assert_eq!(studio.controls.inspectors.paint_tool, None);
    for tool in [
        PaintTool::Brush,
        PaintTool::Eraser,
        PaintTool::Clone,
        PaintTool::Transform,
    ] {
        assert!(!studio.controls.paint_tool_enabled(tool));
        assert_eq!(
            studio.controls.paint_tool_hint(tool),
            Some("material-layer-tools-disabled")
        );
    }
    let state = layers::material_layer(&studio.controls.session, node).unwrap();
    let layers::MaterialPropertiesSource::Photo(photo) = state.source else {
        panic!("expected photo")
    };
    assert_eq!(
        studio.controls.project_source_path(&photo),
        Some(std::path::Path::new("rock.jpg"))
    );

    studio
        .controls
        .action(UiAction::Request(CommandRequest::SelectLayer {
            node: Some(paint),
        }));
    studio.controls.set_paint_tool(Some(PaintTool::Brush));
    studio.settle();
    let row = studio.layout().layer_rows[&Some(node)];
    studio.click(row.center());
    assert_eq!(
        studio.controls.session.view_state().selected_layer,
        Some(node)
    );
    assert_eq!(studio.controls.inspectors.paint_tool, None);
    studio.settle();

    studio.controls.workspace.layer_photo_picker_path = Some("moss.png".into());
    studio.click(studio.layout().replace_layer_photo.unwrap().center());
    let history = studio.controls.session.history().undo_entries;
    assert_eq!(complete_test_material(&mut studio, 56), node);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    let after = studio.controls.session.snapshot().unwrap();
    assert_eq!(texelith_core::layer_stack(&after.graph), [paint, node]);
    let replacement = layers::material_layer(&studio.controls.session, node).unwrap();
    let layers::MaterialPropertiesSource::Photo(photo) = replacement.source else {
        panic!("expected photo")
    };
    assert_eq!(photo.content_hash, [56; 32]);
    assert_eq!(
        studio.controls.project_source_path(&photo),
        Some(std::path::Path::new("moss.png"))
    );
}

#[test]
fn material_layer_menu_disables_import_without_height() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    // The legacy fixture has a document but no named material outputs.
    studio.controls = Controls::new(true);
    studio.controls.material_mode = true;
    studio.settle();
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.settle();
    studio.controls.workspace.layer_photo_picker_path = Some("rock.jpg".into());
    studio.click(studio.layout().add_layer.unwrap().center());
    let popup = studio.settle();
    assert!(!studio.layout().add_material_enabled);
    studio.click(workspace_item(&popup, "material-layer-type"));
    assert!(studio.controls.take_effects().is_empty());
    assert!(studio.controls.workspace.layer_photo_picker_path.is_some());
}

#[test]
fn material_set_submenu_confirms_corrected_mapping_and_replaces_a_channel() {
    use texelith_core::{NormalConvention, OutputPort};

    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    studio.settle();
    studio.controls.native_files.set_picker_paths =
        vec!["rock_nor_dx_2k.png".into(), "detail.png".into()];
    studio.click(studio.layout().add_layer.unwrap().center());
    let menu = studio.settle();
    studio.click(workspace_item(&menu, "material-layer-type"));
    let submenu = studio.settle();
    studio.click(workspace_item(&submenu, "material-from-set"));
    let confirm = studio.settle();
    assert!(studio.controls.take_effects().is_empty());
    studio.click(input_item(&confirm, "native-material-ignore"));
    let choices = studio.settle();
    studio.click(material_item(&choices, "m1-roughness"));
    let confirm = studio.settle();
    studio.click(input_item(&confirm, "native-material-add"));
    let [Effect::LoadMaterialSet { token, files }]: [Effect; 1] =
        studio.controls.take_effects().try_into().unwrap()
    else {
        panic!("expected material set load");
    };
    assert_eq!(files.normal.as_ref().unwrap().1, NormalConvention::DirectX);
    assert_eq!(files.iter().count(), 2);
    let decoded = files
        .try_map(|channel, file| {
            let path = studio.controls.take_path(file.clone()).unwrap();
            let (hash, interpretation) = if channel == OutputPort::Normal {
                assert_eq!(path, std::path::Path::new("rock_nor_dx_2k.png"));
                (71, InputInterpretation::LinearNormal)
            } else {
                assert_eq!(channel, OutputPort::Roughness);
                assert_eq!(path, std::path::Path::new("detail.png"));
                (72, InputInterpretation::LinearHeight)
            };
            Ok::<_, ()>((
                path,
                SourceDescriptor {
                    content_hash: [hash; 32],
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
    studio.controls.native_files.map_picker_path = Some("new-normal.jpg".into());
    studio.click(studio.layout().replace_material_maps[&MapKind::Normal].center());
    let [
        Effect::LoadMaterialMap {
            channel: OutputPort::Normal,
            convention: Some(NormalConvention::DirectX),
            source,
            ..
        },
    ]: [Effect; 1] = studio.controls.take_effects().try_into().unwrap()
    else {
        panic!("expected DirectX normal replacement");
    };
    assert_eq!(
        studio.controls.take_path(source).unwrap(),
        std::path::Path::new("new-normal.jpg")
    );
}

#[test]
fn material_solid_submenu_adds_defaults_and_drag_is_one_undo_step() {
    let mut studio = Studio::new([960., 600.], 1.);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    studio.settle();
    studio.click(studio.layout().add_layer.unwrap().center());
    let menu = studio.settle();
    studio.click(workspace_item(&menu, "material-layer-type"));
    let submenu = studio.settle();
    studio.click(workspace_item(&submenu, "material-source-solid"));
    let node = studio.controls.session.view_state().selected_layer.unwrap();
    let values = |studio: &Studio| {
        let material = layers::material_layer(&studio.controls.session, node).unwrap();
        let layers::MaterialPropertiesSource::Solid(values) = material.source else {
            panic!("expected solid material")
        };
        values
    };
    assert_eq!(values(&studio), texelith_core::SolidValues::default());
    studio.settle();
    let history = studio.controls.session.history().undo_entries;
    let slider = studio.controls.inspector_parameter_rects(ParameterAddress {
        node,
        parameter: ParameterId::SolidRoughness,
    })[0];
    let from = slider.center();
    let to = egui::pos2(slider.right() - 4.0, from.y);
    studio.press(from, true);
    studio.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
    studio.frame(vec![Event::PointerMoved(to)]);
    studio.press(to, false);
    assert!(values(&studio).roughness > 0.5);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(values(&studio), texelith_core::SolidValues::default());
}

fn select_test_material(studio: &mut Studio) -> texelith_core::NodeId {
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Material, "rock.jpg".into(), None);
    let node = complete_test_material(studio, 55);
    studio.settle();
    node
}

#[test]
fn material_layer_height_properties_use_one_undo_step_per_edit() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let node = select_test_material(&mut studio);
    let values = |studio: &Studio| {
        let data = layers::material_layer(&studio.controls.session, node).unwrap();
        (
            data.offset,
            data.softness,
            data.height_blend,
            data.cover_from_above,
        )
    };
    let history = studio.controls.session.history().undo_entries;
    assert_eq!(values(&studio), (0., 0.25, true, false));
    assert_eq!(studio.layout().height_slider_enabled, [true, true]);
    let offset = studio.controls.inspector_parameter_rects(ParameterAddress {
        node,
        parameter: ParameterId::HeightOffset,
    })[0];
    let from = offset.center();
    let to = egui::pos2(offset.right() - 4., from.y);
    studio.press(from, true);
    studio.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
    studio.frame(vec![Event::PointerMoved(to)]);
    studio.press(to, false);
    assert!(values(&studio).0 > 0.5);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(values(&studio).0, 0.);

    studio.click(studio.layout().height_blend.unwrap().center());
    studio.settle();
    assert!(!values(&studio).2);
    assert_eq!(studio.layout().height_slider_enabled, [false, false]);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.click(to);
    assert_eq!(values(&studio).0, 0.);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);

    studio.click(studio.layout().height_directions[1].unwrap().center());
    assert!(values(&studio).3);
    assert_eq!(studio.controls.session.history().undo_entries, history + 2);
    studio.controls.action(UiAction::UndoShortcut);
    assert!(!values(&studio).3);
    studio.controls.action(UiAction::UndoShortcut);
    assert!(values(&studio).2);
}

#[test]
fn material_layer_height_scale_drag_uses_one_undo_step_and_stays_enabled() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let node = select_test_material(&mut studio);
    let height_scale = |studio: &Studio| {
        layers::material_layer(&studio.controls.session, node)
            .unwrap()
            .height_scale
    };
    assert_eq!(height_scale(&studio), 1.0);

    // Turning height blend off leaves Height scale interactive because it still scales layer height.
    studio.click(studio.layout().height_blend.unwrap().center());
    studio.settle();
    let history = studio.controls.session.history().undo_entries;
    let slider = studio.controls.inspector_parameter_rects(ParameterAddress {
        node,
        parameter: ParameterId::HeightScale,
    })[0];
    let from = slider.center();
    let to = egui::pos2(slider.right() - 4., from.y);
    studio.press(from, true);
    for amount in [0.25, 0.5, 0.75, 1.0] {
        studio.frame(vec![Event::PointerMoved(from.lerp(to, amount))]);
        assert_eq!(studio.controls.session.history().undo_entries, history);
    }
    studio.press(to, false);
    assert!(height_scale(&studio) > 2.0);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(height_scale(&studio), 1.0);
}

#[test]
fn material_layer_properties_fit_both_locales_at_compact_and_full_sizes() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        for size in [[960., 600.], [1920., 1080.]] {
            let mut studio = Studio::new(size, 1.);
            let node = select_test_material(&mut studio);
            let layout = studio.layout();
            let area = layout.mix_panel.unwrap();
            let parameters = [
                ParameterId::LayerOpacity,
                ParameterId::HeightOffset,
                ParameterId::HeightSoftness,
                ParameterId::HeightScale,
            ];
            for rect in [
                layout.height_blend,
                layout.height_directions[0],
                layout.height_directions[1],
                layout.replace_layer_photo,
            ]
            .map(Option::unwrap)
            .into_iter()
            .chain(parameters.into_iter().flat_map(|parameter| {
                let rects = studio
                    .controls
                    .inspector_parameter_rects(ParameterAddress { node, parameter });
                assert_eq!(rects.len(), 2);
                rects.iter().copied()
            })) {
                assert!(
                    area.contains_rect(rect),
                    "{size:?}, Turkish {turkish}: {rect:?} outside {area:?}"
                );
            }
        }
    }
    crate::material_ui::labels::set_turkish(false);
}

fn add_smart_mask(studio: &mut Studio, layer: NodeId) -> OutputRef {
    let history = studio.controls.session.history().undo_entries;
    let frame = studio.settle();
    // Mix keeps the mask behind "+ Mask" and opens its view; Paint (decals) shows it inline.
    let in_mix = studio.controls.session.view_state().workspace == WorkspaceMode::Mix;
    studio.click(workspace_item(
        &frame,
        if in_mix { "mix-mask-add" } else { "mask-add" },
    ));
    studio.settle();
    let snapshot = studio.controls.session.snapshot().unwrap();
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    layers::layer_mask(&snapshot.graph, layer).expect("layer.add_mask installed the mask")
}

fn mask_value(studio: &Studio, mask: OutputRef, id: ParameterId) -> ParameterValue {
    studio
        .controls
        .session
        .snapshot()
        .unwrap()
        .graph
        .material_node(mask.node)
        .unwrap()
        .params
        .parameter(id)
        .unwrap()
}

#[test]
fn smart_mask_detail_drag_uses_one_undo_step() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let layer = select_test_material(&mut studio);
    let mask = add_smart_mask(&mut studio, layer);
    let parameter = ParameterId::MaskDetail;
    let history = studio.controls.session.history().undo_entries;
    let before = mask_value(&studio, mask, parameter);
    let slider = studio.controls.inspector_parameter_rects(ParameterAddress {
        node: mask.node,
        parameter,
    })[0];

    let from = slider.center();
    let to = egui::pos2(slider.right() - 2., from.y);
    studio.press(from, true);
    for amount in [0.25, 0.5, 0.75, 1.] {
        studio.frame(vec![Event::PointerMoved(from.lerp(to, amount))]);
        assert_eq!(studio.controls.session.history().undo_entries, history);
    }
    studio.press(to, false);

    assert_ne!(mask_value(&studio, mask, parameter), before);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_value(&studio, mask, parameter), before);
}

#[test]
fn smart_mask_source_range_and_seed_each_use_one_undo_step() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let layer = select_test_material(&mut studio);
    let mask = add_smart_mask(&mut studio, layer);
    let history = studio.controls.session.history().undo_entries;

    studio.click(studio.layout().mask_controls.unwrap()[0].center());
    let popup = studio.settle();
    studio.click(workspace_item(&popup, "mask-edges"));
    let snapshot = studio.controls.session.snapshot().unwrap();
    assert_eq!(layers::layer_mask(&snapshot.graph, layer), Some(mask));
    assert_eq!(
        layers::smart_mask(&snapshot.graph, mask).unwrap().source,
        MaskSource::Edges
    );
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);

    let low = ParameterId::MaskLow;
    let high = ParameterId::MaskHigh;
    let assert_ordered = |s: &Studio| {
        let (ParameterValue::Float(low), ParameterValue::Float(high)) =
            (mask_value(s, mask, low), mask_value(s, mask, high))
        else {
            panic!("mask range parameters must be floats");
        };
        assert!(low < high, "mask range {low}..{high}");
    };
    for (parameter, toward_high, original) in [(low, true, 0.2), (high, false, 0.6)] {
        studio.settle();
        let slider = studio.controls.inspector_parameter_rects(ParameterAddress {
            node: mask.node,
            parameter,
        })[0];
        let from = slider.center();
        let to = egui::pos2(
            if toward_high {
                slider.right()
            } else {
                slider.left()
            },
            from.y,
        );
        studio.press(from, true);
        for amount in [0.25, 0.5, 0.75, 1.] {
            studio.frame(vec![Event::PointerMoved(from.lerp(to, amount))]);
            assert_ordered(&studio);
        }
        studio.press(to, false);
        assert_ordered(&studio);
        assert_ne!(
            mask_value(&studio, mask, parameter),
            ParameterValue::Float(original)
        );
        assert_eq!(studio.controls.session.history().undo_entries, history + 2);
        studio.controls.action(UiAction::UndoShortcut);
        assert_eq!(
            mask_value(&studio, mask, parameter),
            ParameterValue::Float(original)
        );
    }

    studio.settle();
    let seed = mask_value(&studio, mask, ParameterId::MaskSeed);
    studio.click(studio.layout().mask_controls.unwrap()[2].center());
    assert_ne!(mask_value(&studio, mask, ParameterId::MaskSeed), seed);
    assert_eq!(studio.controls.session.history().undo_entries, history + 2);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(mask_value(&studio, mask, ParameterId::MaskSeed), seed);

    studio.settle();
    studio.click(studio.layout().mask_controls.unwrap()[1].center());
    assert_eq!(
        mask_value(&studio, mask, ParameterId::Invert),
        ParameterValue::Bool(true)
    );
    assert_eq!(studio.controls.session.history().undo_entries, history + 2);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(
        mask_value(&studio, mask, ParameterId::Invert),
        ParameterValue::Bool(false)
    );
}

#[test]
fn smart_mask_disables_height_sources_for_a_heightless_decal() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let original = studio.controls.session.snapshot().unwrap();
    let mut graph = MaterialGraphDto::from(original.graph);
    graph.outputs.remove(&MapKind::Height);
    studio.controls.session = Session::from_snapshot(EvaluationSnapshot {
        generation: original.generation,
        graph: Graph::try_from(graph).unwrap(),
    });
    studio.settle();
    let decal = select_test_decal(&mut studio);
    let mask = add_smart_mask(&mut studio, decal);
    let history = studio.controls.session.history();
    for source in [
        "mask-edges",
        "mask-cavities",
        "mask-ambient-occlusion",
        "mask-height",
    ] {
        studio.key(Key::Escape, Modifiers::NONE);
        studio.settle();
        studio.click(studio.layout().mask_controls.unwrap()[0].center());
        let popup = studio.settle();
        studio.click(workspace_item(&popup, source));
        // A dispatched disabled source would produce a core error.
        assert!(
            studio.controls.message.is_empty(),
            "{}",
            studio.controls.message
        );
        assert_eq!(studio.controls.session.history(), history);
    }
    let snapshot = studio.controls.session.snapshot().unwrap();
    assert_eq!(
        layers::smart_mask(&snapshot.graph, mask).unwrap().source,
        MaskSource::Noise
    );
}

#[test]
fn smart_mask_view_uses_the_private_output_and_restores_the_previous_map() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let layer = select_test_material(&mut studio);
    let snapshot = studio.controls.session.snapshot().unwrap();
    let previous = snapshot.graph.selected_output_ref();
    assert!(studio.layout().mask_view.is_none());
    let mask = add_smart_mask(&mut studio, layer);
    let history = studio.controls.session.history().undo_entries;

    for mode in [ViewMode::TwoD, ViewMode::ThreeD] {
        studio
            .controls
            .action(UiAction::Request(CommandRequest::SetMode { mode }));
        studio.settle();
        studio.click(studio.layout().mask_view.unwrap().center());
        let snapshot = studio.controls.session.snapshot().unwrap();
        assert_eq!(snapshot.graph.selected_output_ref(), mask);
        let saved = studio.controls.project_snapshot().unwrap();
        assert_eq!(saved.graph.selected_output_ref(), previous);
        assert_eq!(layers::layer_mask(&saved.graph, layer), Some(mask));
        assert!(crate::compare::active(&studio.controls));
        let request = crate::compare::material_request(
            snapshot,
            MapKind::Mask,
            1,
            false,
            studio.controls.session.view_state(),
        )
        .unwrap();
        assert_eq!(request.outputs, [(MapKind::Mask, mask)].into());
        assert_eq!(studio.controls.session.history().undo_entries, history);

        studio
            .controls
            .action(UiAction::Request(CommandRequest::SelectLayer {
                node: None,
            }));
        let snapshot = studio.controls.session.snapshot().unwrap();
        assert_eq!(snapshot.graph.selected_output_ref(), previous);
        studio.settle();
        assert!(studio.layout().mask_view.is_none());
        studio.click(studio.layout().layer_rows[&Some(layer)].center());
    }

    studio.settle();
    studio.click(studio.layout().mask_view.unwrap().center());
    studio.settle();
    // The mask controls sit behind the mask thumbnail in Mix.
    studio.click(studio.layout().mask_thumbs[&layer].center());
    studio.settle();
    studio.click(studio.layout().mask_controls.unwrap()[3].center());
    studio.settle();
    let snapshot = studio.controls.session.snapshot().unwrap();
    assert_eq!(layers::layer_mask(&snapshot.graph, layer), None);
    assert_eq!(snapshot.graph.selected_output_ref(), previous);
    assert!(studio.layout().mask_view.is_none());
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
}

#[test]
fn smart_mask_properties_fit_both_locales_at_compact_and_full_sizes() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        for size in [[960., 600.], [1920., 1080.]] {
            let mut studio = Studio::new(size, 1.);
            let layer = select_test_material(&mut studio);
            let mask = add_smart_mask(&mut studio, layer);
            if let Some(menu) = studio.layout().maps_toggle {
                studio.click(menu.center());
                studio.settle();
                studio.click(studio.layout().mask_view.unwrap().center());
                studio.settle();
                assert!(studio.controls.mask_view_active());
            }
            let area = studio.layout().mix_panel.unwrap();
            let controls = studio.layout().mask_controls.unwrap();
            for rect in controls.into_iter().chain(
                [
                    ParameterId::MaskDetail,
                    ParameterId::MaskLow,
                    ParameterId::MaskHigh,
                    ParameterId::MaskBreakup,
                    ParameterId::MaskNoiseScale,
                ]
                .into_iter()
                .flat_map(|parameter| {
                    studio
                        .controls
                        .inspector_parameter_rects(ParameterAddress {
                            node: mask.node,
                            parameter,
                        })
                        .iter()
                        .copied()
                }),
            ) {
                assert!(
                    area.x_range().contains(rect.left()) && area.x_range().contains(rect.right()),
                    "{size:?}, Turkish {turkish}: {rect:?} outside {area:?}"
                );
            }
            if !area.contains_rect(controls[3]) {
                studio.frame(vec![
                    Event::PointerMoved(area.center()),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        delta: egui::vec2(0., -400.),
                        modifiers: Modifiers::NONE,
                    },
                ]);
                studio.settle();
                let layout = studio.layout();
                assert!(
                    layout
                        .mix_panel
                        .unwrap()
                        .contains_rect(layout.mask_controls.unwrap()[3])
                );
            }
        }
    }
    crate::material_ui::labels::set_turkish(false);
}

#[test]
fn decal_width_field_typing_and_drag_each_create_one_undo_entry() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let node = select_test_decal(&mut studio);
    let width = |s: &Studio| {
        let snap = s.controls.session.snapshot().unwrap();
        layers::decal(&snap.graph, node).unwrap().size[0]
    };
    let original = width(&studio);
    let history = studio.controls.session.history().undo_entries;
    studio.settle();
    let field = studio.layout().decal_fields[&(ParameterId::DecalWidth as u8)].center();
    studio.click(field);
    studio.settle();
    studio.frame(vec![Event::Text("42".into())]);
    studio.key(Key::Enter, Modifiers::NONE);
    assert!((width(&studio) * 64. - 42.).abs() < 1e-4);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(width(&studio), original);

    studio.settle();
    studio.press(field, true);
    let to = field + egui::vec2(16., 0.);
    studio.frame(vec![Event::PointerMoved(to)]);
    studio.press(to, false);
    assert!(width(&studio) > original);
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    studio.controls.action(UiAction::UndoShortcut);
    assert_eq!(width(&studio), original);
}

#[test]
fn decal_toolbar_fits_both_locales_at_compact_and_full_width() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        for size in [[960., 600.], [1920., 1080.]] {
            let mut studio = Studio::new(size, 1.);
            let node = select_test_decal(&mut studio);
            for parameter in [
                ParameterId::DecalRoughnessEnabled,
                ParameterId::DecalMetallicEnabled,
                ParameterId::DecalHeightEnabled,
            ] {
                studio.controls.action(UiAction::Change {
                    address: ParameterAddress { node, parameter },
                    value: ParameterValue::Bool(true),
                });
            }
            let output = studio.settle();
            let layout = studio.layout();
            let bar = layout.tool_options.unwrap();
            let label = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Text(shape)
                        if shape.galley.text()
                            == crate::workspace::labels::text("tool-transform") =>
                    {
                        let rect = shape.galley.rect.translate(shape.pos.to_vec2());
                        bar.contains_rect(rect).then_some(rect)
                    }
                    _ => None,
                })
                .expect("transform label");
            assert!(label.right() < layout.decal_options[0].left());
            assert!(bar.bottom() <= layout.center.unwrap().top());
            assert_eq!(layout.decal_fields.len(), 8);
            assert_eq!(layout.decal_options.len(), 10);
            for (index, rect) in layout.decal_options.iter().enumerate() {
                assert!(
                    bar.contains_rect(*rect),
                    "{size:?}, Turkish {turkish}: {rect:?} outside {bar:?}"
                );
                assert!(
                    layout.decal_options[..index]
                        .iter()
                        .all(|other| !rect.intersects(*other)),
                    "{size:?}, Turkish {turkish}"
                );
            }
        }
    }
    crate::material_ui::labels::set_turkish(false);
}

#[test]
fn tool_options_follow_tool_and_channel_toggles_feed_the_next_stroke() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.settle();
    assert_eq!(studio.layout().brush_sliders, [None; 3]);
    studio.controls.add_paint_layer();
    let initial = studio.controls.inspectors.paint.values();
    assert!(initial.color.is_some());
    assert_eq!(
        initial,
        PaintValues {
            color: initial.color,
            ..Default::default()
        }
    );
    studio.settle();
    assert!(studio.layout().brush_sliders.iter().all(Option::is_some));
    for map in [
        MapKind::Albedo,
        MapKind::Roughness,
        MapKind::Height,
        MapKind::Metallic,
    ] {
        studio.click(studio.layout().channel_toggles[&map].center());
        studio.settle();
    }
    let expected = PaintValues {
        color: None,
        roughness: Some(0.85),
        metallic: Some(0.),
        height: Some(0.5),
    };
    assert_eq!(studio.controls.inspectors.paint.values(), expected);
    studio.controls.paint_at([0.5; 2], PaintPhase::Begin);
    studio.controls.paint_at([0.5; 2], PaintPhase::End);
    let snapshot = studio.controls.session.snapshot().unwrap();
    let node = studio.controls.session.view_state().selected_layer.unwrap();
    assert_eq!(
        layers::layer(&snapshot.graph, node).unwrap().strokes[0].paint,
        expected
    );
    for tool in [PaintTool::Eraser, PaintTool::Clone] {
        studio.controls.set_paint_tool(Some(tool));
        studio.settle();
        assert!(studio.layout().brush_sliders.iter().all(Option::is_some));
        assert!(studio.layout().channel_toggles.is_empty());
        assert_eq!(studio.layout().aligned.is_some(), tool == PaintTool::Clone);
    }
}

#[test]
fn viewport_pills_fit_and_side_panel_width_is_stable_in_all_modes() {
    for size in [[960., 600.], [1920., 1080.]] {
        for scale in [1., 1.5, 2.] {
            let mut studio = Studio::new(size, scale);
            let mut width = None;
            for (index, mode) in [
                WorkspaceMode::Generate,
                WorkspaceMode::Tile,
                WorkspaceMode::Paint,
                WorkspaceMode::Export,
            ]
            .into_iter()
            .enumerate()
            {
                studio.click(studio.layout().workspace_tabs[index].unwrap().center());
                studio.settle();
                let layout = studio.layout();
                let inspector = layout.inspector.unwrap();
                assert_eq!(
                    *width.get_or_insert(inspector.width()),
                    inspector.width(),
                    "{mode:?}, {size:?}@{scale}"
                );
                let center = layout.center.unwrap();
                assert!(layout.tool_options.unwrap().bottom() <= center.top());
                let pills: Vec<_> = [
                    layout.viewport_toolbar,
                    layout.tiling_pill,
                    layout.maps,
                    layout.seams_pill,
                    layout.view_bar,
                    layout.environment_pill,
                ]
                .into_iter()
                .flatten()
                .collect();
                for (i, pill) in pills.iter().enumerate() {
                    assert!(
                        center.expand(0.5 / scale).contains_rect(*pill),
                        "{mode:?} {size:?}@{scale}: {pill:?} outside {center:?}"
                    );
                    for other in &pills[..i] {
                        assert!(
                            !pill.intersects(*other),
                            "{mode:?} {size:?}@{scale}: {pill:?} overlaps {other:?}"
                        );
                    }
                }
                assert!(layout.channel_toggles.is_empty());
                assert_eq!(layout.tool_tiles.is_some(), mode == WorkspaceMode::Tile);
                assert_eq!(layout.tool_heatmap.is_some(), mode == WorkspaceMode::Tile);
            }
        }
    }
}

#[test]
fn inspector_release_places_a_clickable_map_dropdown_in_the_resized_viewport() {
    let mut studio = Studio::new([960., 600.], 1.);
    let wide = studio.layout().center.unwrap();
    assert!(studio.layout().inspector.is_none());
    assert!(studio.layout().maps_toggle.is_none());

    let inspector = studio.layout().inspector_toggle.unwrap().center();
    studio.press(inspector, true);
    studio.press(inspector, false);

    let viewport = studio.layout().center.unwrap();
    let dropdown = studio.layout().maps_toggle.unwrap();
    assert!(studio.layout().inspector.is_some());
    assert!(viewport.width() < wide.width());
    assert!(viewport.contains_rect(dropdown));
    studio.press(dropdown.center(), true);
    assert_eq!(studio.layout().maps_toggle, Some(dropdown));
    studio.press(dropdown.center(), false);
    assert_eq!(studio.layout().cards.len(), crate::material_ui::MAPS.len());
}

#[test]
fn clicking_a_pill_does_not_start_a_paint_stroke() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.controls.add_paint_layer();
    studio
        .controls
        .action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::TwoD,
        }));
    let ctx = &studio.context;
    let bounds = studio.bounds;
    let draw = |controls: &mut Controls, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                events,
                focused: true,
                ..Default::default()
            },
            |root| {
                controls.show(root);
                center_slot(root, |ui| {
                    controls.viewport_controls(ui);
                    let rect = ui.available_rect_before_wrap();
                    controls.viewport_gestures(ui, rect);
                });
            },
        );
        output.textures_delta.clear();
    };
    for _ in 0..4 {
        draw(&mut studio.controls, vec![]);
    }
    let button = studio.layout().heatmap.unwrap().center();
    let canvas = studio.controls.inspectors.viewport.unwrap().center();
    let history = studio.controls.session.history().undo_entries;
    for (pos, paints) in [(button, false), (canvas, true)] {
        for pressed in [true, false] {
            draw(
                &mut studio.controls,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(
                studio.controls.session.history().active_stroke.is_some(),
                pressed && paints
            );
        }
    }
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    assert!(
        studio
            .controls
            .take_effects()
            .iter()
            .any(|e| matches!(e, Effect::InspectSeams { enabled: true }))
    );
}

#[test]
fn environment_and_compare_use_the_viewport_state() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let slots = |s: &Studio| {
        let layout = s.layout();
        (
            layout.environment_pill.unwrap(),
            layout.viewport_buttons["sky"],
            layout.viewport_buttons["light"],
            layout.compare.unwrap(),
        )
    };
    let original = slots(&studio);
    studio.controls.preview.hdr_path =
        "A long custom environment filename for the viewport.hdr".into();
    studio.frame(vec![]);
    assert_eq!(slots(&studio), original);
    studio.click(studio.layout().viewport_buttons["sky"].center());
    studio.settle();
    studio.click(studio.layout().viewport_buttons["procedural-sky"].center());
    assert!(studio.controls.preview.hdr_path.is_empty());
    assert!(matches!(
        studio.controls.preview.pending,
        Some(crate::compare::assets::Load::Sky)
    ));

    assert_eq!(slots(&studio), original);
    studio.click(original.2.center());
    assert_eq!(slots(&studio), original);
    studio.settle();
    let slider = studio.layout().viewport_buttons["light-intensity"];
    let intensity = studio.controls.session.view_state().light.intensity;
    studio.click(slider.left_center() + egui::vec2(35., 0.));
    assert_ne!(
        studio.controls.session.view_state().light.intensity,
        intensity
    );
    studio.key(Key::Escape, Modifiers::NONE);
    studio.click(studio.layout().compare.unwrap().center());
    studio.settle();
    studio.click(studio.layout().viewport_buttons["capture-a"].center());
    assert!(studio.controls.session.view_state().capture_a.is_some());
}

#[test]
fn viewport_tiles_zoom_and_seam_actions_dispatch_from_their_pills() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let tiles = studio.layout().tile_counts.unwrap();
    studio.click(tiles[2].center());
    assert_eq!(studio.controls.session.view_state().tiles.count, 3);
    for (key, zoom) in [("zoom-in", 125.), ("zoom-out", 100.), ("fit", 100.)] {
        studio.click(studio.layout().viewport_buttons[key].center());
        assert_eq!(studio.controls.preview.zoom, zoom);
    }
    for (index, expected) in ["offset", "histogram", "splat"].into_iter().enumerate() {
        studio.click(studio.layout().seamless[index].unwrap().center());
        let snapshot = studio.controls.session.snapshot().unwrap();
        assert!(snapshot.graph.material_nodes().iter().any(|n| {
            use texelith_core::{MaterialNodeParams, SeamlessMethod};
            matches!(
                (&n.params, expected),
                (
                    MaterialNodeParams::Seamless {
                        method: SeamlessMethod::OffsetBlend { .. },
                        ..
                    },
                    "offset"
                ) | (
                    MaterialNodeParams::Seamless {
                        method: SeamlessMethod::Histogram { .. },
                        ..
                    },
                    "histogram"
                ) | (
                    MaterialNodeParams::Seamless {
                        method: SeamlessMethod::Splat { .. },
                        ..
                    },
                    "splat"
                )
            )
        }));
    }
}
