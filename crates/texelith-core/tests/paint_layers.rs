use std::collections::BTreeMap;
use texelith_core::*;

const PORTS: [OutputPort; 10] = [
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
];

fn session(size: u32, interpretation: InputInterpretation) -> Session {
    let graph = demo_material_from_source(SourceDescriptor {
        interpretation,
        extent: Extent {
            width: size,
            height: size,
        },
        content_hash: [1; 32],
    })
    .unwrap();
    Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph,
    })
}

fn graph(s: &Session) -> Graph {
    s.snapshot().unwrap().graph
}

fn preset_plan(graph: &Graph) -> ExportPlan {
    BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(graph, &[])
        .unwrap()
}

#[test]
fn export_bindings_follow_layer_edits_and_history() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let base = preset_plan(&graph(&s));
    s.dispatch(CommandRequest::SetExportSettings {
        settings: base.clone(),
    })
    .unwrap();
    let first = add(&mut s);
    let first_plan = s.export_settings().unwrap().clone();
    assert_ne!(first_plan, base);
    assert_eq!(first_plan, preset_plan(&graph(&s)));
    let export = s.dispatch(CommandRequest::RequestExport {}).unwrap();
    let [Effect::Export { plan, capture }] = export.effects.as_slice() else {
        panic!("expected one export");
    };
    assert_eq!(*plan, first_plan);
    assert_eq!(capture.graph, graph(&s));
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(s.export_settings(), Some(&base));
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(s.export_settings(), Some(&first_plan));
    let second = add(&mut s);
    for (request, top) in [
        (
            CommandRequest::MoveLayer {
                node: first,
                index: 1,
            },
            first,
        ),
        (CommandRequest::Undo, second),
        (CommandRequest::Redo, first),
        (CommandRequest::RemoveLayer { node: first }, second),
        (CommandRequest::Undo, first),
        (CommandRequest::Redo, second),
    ] {
        s.dispatch(request).unwrap();
        let current = graph(&s);
        assert_eq!(layer_stack(&current).last(), Some(&top));
        let settings = s.export_settings().unwrap();
        validate_export_for_graph(settings, &current).unwrap();
        assert_eq!(*settings, preset_plan(&current));
    }
    validate_export_for_graph(plan, &capture.graph).unwrap();
    assert_eq!(layer_stack(&capture.graph), [first]);
}

#[test]
fn removal_rejects_an_explicit_intermediate_export_binding_atomically() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let first = add(&mut s);
    add(&mut s);
    let mut plan = preset_plan(&graph(&s));
    let intermediate = OutputRef {
        node: first,
        port: OutputPort::Roughness,
    };
    let channel = plan
        .outputs
        .iter_mut()
        .flat_map(|out| &mut out.channels)
        .find(|ch| matches!(ch.source, ChannelSource::Map(r, _) if r.port == OutputPort::Roughness))
        .expect("preset packs roughness");
    let ChannelSource::Map(reference, _) = &mut channel.source else {
        unreachable!()
    };
    *reference = intermediate;
    s.dispatch(CommandRequest::SetExportSettings {
        settings: plan.clone(),
    })
    .unwrap();
    let third = add(&mut s);
    s.dispatch(CommandRequest::RemoveLayer { node: third })
        .unwrap();
    assert_eq!(s.export_settings(), Some(&plan));
    s.dispatch(CommandRequest::SelectLayer { node: Some(first) })
        .unwrap();
    let before = s.snapshot();
    let history = s.history();
    let revision = s.document_revision();
    assert_eq!(
        s.dispatch(CommandRequest::RemoveLayer { node: first })
            .unwrap_err(),
        CommandError::Core(CoreError::LayerOutputUsedByExport(intermediate))
    );
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.history(), history);
    assert_eq!(s.document_revision(), revision);
    assert_eq!(s.view_state().selected_layer, Some(first));
    assert_eq!(s.export_settings(), Some(&plan));
}

fn add(s: &mut Session) -> NodeId {
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    s.view_state().selected_layer.unwrap()
}

fn sample(u: f32) -> BrushSample {
    BrushSample {
        uv: [u, 0.25],
        pressure: 1.0,
    }
}

fn brush() -> Brush {
    Brush {
        radius: 0.1,
        opacity: 1.0,
        hardness: 0.8,
        mode: MaskMode::Replace,
        dynamics: Default::default(),
    }
}

fn color() -> PaintValues {
    PaintValues {
        color: Some([0.8, 0.5, 0.2]),
        ..Default::default()
    }
}

