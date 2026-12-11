use std::collections::BTreeMap;
use texelith_core::*;

fn source(hash: u8, width: u32, height: u32) -> SourceDescriptor {
    SourceDescriptor {
        content_hash: [hash; 32],
        extent: Extent::new(width, height).unwrap(),
        interpretation: InputInterpretation::SrgbPhoto,
    }
}

fn session() -> Session {
    Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: demo_material_from_source(source(1, 60, 30)).unwrap(),
    })
}

fn graph(s: &Session) -> Graph {
    s.snapshot().unwrap().graph
}

fn request(s: &mut Session, token: ImportToken) {
    let source = OpaqueLocator("decal".into());
    let outcome = s
        .dispatch(CommandRequest::AddDecalLayer {
            token,
            source: source.clone(),
        })
        .unwrap();
    assert_eq!(outcome.effects, [Effect::LoadDecalImage { token, source }]);
    assert!(outcome.snapshot.is_none());
}

fn add(s: &mut Session) -> NodeId {
    let token = ImportToken(7);
    request(s, token);
    s.complete_decal_import(token, source(2, 40, 10)).unwrap();
    s.view_state().selected_layer.unwrap()
}

fn set(node: NodeId, parameter: ParameterId, value: ParameterValue) -> CommandRequest {
    CommandRequest::SetParameter {
        address: ParameterAddress { node, parameter },
        value,
        gesture: None,
    }
}

fn plan(g: &Graph) -> ExportPlan {
    BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(g, &[])
        .unwrap()
}

#[test]
fn paint_and_decal_ordinals_are_independent() {
    let mut s = session();
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let decal = add(&mut s);
    assert!(matches!(
        graph(&s).material_node(decal).unwrap().params,
        MaterialNodeParams::DecalLayer { ordinal: 1, .. }
    ));
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let paint = s.view_state().selected_layer.unwrap();
    assert!(matches!(
        graph(&s).material_node(paint).unwrap().params,
        MaterialNodeParams::PaintLayer { ordinal: 2, .. }
    ));
}

#[test]
fn import_defaults_stack_edits_and_history_keep_exact_node_identities() {
    let mut s = session();
    s.dispatch(CommandRequest::SetExportSettings {
        settings: plan(&graph(&s)),
    })
    .unwrap();
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let first = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let last = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::SelectLayer { node: Some(first) })
        .unwrap();
    let before = graph(&s);
    let history = s.history().undo_entries;
    let decal = add(&mut s);
    let after = graph(&s);
    assert_eq!(s.history().undo_entries, history + 1);
    assert_eq!(layer_stack(&after), [first, decal, last]);
    let layer = after.material_node(decal).unwrap();
    let MaterialNodeParams::DecalLayer {
        ordinal,
        opacity,
        visible,
        blend,
        extent,
        center,
        size,
        rotation,
        wrap,
        roughness,
        metallic,
        height,
    } = layer.params
    else {
        panic!("expected decal")
    };
    assert_eq!(
        (ordinal, opacity, visible, blend),
        (1, 1.0, true, LayerBlend::Normal)
    );
    assert_eq!(extent, source(1, 60, 30).extent);
    assert_eq!(
        (center, size, rotation, wrap),
        ([0.5; 2], [1.0 / 3.0, 1.0 / 6.0], 0.0, true)
    );
    assert_eq!((roughness, metallic, height), (None, None, None));
    let image = layer.inputs.last().unwrap();
    assert_eq!(image.port, InputPort::DecalImage);
    assert_eq!(
        after.material_node(image.source.node).unwrap().params,
        MaterialNodeParams::ColorSource(source(2, 40, 10))
    );
    for (cmd, expected) in [
        (CommandRequest::Undo, &before),
        (CommandRequest::Redo, &after),
        (CommandRequest::RemoveLayer { node: decal }, &before),
        (CommandRequest::Undo, &after),
        (CommandRequest::Redo, &before),
        (CommandRequest::Undo, &after),
    ] {
        s.dispatch(cmd).unwrap();
        assert_eq!(&graph(&s), expected);
    }
    for index in [0, 2, 1] {
        s.dispatch(CommandRequest::MoveLayer { node: decal, index })
            .unwrap();
        let current = graph(&s);
        assert_eq!(layer_stack(&current)[index], decal);
        assert_eq!(s.export_settings(), Some(&plan(&current)));
        MaterialGraphDto::from(current.clone()).validate().unwrap();
        configure_material(&current, true, false).unwrap();
    }
    s.dispatch(CommandRequest::MoveLayer {
        node: decal,
        index: 2,
    })
    .unwrap();
    let outcome = s.dispatch(CommandRequest::RequestExport {}).unwrap();
    let [Effect::Export { capture, .. }] = outcome.effects.as_slice() else {
        panic!("expected export")
    };
    assert!(capture.sources.contains(&source(1, 60, 30)));
    assert!(capture.sources.contains(&source(2, 40, 10)));
    let recipe = instantiate_recipe(&capture.graph, source(3, 30, 60)).unwrap();
    assert_eq!(
        recipe.material_node(image.source.node).unwrap().params,
        MaterialNodeParams::ColorSource(source(2, 40, 10))
    );
}

