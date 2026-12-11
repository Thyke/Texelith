use super::*;
use crate::{
    controls::LayerPhotoKind,
    inspectors::{PaintPhase, PaintTool},
};
use texelith_core::{
    EvaluationSnapshot, Graph, MaterialGraphDto, NodeId, OutputRef, PaintValues, ParameterAddress,
    ParameterId, ParameterValue, Session, WorkspaceMode,
};

fn select_test_decal(studio: &mut Studio) -> texelith_core::NodeId {
    studio.click(studio.layout().material_steps[2].unwrap().center());
    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Decal, "stamp.png".into(), None);
    crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 47)
}

#[test]
fn decal_add_and_replace_buttons_use_the_picked_image_and_keep_the_layer_selected() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(studio.layout().material_steps[2].unwrap().center());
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
    let state = crate::test_support::layers::compiled_decal(&before.graph, node).unwrap();
    assert_eq!(state.image.extent, Extent::new(48, 32).unwrap());
    assert_eq!(
        studio.controls.project_source_path(&state.image),
        Some(std::path::Path::new("emblem.png"))
    );

    studio.controls.workspace.layer_photo_picker_path = Some("replacement.jpg".into());
    studio.click(studio.layout().replace_layer_photo.unwrap().center());
    assert_eq!(
        crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 52),
        node
    );
    let after = studio.controls.session.snapshot().unwrap();
    let replacement = crate::test_support::layers::compiled_decal(&after.graph, node).unwrap();
    assert_eq!(replacement.image.content_hash, [52; 32]);
    assert_eq!(
        studio.controls.project_source_path(&replacement.image),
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
    let mut studio = Studio::new_mix([1920., 1080.], 1.);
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
    studio.click(studio.layout().material_steps[2].unwrap().center());
    studio.settle();
    studio.controls.workspace.layer_photo_picker_path = Some("rock.jpg".into());
    studio.click(studio.layout().add_layer.unwrap().center());
    let popup = studio.settle();
    assert!(!studio.layout().add_material_enabled);
    studio.click(workspace_item(&popup, "material-layer-type"));
    assert!(studio.controls.take_effects().is_empty());
    assert!(studio.controls.workspace.layer_photo_picker_path.is_some());
}

/// Deterministic three-leaf sheet, also used by the native atlas snapshot.
fn leaf_sheet() -> Vec<std::path::PathBuf> {
    use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/verify/atlas-fixture");
    std::fs::create_dir_all(&folder).unwrap();
    let (width, height) = (384, 256);
    let mut color = Vec::new();
    let mut opacity = Vec::new();
    let mut relief = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let mut rgb = [0; 3];
            let mut alpha = 0;
            let mut h = 0;
            for (cx, cy, length, radius, angle, tint) in [
                (88., 75., 71., 35., -0.48_f32, [130., 153., 39.]),
                (280., 85., 68., 28., 0.74, [197., 118., 38.]),
                (178., 193., 79., 32., -0.16, [74., 137., 67.]),
            ] {
                let (sin, cos) = angle.sin_cos();
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let u = (dx * cos + dy * sin) / length;
                let v = (dy * cos - dx * sin) / radius;
                let edge = (1. - u * u) * (1. - 0.08 * (17. * u).cos().abs());
                if v.abs() < edge {
                    let rib = (1. - 13. * v.abs()).max(0.);
                    let veins =
                        (1. - ((u * 7. - v.abs() * 2.).fract().abs() - 0.5).abs() * 14.).max(0.);
                    let shade = 0.63 + 0.24 * (1. - v.abs()) + 0.42 * rib + 0.18 * veins;
                    rgb = tint.map(|c| (c * shade) as u8);
                    alpha = ((edge - v.abs()) * radius * 255.).min(255.) as u8;
                    h = (110. + 82. * rib + 30. * veins) as u8;
                }
            }
            color.extend_from_slice(&rgb);
            opacity.push(alpha);
            relief.push(h);
        }
    }
    [
        (
            "leaves_albedo.png",
            PngChannels::Rgb,
            PngColorIntent::Srgb,
            color,
        ),
        (
            "leaves_opacity.png",
            PngChannels::Scalar,
            PngColorIntent::Linear,
            opacity,
        ),
        (
            "leaves_height.png",
            PngChannels::Scalar,
            PngColorIntent::Linear,
            relief,
        ),
    ]
    .into_iter()
    .map(|(name, channels, intent, data)| {
        let path = folder.join(name);
        std::fs::write(
            &path,
            encode_png8(width, height, channels, intent, &data).unwrap(),
        )
        .unwrap();
        path
    })
    .collect()
}