#[test]
fn legacy_paint_strokes_keep_their_serialization_and_digest() {
    let legacy = serde_json::json!([{
        "stroke": {
            "id": 7,
            "brush": {"radius": 0.125, "hardness": 0.5, "opacity": 1.0, "mode": "Replace"},
            "points": [{"uv": [0.25, 0.75], "pressure": 1.0}]
        },
        "paint": {"color": null, "height": null, "roughness": 0.5, "metallic": null}
    }]);
    let strokes: Vec<PaintStroke> = serde_json::from_value(legacy.clone()).unwrap();
    assert!(!strokes[0].erase);
    assert!(strokes[0].clone.is_none());
    assert_eq!(serde_json::to_value(&strokes).unwrap(), legacy);
    assert_eq!(
        blake3::Hash::from_bytes(paint_stroke_digest(&strokes).unwrap())
            .to_hex()
            .as_str(),
        "3abaf0915d9b8dc3633f418157398d1cbf0edac3c05205230ba000a54a64dfc5"
    );
}

fn begin(node: NodeId, id: u64, paint: PaintValues) -> CommandRequest {
    CommandRequest::BeginPaintStroke {
        node,
        stroke_id: StrokeId(id),
        paint,
        erase: false,
        clone: None,
        brush: brush(),
        sample: sample(0.25),
    }
}

fn erase(node: NodeId, id: u64, paint: PaintValues) -> CommandRequest {
    CommandRequest::BeginPaintStroke {
        node,
        stroke_id: StrokeId(id),
        paint,
        erase: true,
        clone: None,
        brush: brush(),
        sample: sample(0.25),
    }
}

fn commit(s: &mut Session, id: u64) {
    s.dispatch(CommandRequest::CommitStroke {
        stroke_id: StrokeId(id),
    })
    .unwrap();
}

#[test]
fn clone_updates_all_layer_outputs_and_round_trips_through_history() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    let before = graph(&s);
    let input_keys = keys(&before);
    let source = CloneSource {
        offset: [-0.75, 0.125],
        mode: CloneMode::Heal,
    };
    let mut request = begin(node, 1, PaintValues::default());
    if let CommandRequest::BeginPaintStroke { clone, .. } = &mut request {
        *clone = Some(source);
    }
    s.dispatch(request).unwrap();
    commit(&mut s, 1);
    let after = graph(&s);
    let output_keys = keys(&after);
    for edge in &after.material_node(node).unwrap().inputs {
        let map = edge.source.port.map_kind();
        assert_ne!(output_keys[&map], input_keys[&map]);
    }
    let json = serde_json::to_vec(&MaterialGraphDto::from(after.clone())).unwrap();
    let restored = serde_json::from_slice::<MaterialGraphDto>(&json).unwrap();
    assert_eq!(Graph::try_from(restored).unwrap(), after);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), after);
}

#[test]
fn clone_rejects_conflicting_payloads_invalid_offsets_and_locked_channels() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    let request = |paint, erase_value, offset| {
        let mut cmd = begin(node, 1, paint);
        if let CommandRequest::BeginPaintStroke { erase, clone, .. } = &mut cmd {
            *erase = erase_value;
            *clone = Some(CloneSource {
                offset,
                mode: CloneMode::Clone,
            });
        }
        cmd
    };
    let empty = PaintValues::default();
    let before = graph(&s);
    for invalid in [
        request(color(), false, [0.0; 2]),
        request(empty, true, [0.0; 2]),
        request(empty, false, [1.0, 0.0]),
        request(empty, false, [0.0, -1.0]),
        request(empty, false, [f32::NAN, 0.0]),
    ] {
        assert!(matches!(
            s.dispatch(invalid),
            Err(CommandError::Core(CoreError::InvalidMaterial(_)))
        ));
        assert_eq!(graph(&s), before);
        assert!(s.history().active_stroke.is_none());
    }
    for edge in &before.material_node(node).unwrap().inputs {
        let map = edge.source.port.map_kind();
        s.dispatch(CommandRequest::SetLocked { map, locked: true })
            .unwrap();
        assert_eq!(
            s.dispatch(request(empty, false, [0.0; 2])).unwrap_err(),
            CommandError::Core(CoreError::InvalidMaterial("map is locked"))
        );
        s.dispatch(CommandRequest::SetLocked { map, locked: false })
            .unwrap();
    }
}