#[test]
fn stale_wrong_purpose_and_failed_imports_preserve_document_and_history() {
    let mut s = session();
    let before = s.snapshot();
    let history = s.history();
    let revision = s.document_revision();
    request(&mut s, ImportToken(10));
    request(&mut s, ImportToken(11));
    assert!(
        s.complete_decal_import(ImportToken(10), source(2, 4, 4))
            .is_err()
    );
    assert!(
        s.complete_material_import(ImportToken(11), source(2, 4, 4))
            .is_err()
    );
    let mut invalid = source(2, 4, 4);
    invalid.interpretation = InputInterpretation::LinearHeight;
    assert!(s.complete_decal_import(ImportToken(11), invalid).is_err());
    s.fail_import(ImportToken(11)).unwrap();
    assert!(
        s.complete_decal_import(ImportToken(11), source(2, 4, 4))
            .is_err()
    );
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.history(), history);
    assert_eq!(s.document_revision(), revision);
    assert_eq!(s.view_state().selected_layer, None);
}

#[test]
fn transform_gesture_is_one_edit_and_invalid_parameters_are_atomic() {
    use ParameterId::*;
    use ParameterValue::{Bool, Float};
    let mut s = session();
    let node = add(&mut s);
    let before = graph(&s);
    let entries = s.history().undo_entries;
    let address = ParameterAddress {
        node,
        parameter: DecalWidth,
    };
    let gesture = GestureId(2);
    s.dispatch(CommandRequest::BeginGesture { gesture, address })
        .unwrap();
    for width in [1.5, 8.0] {
        s.dispatch(CommandRequest::SetParameter {
            address,
            value: Float(width),
            gesture: Some(gesture),
        })
        .unwrap();
    }
    s.dispatch(CommandRequest::CommitGesture { gesture })
        .unwrap();
    assert_eq!(s.history().undo_entries, entries + 1);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    for (id, bad) in [
        (DecalWidth, 0.0),
        (DecalHeight, 8.1),
        (DecalCenterX, f32::NAN),
        (DecalCenterY, f32::INFINITY),
        (DecalRotation, f32::NEG_INFINITY),
        (DecalHeightValue, -0.1),
        (DecalRoughnessValue, 2.0),
        (DecalMetallicValue, -0.1),
        (LayerOpacity, 1.1),
    ] {
        assert!(s.dispatch(set(node, id, Float(bad))).is_err());
    }
    assert_eq!(graph(&s), before);
    s.dispatch(set(node, DecalRotation, Float(-std::f32::consts::PI)))
        .unwrap();
    let params = graph(&s).material_node(node).unwrap().params.clone();
    assert_eq!(
        params.parameter(DecalRotation).unwrap(),
        Float(std::f32::consts::PI)
    );
    for (enable, value) in [
        (DecalHeightEnabled, DecalHeightValue),
        (DecalRoughnessEnabled, DecalRoughnessValue),
        (DecalMetallicEnabled, DecalMetallicValue),
    ] {
        s.dispatch(set(node, enable, Bool(true))).unwrap();
        s.dispatch(set(node, value, Float(0.83))).unwrap();
        let enabled = graph(&s);
        s.dispatch(set(node, enable, Bool(false))).unwrap();
        s.dispatch(CommandRequest::Undo).unwrap();
        assert_eq!(graph(&s), enabled);
    }
}