#[test]
fn atlas_menu_defaults_and_region_drag_is_one_undo_step() {
    let mut studio = Studio::new_mix([1920., 1080.], 1.);
    studio.controls.native_files.set_picker_paths = leaf_sheet();
    let library = studio.settle();
    studio.click(workspace_item(&library, "atlas-add"));
    let confirm = studio.settle();
    studio.click(input_item(&confirm, "native-material-add"));
    let [Effect::LoadMaterialSet { token, files }]: [Effect; 1] =
        studio.controls.take_effects().try_into().unwrap()
    else {
        panic!("atlas import");
    };
    let decoded = files
        .try_map(|port, locator| {
            let path = studio.controls.take_path(locator.clone()).unwrap();
            let kind = if port == texelith_core::OutputPort::Albedo {
                ImportKind::Photo
            } else {
                ImportKind::Height
            };
            let upload =
                crate::material_ui::decode_source(&path, kind, NormalConvention::OpenGl, true)?;
            Ok::<_, String>((path, upload.descriptor))
        })
        .unwrap();
    studio
        .controls
        .complete_material_surface(
            token,
            crate::material_ui::SurfaceImport::Set(Box::new(decoded)),
        )
        .unwrap();
    let node = studio.controls.session.view_state().selected_layer.unwrap();
    let material = layers::material_layer(&studio.controls.session, node).unwrap();
    assert_eq!(
        material.placement.mode,
        texelith_core::PlacementMode::Freeform
    );
    assert!(!material.height_blend);
    let before = studio.controls.session.snapshot().unwrap().graph;
    studio.open_property_section(4);
    let frame = studio.settle();
    studio.click(workspace_item(&frame, "atlas-pick"));
    studio.settle();
    assert!(studio.controls.workspace.mix.atlas.is_some());
    let rect = studio.layout().center.unwrap();
    let start = rect.center() - egui::vec2(95., 65.);
    let end = rect.center() + egui::vec2(100., 75.);
    studio.press(start, true);
    studio.frame(vec![Event::PointerMoved(end)]);
    assert_eq!(studio.controls.session.snapshot().unwrap().graph, before);
    studio.press(end, false);
    let after = studio.controls.session.snapshot().unwrap().graph;
    assert_ne!(after, before);
    studio
        .controls
        .action(crate::command_adapter::UiAction::Request(
            CommandRequest::Undo,
        ));
    assert_eq!(studio.controls.session.snapshot().unwrap().graph, before);
}