fn set(s: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    s.dispatch(CommandRequest::SetParameter {
        address: ParameterAddress { node, parameter },
        value,
        gesture: None,
    })
    .unwrap();
}

fn keys(graph: &Graph) -> BTreeMap<MapKind, CacheKey> {
    let mut keys = BTreeMap::new();
    for node in graph.topological_material_nodes() {
        let inputs: Vec<_> = node
            .inputs
            .iter()
            .map(|e| keys[&(e.source.node, e.source.port.map_kind())])
            .collect();
        for port in PORTS.into_iter().filter(|p| node.has_output(*p)) {
            let extent = graph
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
    graph
        .material_outputs()
        .unwrap()
        .iter()
        .map(|(map, r)| (*map, keys[&(r.node, *map)]))
        .collect()
}

#[test]
fn blend_is_one_history_edit_and_round_trips_through_the_project() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    let normal = graph(&s);
    let project_json = |graph: &Graph| {
        serde_json::to_string(&ProjectFile {
            format: "texelith.project".into(),
            schema_version: 1,
            kind: texelith_core::DocumentKind::Material,
            graph: MaterialGraphDto::from(graph.clone()),
            layers: LayerDoc::default(),
            model: None,
            assets: vec![AssetRef {
                id: 1,
                relative_path: "color.png".into(),
                decoded_hash: [1; 32],
                interpretation: InputInterpretation::SrgbPhoto,
            }],
            export: preset_plan(graph),
            view: SavedView::from(ViewState::default()),
        })
        .unwrap()
    };
    let normal_json = project_json(&normal);
    assert!(!normal_json.contains("\"blend\""));
    let legacy = validate_project(serde_json::from_str(&normal_json).unwrap()).unwrap();
    assert_eq!(legacy.graph(), &normal);

    let entries = s.history().undo_entries;
    let multiply = ParameterValue::LayerBlend(LayerBlend::Multiply);
    set(&mut s, node, ParameterId::LayerBlend, multiply.clone());
    let blended = graph(&s);
    assert_eq!(s.history().undo_entries, entries + 1);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), normal);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), blended);

    let saved = project_json(&blended);
    assert!(saved.contains("\"blend\":\"Multiply\""));
    let restored = validate_project(serde_json::from_str(&saved).unwrap()).unwrap();
    assert_eq!(restored.graph(), &blended);
    assert_eq!(
        restored
            .graph()
            .material_node(node)
            .unwrap()
            .params
            .parameter(ParameterId::LayerBlend)
            .unwrap(),
        multiply
    );
}

#[test]
fn normal_layer_keeps_legacy_keys_and_blend_only_changes_painted_outputs() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    let extent = Extent::new(64, 64).unwrap();
    let inputs = [
        CacheKey([1; 32]),
        CacheKey([2; 32]),
        CacheKey([3; 32]),
        CacheKey([4; 32]),
    ];
    let key = |g: &Graph, port| {
        material_node_cache_key(
            g.material_node(node).unwrap(),
            port,
            &inputs,
            extent,
            extent,
            CacheRevisions::CURRENT,
        )
        .unwrap()
    };
    s.dispatch(begin(
        node,
        1,
        PaintValues {
            height: Some(0.6),
            roughness: Some(0.3),
            metallic: Some(0.4),
            ..color()
        },
    ))
    .unwrap();
    commit(&mut s, 1);
    let normal = graph(&s);
    set(
        &mut s,
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Multiply),
    );
    let multiply = graph(&s);
    // Captured from the schema-2 encoder before adding blend modes.
    let golden = [
        (
            OutputPort::Albedo,
            "d832222b472648c965daf75162238476c2f100c631ed916c9e7fd3d5a237a22e",
        ),
        (
            OutputPort::Height,
            "17a1b2880b7095d9f5565851874304e7ad9e260d0154bdb24b488c1962fa946a",
        ),
        (
            OutputPort::Roughness,
            "1d7281cdc0e9c516ad16e8a2fc282fd8aa10ce064b8313dbb6507a0e817c30cf",
        ),
        (
            OutputPort::Metallic,
            "6ec01e4a76d86a0508985a993fafa3cee2ec87ff382cc8cd8d565dabbe02332b",
        ),
    ];
    for (port, expected) in golden {
        let normal_key = key(&normal, port);
        assert_eq!(
            blake3::Hash::from_bytes(normal_key.0).to_hex().as_str(),
            expected
        );
        assert_ne!(key(&multiply, port), normal_key);
    }

    for (parameter, value) in [
        (ParameterId::LayerVisible, ParameterValue::Bool(false)),
        (ParameterId::LayerOpacity, ParameterValue::Float(0.0)),
    ] {
        set(&mut s, node, parameter, value);
        let aliased = graph(&s);
        for ((port, _), input) in golden.into_iter().zip(inputs) {
            assert_eq!(key(&aliased, port), input);
        }
        s.dispatch(CommandRequest::Undo).unwrap();
    }

    s.dispatch(CommandRequest::Undo).unwrap();
    s.dispatch(CommandRequest::Undo).unwrap();
    s.dispatch(begin(node, 2, color())).unwrap();
    commit(&mut s, 2);
    set(
        &mut s,
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Multiply),
    );
    let partial = graph(&s);
    for ((port, _), input) in golden.into_iter().zip(inputs).skip(1) {
        assert_eq!(key(&partial, port), input);
    }
}