#[test]
fn transform_gesture_groups_same_node_edits_and_can_cancel() {
    use ParameterId::*;
    let mut s = session();
    let node = add(&mut s);
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let other = s.view_state().selected_layer.unwrap();
    let before = graph(&s);
    let entries = s.history().undo_entries;
    for (gesture, finish) in [
        (
            GestureId(1),
            CommandRequest::CommitGesture {
                gesture: GestureId(1),
            },
        ),
        (
            GestureId(2),
            CommandRequest::CancelGesture {
                gesture: GestureId(2),
            },
        ),
    ] {
        let address = |node, parameter| ParameterAddress { node, parameter };
        let update = |node, parameter, value| CommandRequest::SetParameter {
            address: address(node, parameter),
            value: ParameterValue::Float(value),
            gesture: Some(gesture),
        };
        s.dispatch(CommandRequest::BeginGesture {
            gesture,
            address: address(node, DecalCenterX),
        })
        .unwrap();
        s.dispatch(update(node, DecalCenterX, 0.2)).unwrap();
        s.dispatch(update(node, DecalCenterY, 0.7)).unwrap();
        s.dispatch(update(node, DecalCenterX, 0.3)).unwrap();
        s.dispatch(update(node, DecalWidth, 0.4)).unwrap();
        let edited = graph(&s);
        let history = s.history();
        assert!(s.dispatch(update(node, DecalHeight, 0.0)).is_err());
        assert_eq!(
            s.dispatch(update(other, LayerOpacity, 0.4)).unwrap_err(),
            CommandError::GestureAlreadyActive
        );
        assert_eq!(graph(&s), edited);
        assert_eq!(s.history(), history);
        let committed = matches!(finish, CommandRequest::CommitGesture { .. });
        s.dispatch(finish).unwrap();
        if committed {
            assert_eq!(s.history().undo_entries, entries + 1);
            s.dispatch(CommandRequest::Undo).unwrap();
            assert_eq!(graph(&s), before);
            s.dispatch(CommandRequest::Redo).unwrap();
            assert_eq!(graph(&s), edited);
            s.dispatch(CommandRequest::Undo).unwrap();
        }
        assert_eq!(graph(&s), before);
        assert_eq!(s.history().undo_entries, entries);
    }
    assert_eq!(s.history().redo_entries, 1);
}

#[test]
fn non_decal_gesture_rejects_a_second_address_on_the_same_node() {
    let mut s = session();
    let node = graph(&s)
        .material_nodes()
        .iter()
        .find(|node| matches!(node.params, MaterialNodeParams::Roughness { .. }))
        .unwrap()
        .id;
    s.dispatch(set(node, ParameterId::Invert, ParameterValue::Bool(true)))
        .unwrap();
    s.dispatch(CommandRequest::Undo).unwrap();
    let gesture = GestureId(3);
    s.dispatch(CommandRequest::BeginGesture {
        gesture,
        address: ParameterAddress {
            node,
            parameter: ParameterId::Curve,
        },
    })
    .unwrap();
    let before = s.snapshot();
    let history = s.history();
    assert_eq!(
        s.dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::Invert,
            },
            value: ParameterValue::Bool(true),
            gesture: Some(gesture),
        })
        .unwrap_err(),
        CommandError::GestureAlreadyActive
    );
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.history(), history);
    s.dispatch(CommandRequest::CancelGesture { gesture })
        .unwrap();
    assert_eq!(s.history().redo_entries, 1);
}

#[test]
fn gesture_groups_the_enable_and_scalar_of_a_decal_channel() {
    let mut s = session();
    let node = add(&mut s);
    let before = graph(&s);
    let gesture = GestureId(5);
    let enabled = ParameterAddress {
        node,
        parameter: ParameterId::DecalHeightEnabled,
    };
    s.dispatch(CommandRequest::BeginGesture {
        gesture,
        address: enabled,
    })
    .unwrap();
    for (address, value) in [
        (enabled, ParameterValue::Bool(true)),
        (
            ParameterAddress {
                node,
                parameter: ParameterId::DecalHeightValue,
            },
            ParameterValue::Float(0.8),
        ),
    ] {
        s.dispatch(CommandRequest::SetParameter {
            address,
            value,
            gesture: Some(gesture),
        })
        .unwrap();
    }
    let edited = graph(&s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), edited);
}