#[test]
fn material_set_submenu_confirms_corrected_mapping_and_replaces_a_channel() {
    use texelith_core::{NormalConvention, OutputPort};

    let mut studio = Studio::new_mix([1920., 1080.], 1.);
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
    studio.open_property_section(4);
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
    let mut studio = Studio::new_mix([960., 600.], 1.);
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
    studio.open_property_section(4);
    let history = studio.controls.session.history().undo_entries;
    let address = ParameterAddress {
        node,
        parameter: ParameterId::SolidRoughness,
    };
    let slider = studio.controls.inspector_parameter_rects(address)[0];
    studio.scroll_property_into_view(slider);
    let slider = studio.controls.inspector_parameter_rects(address)[0];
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

#[test]
fn procedural_library_and_properties_edit_each_source_in_one_step() {
    for (key, parameter) in [
        ("material-source-noise", ParameterId::NoiseSurface),
        ("material-source-liquid", ParameterId::LiquidSurface),
    ] {
        let mut studio = Studio::new_mix([1600., 1000.], 1.);
        let library = studio.settle();
        studio.click(workspace_item(&library, "library-filter-procedural"));
        studio.settle();
        let index = if key == "material-source-noise" { 0 } else { 1 };
        studio.click(studio.layout().library_items[index].center());
        studio.open_property_section(4);
        let frame = studio.settle();
        let node = studio.controls.session.view_state().selected_layer.unwrap();
        let address = ParameterAddress { node, parameter };
        let get = |studio: &Studio| {
            let graph = studio.controls.session.snapshot().unwrap().graph;
            graph
                .material_node(node)
                .unwrap()
                .params
                .parameter(parameter)
                .unwrap()
        };
        let before = get(&studio);
        let history = studio.controls.session.history().undo_entries;
        if parameter == ParameterId::NoiseSurface {
            studio.click(workspace_item(&frame, "mask-new-seed"));
        } else {
            assert!(studio.layout().height_blend.is_none());
            let slider = studio.controls.inspector_parameter_rects(address)[0];
            let from = slider.center();
            let to = egui::pos2(slider.right() - 4., from.y);
            studio.press(from, true);
            studio.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
            studio.frame(vec![Event::PointerMoved(to)]);
            studio.press(to, false);
        }
        assert_ne!(get(&studio), before);
        assert_eq!(studio.controls.session.history().undo_entries, history + 1);
        studio.controls.action(UiAction::UndoShortcut);
        assert_eq!(get(&studio), before);
    }
}

fn select_test_material(studio: &mut Studio) -> texelith_core::NodeId {
    studio.start_mix();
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
    assert_eq!(studio.layout().height_slider_enabled, [true; 3]);
    studio.open_property_section(3);
    assert_eq!(studio.layout().height_slider_enabled, [true; 3]);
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
    assert!(studio.layout().height_slider_enabled.is_empty());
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
fn fill_and_cover_sit_directly_below_the_last_blend_control() {
    for size in [[960., 600.], [1920., 1080.]] {
        let mut studio = Studio::new(size, 1.);
        select_test_material(&mut studio);
        let assert_row = |studio: &Studio, previous: egui::Rect| {
            let [fill, cover] = studio.layout().height_directions.map(Option::unwrap);
            let next = studio.layout().property_sections[3].unwrap().0;
            let gap = fill.top() - previous.bottom();
            assert!(
                (0. ..=12.).contains(&gap),
                "{size:?}: gap before Fill/Cover is {gap}"
            );
            let gap = next.top() - cover.bottom();
            assert!(
                (0. ..=12.).contains(&gap),
                "{size:?}: gap before More is {gap}"
            );
        };
        assert_row(&studio, studio.layout().preserve_details.unwrap());
        studio.click(studio.layout().height_blend.unwrap().center());
        studio.settle();
        assert_row(&studio, studio.layout().height_blend.unwrap());
    }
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
    studio.open_property_section(3);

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
            studio.open_property_section(3);
            let layout = studio.layout();
            let area = layout.mix_panel.unwrap();
            let parameters = [
                ParameterId::LayerOpacity,
                ParameterId::HeightOffset,
                ParameterId::HeightSoftness,
                ParameterId::HeightScale,
                ParameterId::HeightWrap,
            ];
            for rect in [
                layout.height_blend,
                layout.height_directions[0],
                layout.height_directions[1],
                layout.preserve_details,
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
                    area.expand(0.5).x_range().contains(rect.left())
                        && area.expand(0.5).x_range().contains(rect.right()),
                    "{size:?}, Turkish {turkish}: {rect:?} outside {area:?}"
                );
            }
        }
    }
    crate::material_ui::labels::set_turkish(false);
}

/// Open the selected layer's mask stack in its owning document.
fn add_smart_mask(studio: &mut Studio, layer: NodeId) -> OutputRef {
    studio.open_property_section(2);
    let history = studio.controls.session.history().undo_entries;
    let mut frame = studio.settle();
    // At compact sizes the Properties list is taller than its area: bring "+ Mask" into view.
    let (panel, button) = {
        let layout = studio.layout();
        (
            layout.mix_panel.or(layout.layer_list_area),
            layout.mask_button,
        )
    };
    if let (Some(panel), Some(button)) = (panel, button)
        && !panel.contains_rect(button)
    {
        studio.frame(vec![
            Event::PointerMoved(panel.center()),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                delta: egui::vec2(0., -600.),
                modifiers: Modifiers::NONE,
            },
        ]);
        frame = studio.settle();
    }
    studio.click(workspace_item(&frame, "mix-mask-add"));
    studio.settle();
    let snapshot = studio.controls.session.snapshot().unwrap();
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    snapshot
        .graph
        .layer_mask_output(layer)
        .expect("layer.add_mask installed the mask")
}