#[test]
fn only_painted_channels_and_their_derivatives_change_keys() {
    use MapKind::*;
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let base = keys(&graph(&s));
    let node = add(&mut s);
    assert_eq!(keys(&graph(&s)), base);
    let mut previous = base.clone();
    for (id, paint, changed) in [
        (1, color(), vec![Albedo]),
        (
            2,
            PaintValues {
                roughness: Some(0.3),
                ..color()
            },
            vec![Albedo, Roughness],
        ),
        (
            3,
            PaintValues {
                height: Some(0.6),
                ..Default::default()
            },
            vec![Height, Normal, Ao, Curvature, Edge, Cavity],
        ),
    ] {
        s.dispatch(begin(node, id, paint)).unwrap();
        commit(&mut s, id);
        let after = keys(&graph(&s));
        for (map, key) in &previous {
            assert_eq!(
                *key != after[map],
                changed.contains(map),
                "stroke {id}, {map:?}"
            );
        }
        previous = after;
    }
    set(
        &mut s,
        node,
        ParameterId::LayerVisible,
        ParameterValue::Bool(false),
    );
    assert_eq!(keys(&graph(&s)), base);
    set(
        &mut s,
        node,
        ParameterId::LayerVisible,
        ParameterValue::Bool(true),
    );
    set(
        &mut s,
        node,
        ParameterId::LayerOpacity,
        ParameterValue::Float(0.0),
    );
    assert_eq!(keys(&graph(&s)), base);
}

#[test]
fn stroke_preview_commit_cancel_and_history() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    let empty = graph(&s);
    let entries = s.history().undo_entries;
    s.dispatch(begin(
        node,
        1,
        PaintValues {
            roughness: Some(0.2),
            ..color()
        },
    ))
    .unwrap();
    let first = s.snapshot().unwrap();
    s.dispatch(CommandRequest::AppendStroke {
        stroke_id: StrokeId(1),
        samples: vec![sample(0.4)],
    })
    .unwrap();
    assert!(s.snapshot().unwrap().generation > first.generation);
    assert_ne!(graph(&s), first.graph);
    commit(&mut s, 1);
    let painted = graph(&s);
    assert_eq!(s.history().undo_entries, entries + 1);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), empty);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), painted);
    s.dispatch(begin(node, 2, color())).unwrap();
    s.dispatch(CommandRequest::CancelStroke {
        stroke_id: StrokeId(2),
    })
    .unwrap();
    assert_eq!(graph(&s), painted);
    assert_eq!(s.history().undo_entries, entries + 1);
}

#[test]
fn erasing_changes_only_painted_keys_and_undo_restores_the_layer() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let base = keys(&graph(&s));
    let node = add(&mut s);
    s.dispatch(erase(node, 1, PaintValues::default())).unwrap();
    commit(&mut s, 1);
    assert_eq!(keys(&graph(&s)), base);
    s.dispatch(CommandRequest::Undo).unwrap();

    let paint = PaintValues {
        roughness: Some(0.5),
        ..color()
    };
    s.dispatch(begin(node, 2, paint)).unwrap();
    commit(&mut s, 2);
    let painted = graph(&s);
    let painted_keys = keys(&painted);
    s.dispatch(erase(node, 3, PaintValues::default())).unwrap();
    commit(&mut s, 3);
    let erased = graph(&s);
    let erased_keys = keys(&erased);
    for (map, key) in &painted_keys {
        assert_eq!(
            *key != erased_keys[map],
            matches!(map, MapKind::Albedo | MapKind::Roughness),
            "{map:?}"
        );
    }

    let mut reversed = MaterialGraphDto::from(erased.clone());
    let layer = reversed.graph.iter_mut().find(|n| n.id == node).unwrap();
    let MaterialNodeParams::PaintLayer {
        strokes,
        stroke_digest,
        ..
    } = &mut layer.params
    else {
        panic!("expected a paint layer");
    };
    assert!(strokes[1].erase);
    assert_eq!(strokes[1].paint, PaintValues::default());
    strokes.reverse();
    *stroke_digest = paint_stroke_digest(strokes).unwrap();
    let reversed_keys = keys(&Graph::try_from(reversed).unwrap());
    for map in [MapKind::Albedo, MapKind::Roughness] {
        assert_ne!(erased_keys[&map], reversed_keys[&map]);
    }

    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), painted);
    assert_eq!(keys(&graph(&s)), painted_keys);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), erased);
}