#[test]
fn replacing_a_decal_is_token_checked_and_undoable_in_place() {
    let mut s = session();
    assert!(s.availability().contains(&CommandAvailability {
        id: CommandId::ReplaceDecalImage,
        enabled: false,
    }));
    let node = add(&mut s);
    s.dispatch(set(
        node,
        ParameterId::DecalCenterX,
        ParameterValue::Float(0.2),
    ))
    .unwrap();
    s.dispatch(set(
        node,
        ParameterId::DecalWidth,
        ParameterValue::Float(0.8),
    ))
    .unwrap();
    let before = graph(&s);
    let history = s.history();
    let revision = s.document_revision();
    let layer = before.material_node(node).unwrap();
    let image = layer.inputs.last().unwrap().source.node;
    let replace = |s: &mut Session, token| {
        let locator = OpaqueLocator("new-decal.png".into());
        let outcome = s
            .dispatch(CommandRequest::ReplaceDecalImage {
                node,
                token,
                source: locator.clone(),
            })
            .unwrap();
        assert_eq!(
            outcome.effects,
            [Effect::LoadDecalImage {
                token,
                source: locator
            }]
        );
    };
    let stale = ImportToken(11);
    let token = ImportToken(12);
    let replacement = source(3, 10, 60);
    replace(&mut s, stale);
    replace(&mut s, token);
    assert_eq!(
        s.complete_decal_import(stale, replacement.clone())
            .unwrap_err(),
        CommandError::StaleImport(stale)
    );
    assert_eq!(graph(&s), before);
    assert_eq!(s.history(), history);
    assert_eq!(s.document_revision(), revision);
    s.complete_decal_import(token, replacement.clone()).unwrap();
    let edited = graph(&s);
    assert_eq!(edited.material_node(node), Some(layer));
    assert_eq!(
        edited.material_node(image).unwrap().params,
        MaterialNodeParams::ColorSource(replacement.clone())
    );
    assert_eq!(edited.material_nodes().len(), before.material_nodes().len());
    assert_eq!(s.view_state().selected_layer, Some(node));
    assert_eq!(s.history().undo_entries, history.undo_entries + 1);
    replace(&mut s, ImportToken(13));
    s.fail_import(ImportToken(13)).unwrap();
    assert!(
        s.complete_decal_import(ImportToken(13), replacement)
            .is_err()
    );
    assert_eq!(graph(&s), edited);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), edited);
}

fn keys(g: &Graph) -> BTreeMap<MapKind, CacheKey> {
    let mut keys = BTreeMap::new();
    for node in g.topological_material_nodes() {
        let inputs: Vec<_> = node
            .inputs
            .iter()
            .map(|e| keys[&(e.source.node, e.source.port.map_kind())])
            .collect();
        for port in [
            OutputPort::Albedo,
            OutputPort::Roughness,
            OutputPort::Metallic,
            OutputPort::Height,
            OutputPort::Normal,
            OutputPort::Ao,
            OutputPort::Curvature,
            OutputPort::Edge,
            OutputPort::Cavity,
            OutputPort::Mask,
        ] {
            if node.has_output(port) {
                let extent = g
                    .material_output_extent(OutputRef {
                        node: node.id,
                        port,
                    })
                    .unwrap();
                keys.insert(
                    (node.id, port.map_kind()),
                    material_node_cache_key(
                        node,
                        port,
                        &inputs,
                        extent,
                        extent,
                        CacheRevisions::CURRENT,
                    )
                    .unwrap(),
                );
            }
        }
    }
    g.material_outputs()
        .unwrap()
        .iter()
        .map(|(map, r)| (*map, keys[&(r.node, *map)]))
        .collect()
}

#[test]
fn decal_keys_follow_only_enabled_channels_and_height_drives_normal() {
    let mut s = session();
    let base = keys(&graph(&s));
    let node = add(&mut s);
    let added = keys(&graph(&s));
    s.dispatch(set(
        node,
        ParameterId::DecalCenterX,
        ParameterValue::Float(0.1),
    ))
    .unwrap();
    let moved = keys(&graph(&s));
    for (map, key) in &base {
        if *map == MapKind::Albedo {
            assert_ne!(key, &added[map]);
            assert_ne!(added[map], moved[map]);
        } else {
            assert_eq!(key, &added[map]);
            assert_eq!(added[map], moved[map]);
        }
    }
    s.dispatch(set(
        node,
        ParameterId::DecalHeightEnabled,
        ParameterValue::Bool(true),
    ))
    .unwrap();
    let height = keys(&graph(&s));
    assert_ne!(height[&MapKind::Height], base[&MapKind::Height]);
    assert_ne!(height[&MapKind::Normal], base[&MapKind::Normal]);
    assert_eq!(height[&MapKind::Albedo], moved[&MapKind::Albedo]);
    s.dispatch(set(
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Screen),
    ))
    .unwrap();
    assert_ne!(keys(&graph(&s))[&MapKind::Albedo], height[&MapKind::Albedo]);
    for (id, value) in [
        (ParameterId::LayerVisible, ParameterValue::Bool(false)),
        (ParameterId::LayerOpacity, ParameterValue::Float(0.0)),
    ] {
        s.dispatch(set(node, id, value)).unwrap();
        assert_eq!(keys(&graph(&s)), base);
        s.dispatch(CommandRequest::Undo).unwrap();
    }
}