#[test]
fn mask_stack_disables_height_components_for_a_heightless_decal() {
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
    add_smart_mask(&mut studio, decal);
    let history = studio.controls.session.history();
    for entry in [
        "mask-edges",
        "mask-cavities",
        "mask-ambient-occlusion",
        "mask-height",
    ] {
        studio.key(Key::Escape, Modifiers::NONE);
        studio.settle();
        studio.click(studio.layout().mask_add[0].unwrap().center());
        let popup = studio.settle();
        studio.click(workspace_item(&popup, entry));
        // A dispatched disabled entry would produce a core error.
        assert!(
            studio.controls.messages.command.is_empty(),
            "{}",
            studio.controls.messages.command
        );
        assert_eq!(studio.controls.session.history(), history);
    }
    // The entries that need no height still work.
    studio.key(Key::Escape, Modifiers::NONE);
    studio.settle();
    studio.click(studio.layout().mask_add[0].unwrap().center());
    let popup = studio.settle();
    studio.click(workspace_item(&popup, "mask-item-solid"));
    assert!(studio.controls.messages.command.is_empty());
    assert_eq!(
        studio.controls.session.history().undo_entries,
        history.undo_entries + 1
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
        assert_eq!(saved.graph.layer_mask_output(layer), Some(mask));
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
    studio.click(studio.layout().mask_remove.unwrap().center());
    studio.settle();
    let snapshot = studio.controls.session.snapshot().unwrap();
    assert_eq!(snapshot.graph.layer_mask_output(layer), None);
    assert_eq!(snapshot.graph.selected_output_ref(), previous);
    assert!(studio.layout().mask_view.is_none());
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
}

#[test]
fn mask_stack_fits_both_locales_at_compact_and_full_sizes() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        for size in [[960., 600.], [1920., 1080.]] {
            let mut studio = Studio::new(size, 1.);
            let layer = select_test_material(&mut studio);
            add_smart_mask(&mut studio, layer);
            if let Some(menu) = studio.layout().maps_toggle {
                studio.click(menu.center());
                studio.settle();
                studio.click(studio.layout().mask_view.unwrap().center());
                studio.settle();
                assert!(studio.controls.mask_view_active());
            }
            // The list may still be scrolled down from reaching "+ Mask": back to the top.
            let panel = studio.layout().mix_panel.unwrap();
            studio.frame(vec![
                Event::PointerMoved(panel.center()),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    delta: egui::vec2(0., 600.),
                    modifiers: Modifiers::NONE,
                },
            ]);
            studio.settle();
            // One row open, so its sliders are laid out too.
            let first = studio.layout().mask_rows[0].clone();
            studio.click(first.name.center());
            studio.settle();
            let area = studio.layout().mix_panel.unwrap();
            let layout = studio.layout();
            let controls: Vec<_> = layout
                .mask_rows
                .iter()
                .flat_map(|row| [row.row, row.eye, row.name, row.trash, row.grip])
                .chain(layout.mask_rows.iter().filter_map(|row| row.op))
                .chain(layout.mask_add.iter().flatten().copied())
                .chain(layout.mask_remove)
                .chain(layout.mask_item_fields.values().flatten().copied())
                .collect();
            assert!(!layout.mask_item_fields.is_empty());
            for rect in &controls {
                assert!(
                    area.expand(0.5).x_range().contains(rect.left())
                        && area.expand(0.5).x_range().contains(rect.right()),
                    "{size:?}, Turkish {turkish}: {rect:?} outside {area:?}"
                );
            }
            for _ in 0..3 {
                if area
                    .expand(0.5)
                    .contains_rect(studio.layout().mask_remove.unwrap())
                {
                    break;
                }
                studio.frame(vec![
                    Event::PointerMoved(area.center()),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        delta: egui::vec2(0., -600.),
                        modifiers: Modifiers::NONE,
                    },
                ]);
                studio.settle();
            }
            let remove = studio.layout().mask_remove.unwrap();
            assert!(
                studio
                    .layout()
                    .mix_panel
                    .unwrap()
                    .expand(0.5)
                    .contains_rect(remove),
                "{size:?}, Turkish {turkish}: remove {remove:?} outside {:?}",
                studio.layout().mix_panel
            );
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
        crate::test_support::layers::compiled_decal(&snap.graph, node)
            .unwrap()
            .size[0]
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
    studio.click(studio.layout().material_steps[2].unwrap().center());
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
        crate::test_support::layers::compiled_paint(&snapshot.graph, node)
            .unwrap()
            .strokes[0]
            .paint,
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
            ]
            .into_iter()
            .enumerate()
            {
                studio.click(studio.layout().material_steps[index].unwrap().center());
                studio.settle();
                let layout = studio.layout();
                let inspector = layout.inspector.unwrap();
                assert_eq!(
                    *width.get_or_insert(inspector.width()),
                    inspector.width(),
                    "{mode:?}, {size:?}@{scale}"
                );
                let center = layout.center.unwrap();
                if let Some(options) = layout.tool_options {
                    assert!(options.bottom() <= center.top());
                }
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
    studio.click(studio.layout().material_steps[2].unwrap().center());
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