#[test]
fn erase_rejects_paint_values_and_checks_only_the_layers_painted_maps() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    let before = s.snapshot();
    let history = s.history();
    assert_eq!(
        s.dispatch(erase(node, 1, color())).unwrap_err(),
        CommandError::Core(CoreError::InvalidMaterial(
            "erase strokes cannot contain paint values"
        ))
    );
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.history(), history);

    s.dispatch(begin(node, 1, color())).unwrap();
    commit(&mut s, 1);
    s.dispatch(CommandRequest::SetLocked {
        map: MapKind::Roughness,
        locked: true,
    })
    .unwrap();
    s.dispatch(erase(node, 2, PaintValues::default())).unwrap();
    commit(&mut s, 2);
    s.dispatch(CommandRequest::SetLocked {
        map: MapKind::Albedo,
        locked: true,
    })
    .unwrap();
    let before = s.snapshot();
    let history = s.history();
    assert_eq!(
        s.dispatch(erase(node, 3, PaintValues::default()))
            .unwrap_err(),
        CommandError::Core(CoreError::InvalidMaterial("map is locked"))
    );
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.history(), history);
}

#[test]
fn layer_order_selection_and_structural_undo() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let base = graph(&s);
    let first = add(&mut s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(s.view_state().selected_layer, None);
    assert_eq!(graph(&s), base);
    s.dispatch(CommandRequest::Redo).unwrap();
    let second = add(&mut s);
    s.dispatch(begin(first, 1, color())).unwrap();
    commit(&mut s, 1);
    let original = graph(&s);
    let generation = s.snapshot().unwrap().generation;
    let entries = s.history().undo_entries;
    s.dispatch(CommandRequest::SelectLayer { node: Some(first) })
        .unwrap();
    assert_eq!(s.snapshot().unwrap().generation, generation);
    assert_eq!(s.history().undo_entries, entries);
    s.dispatch(CommandRequest::MoveLayer {
        node: first,
        index: 1,
    })
    .unwrap();
    let moved = graph(&s);
    assert_eq!(layer_stack(&moved), [second, first]);
    for edge in &moved.material_node(first).unwrap().inputs {
        assert_eq!(edge.source.node, second);
        assert_eq!(
            moved.material_outputs().unwrap()[&edge.source.port.map_kind()].node,
            first
        );
    }
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), original);
    s.dispatch(CommandRequest::RemoveLayer { node: first })
        .unwrap();
    assert_eq!(s.view_state().selected_layer, None);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), original);
    let source = base.material_nodes()[0].id;
    assert!(
        s.dispatch(CommandRequest::RemoveLayer { node: source })
            .is_err()
    );
    assert!(
        s.dispatch(CommandRequest::MoveLayer {
            node: source,
            index: 0
        })
        .is_err()
    );
    assert_eq!(graph(&s), original);
    for node in [first, second] {
        s.dispatch(CommandRequest::RemoveLayer { node }).unwrap();
    }
    assert_eq!(
        MaterialGraphDto::from(graph(&s)),
        MaterialGraphDto::from(base)
    );
}