#[test]
fn image_identity_and_wrap_only_change_enabled_channels() {
    let mut s = session();
    let node = add(&mut s);
    s.dispatch(set(
        node,
        ParameterId::DecalRoughnessValue,
        ParameterValue::Float(0.7),
    ))
    .unwrap();
    let original = keys(&graph(&s));
    s.dispatch(set(
        node,
        ParameterId::DecalWrap,
        ParameterValue::Bool(false),
    ))
    .unwrap();
    let unwrapped = keys(&graph(&s));
    let mut dto = MaterialGraphDto::from(graph(&s));
    let image = dto
        .graph
        .iter()
        .find(|n| n.id == node)
        .unwrap()
        .inputs
        .last()
        .unwrap()
        .source
        .node;
    dto.graph.iter_mut().find(|n| n.id == image).unwrap().params =
        MaterialNodeParams::ColorSource(source(3, 40, 10));
    let replaced = keys(&Graph::try_from(dto).unwrap());
    for map in original.keys() {
        let enabled = matches!(map, MapKind::Albedo | MapKind::Roughness);
        assert_eq!(original[map] != unwrapped[map], enabled);
        assert_eq!(unwrapped[map] != replaced[map], enabled);
    }
}

fn project() -> ProjectFile {
    let mut s = session();
    add(&mut s);
    let g = graph(&s);
    ProjectFile {
        format: "texelith.project".into(),
        schema_version: 1,
        kind: texelith_core::DocumentKind::Material,
        export: plan(&g),
        view: s.view_state().clone().into(),
        graph: g.into(),
        layers: LayerDoc::default(),
        model: None,
        assets: [(1, "input.png"), (2, "decal.png")]
            .into_iter()
            .map(|(id, path)| AssetRef {
                id,
                relative_path: path.into(),
                decoded_hash: [id as u8; 32],
                interpretation: InputInterpretation::SrgbPhoto,
            })
            .collect(),
    }
}

#[test]
fn two_linked_assets_round_trip_and_save_without_pixels() {
    let file = project();
    let mut json = serde_json::to_value(&file).unwrap();
    assert_eq!(json["assets"].as_array().unwrap().len(), 2);
    let json_text = json.to_string();
    assert!(!json_text.contains("pixels") && !json_text.contains("rgba8"));
    for node in json["graph"]["graph"].as_array().unwrap() {
        if let Some(source) = node["params"].get("ColorSource") {
            assert_eq!(source.as_object().unwrap().len(), 3);
            assert_eq!(source["content_hash"].as_array().unwrap().len(), 32);
        }
    }
    let decal = json["graph"]["graph"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find_map(|node| node["params"].get_mut("DecalLayer"))
        .unwrap()
        .as_object_mut()
        .unwrap();
    assert_eq!(decal.remove("wrap"), Some(true.into()));
    assert!(!decal.contains_key("blend"));
    let mut opened = Session::new();
    let token = ProjectOpenToken(7);
    opened.begin_project_open(token).unwrap();
    opened
        .complete_project_open(
            token,
            validate_project(serde_json::from_value(json).unwrap()).unwrap(),
        )
        .unwrap();
    let saved = ProjectFile {
        graph: graph(&opened).into(),
        assets: opened.project_assets().to_vec(),
        export: opened.export_settings().unwrap().clone(),
        view: opened.view_state().clone().into(),
        ..file.clone()
    };
    assert_eq!(saved, file);
}

#[test]
fn missing_decal_asset_rejected_and_spare_asset_accepted() {
    let mut file = project();
    let mut spare = file.assets[1].clone();
    spare.id = 3;
    spare.decoded_hash = [3; 32];
    spare.relative_path = "unused.png".into();
    file.assets.push(spare);
    assert!(validate_project(file.clone()).is_ok());
    file.assets.remove(1);
    assert_eq!(
        validate_project(file).unwrap_err(),
        CoreError::InvalidMaterial("missing matching source asset")
    );
}