#[test]
fn configure_preserves_paint_and_typed_import_channels() {
    for intent in [
        InputInterpretation::SrgbPhoto,
        InputInterpretation::LinearHeight,
        InputInterpretation::LinearNormal,
    ] {
        let mut s = session(64, intent);
        let base = graph(&s);
        let node = add(&mut s);
        let paint = PaintValues {
            height: Some(0.75),
            ..Default::default()
        };
        s.dispatch(begin(node, 1, paint)).unwrap();
        commit(&mut s, 1);
        let painted = graph(&s);
        for enabled in [false, true] {
            s.dispatch(CommandRequest::ConfigureMaterial {
                seamless: enabled,
                painted_mask: enabled,
            })
            .unwrap();
            let configured = graph(&s);
            assert_eq!(
                configured.material_node(node).unwrap().params,
                painted.material_node(node).unwrap().params
            );
            for port in [
                OutputPort::Albedo,
                OutputPort::Height,
                OutputPort::Metallic,
                OutputPort::Roughness,
            ] {
                assert_eq!(
                    configured.material_node(node).unwrap().has_output(port),
                    base.material_outputs()
                        .unwrap()
                        .contains_key(&port.map_kind())
                );
            }
            for n in configured.material_nodes() {
                if matches!(
                    n.params,
                    MaterialNodeParams::NormalFromHeight { .. }
                        | MaterialNodeParams::HorizonAo { .. }
                ) {
                    assert_eq!(
                        n.inputs[0].source,
                        OutputRef {
                            node,
                            port: OutputPort::Height
                        }
                    );
                }
            }
        }
    }
}

#[test]
fn locked_channels_are_checked_individually() {
    let mut s = session(64, InputInterpretation::SrgbPhoto);
    let node = add(&mut s);
    s.dispatch(CommandRequest::SetLocked {
        map: MapKind::Albedo,
        locked: true,
    })
    .unwrap();
    let before = s.snapshot().unwrap();
    let history = s.history();
    assert!(s.dispatch(begin(node, 1, color())).is_err());
    assert_eq!(s.snapshot().unwrap(), before);
    assert_eq!(s.history(), history);
    s.dispatch(begin(
        node,
        1,
        PaintValues {
            roughness: Some(0.7),
            ..Default::default()
        },
    ))
    .unwrap();
    commit(&mut s, 1);
}

#[test]
fn serialized_layers_scale_with_vector_data() {
    fn encode(size: u32, count: u64) -> usize {
        let mut s = session(size, InputInterpretation::SrgbPhoto);
        let node = add(&mut s);
        for id in 0..count {
            s.dispatch(begin(node, id, color())).unwrap();
            commit(&mut s, id);
        }
        let dto = MaterialGraphDto::from(graph(&s));
        let json = serde_json::to_string(&dto).unwrap();
        assert!(json.contains("\"points\":[{"));
        assert!(!json.contains("pixels"));
        let restored: MaterialGraphDto = serde_json::from_str(&json).unwrap();
        assert_eq!(Graph::try_from(restored).unwrap(), graph(&s));
        json.len()
    }
    let small = encode(64, 1);
    assert!(encode(4096, 1).abs_diff(small) < 64);
    assert!(encode(64, 4) > small + 128);
}

#[test]
fn graph_wide_vector_budgets_are_separate() {
    assert_eq!(MAX_BRUSH_POINTS, 100_000);
    assert_eq!(MAX_PAINT_LAYER_POINTS, 1_000_000);
    let mut s = session(64, InputInterpretation::LinearHeight);
    let layers = [add(&mut s), add(&mut s)];
    let mut dto = MaterialGraphDto::from(graph(&s));
    let geometry = |count| BrushStroke {
        id: StrokeId(1),
        brush: brush(),
        points: vec![sample(0.25); count],
        projected: None,
    };
    assert!(geometry(MAX_BRUSH_POINTS + 1).validate().is_err());
    let mask = dto
        .graph
        .iter_mut()
        .find(|n| matches!(n.params, MaterialNodeParams::PaintMask { .. }))
        .unwrap();
    if let MaterialNodeParams::PaintMask {
        strokes,
        stroke_digest: digest,
        ..
    } = &mut mask.params
    {
        strokes.push(geometry(MAX_BRUSH_POINTS));
        *digest = stroke_digest(strokes).unwrap();
    }
    for (i, id) in layers.into_iter().enumerate() {
        let node = dto.graph.iter_mut().find(|n| n.id == id).unwrap();
        if let MaterialNodeParams::PaintLayer {
            strokes,
            stroke_digest,
            ..
        } = &mut node.params
        {
            strokes.push(PaintStroke {
                stroke: geometry(if i == 0 { MAX_PAINT_LAYER_POINTS } else { 1 }),
                paint: PaintValues {
                    height: Some(0.5),
                    ..Default::default()
                },
                erase: false,
                clone: None,
            });
            *stroke_digest = paint_stroke_digest(strokes).unwrap();
        }
        assert_eq!(dto.validate().is_ok(), i == 0);
    }
}
