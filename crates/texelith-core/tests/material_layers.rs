use texelith_core::*;

const CHANNELS: [OutputPort; 4] = [
    OutputPort::Albedo,
    OutputPort::Height,
    OutputPort::Roughness,
    OutputPort::Metallic,
];

#[path = "test_support/mod.rs"]
mod test_support;

fn photo(hash: u8) -> SourceDescriptor {
    test_support::source(
        hash,
        40 * u32::from(hash),
        20,
        InputInterpretation::SrgbPhoto,
    )
}

fn session(interpretation: InputInterpretation) -> Session {
    let source = SourceDescriptor {
        interpretation,
        ..photo(1)
    };
    Session::from_snapshot(EvaluationSnapshot {
        graph: demo_material_from_source(source).unwrap(),
        generation: 1,
    })
}

fn graph(s: &Session) -> Graph {
    s.snapshot().unwrap().graph
}

fn request(s: &mut Session, token: ImportToken) {
    let source = OpaqueLocator("layer.png".into());
    let outcome = s
        .dispatch(CommandRequest::AddMaterialLayer {
            token,
            source: source.clone(),
        })
        .unwrap();
    assert_eq!(outcome.effects, [Effect::LoadLayerPhoto { token, source }]);
    assert!(outcome.snapshot.is_none());
}

fn add(s: &mut Session, hash: u8) -> NodeId {
    let token = ImportToken(u64::from(hash));
    request(s, token);
    s.complete_layer_material_import(token, photo(hash))
        .unwrap();
    s.view_state().selected_layer.unwrap()
}

fn set(
    node: NodeId,
    parameter: ParameterId,
    value: ParameterValue,
    gesture: Option<GestureId>,
) -> CommandRequest {
    CommandRequest::SetParameter {
        address: ParameterAddress { node, parameter },
        value,
        gesture,
    }
}

fn plan(graph: &Graph) -> ExportPlan {
    BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(graph, &[])
        .unwrap()
}

fn sub(layer: &MaterialNode, port: OutputPort) -> OutputRef {
    layer
        .inputs
        .iter()
        .find(|e| e.port == InputPort::LayerChannel(port))
        .unwrap()
        .source
}

#[test]
fn photo_import_preserves_base_ids_and_generates_the_same_private_pipeline() {
    use MaterialNodeParams as P;
    let mut s = session(InputInterpretation::SrgbPhoto);
    let base = graph(&s);
    let named = base.material_outputs().unwrap();
    for (port, id) in [
        (OutputPort::Albedo, 2),
        (OutputPort::Height, 4),
        (OutputPort::Normal, 5),
        (OutputPort::Ao, 6),
        (OutputPort::Curvature, 7),
        (OutputPort::Edge, 7),
        (OutputPort::Cavity, 7),
        (OutputPort::Roughness, 8),
        (OutputPort::Metallic, 9),
        (OutputPort::Mask, 10),
    ] {
        assert_eq!(
            named[&port.map_kind()],
            OutputRef {
                node: NodeId(id),
                port
            }
        );
    }
    assert_eq!(base.selected_output_ref(), named[&MapKind::Normal]);
    assert_eq!(base.material_nodes().len(), 10);
    for (child, parent) in [
        (2, 1),
        (3, 2),
        (4, 3),
        (5, 4),
        (6, 4),
        (7, 5),
        (8, 2),
        (9, 2),
    ] {
        let parent = base.material_node(NodeId(parent)).unwrap();
        assert_eq!(
            base.material_node(NodeId(child)).unwrap().inputs,
            [InputEdge {
                port: parent.primary_output().input_port().unwrap(),
                source: OutputRef {
                    node: parent.id,
                    port: parent.primary_output()
                },
            }]
        );
    }
    let id = add(&mut s, 2);
    let g = graph(&s);
    let layer = g.material_node(id).unwrap();
    assert_eq!(
        layer.params,
        P::MaterialLayer {
            blend: Default::default(),
            full_coverage: false,
            surface: SurfaceBinding::Generated,
            placement: Placement::default(),
            box_maps: None,
            channels: Default::default(),
            ordinal: 1,
            extent: photo(1).extent,
            opacity: 1.0,
            visible: true,
            height_blend: true,
            offset: 0.0,
            softness: 0.25,
            cover_from_above: false,
            height_scale: 1.0,
            wrap: 0.0,
            preserve_details: 0.0,
            blur_underlying: 0.0,
            frequency_radius: 8.0,
            frequency_low: 1.0,
            frequency_high: 1.0,
        }
    );
    assert_eq!(layer.inputs.len(), 8);
    for (i, port) in CHANNELS.into_iter().enumerate() {
        assert_eq!(layer.inputs[i].source, named[&port.map_kind()]);
        assert_eq!(layer.inputs[i].port, port.input_port().unwrap());
        let generated = g.material_node(sub(layer, port).node).unwrap();
        assert_eq!(
            generated.params,
            base.material_node(named[&port.map_kind()].node)
                .unwrap()
                .params
        );
    }
    let albedo = sub(layer, OutputPort::Albedo);
    let parent = |out: OutputRef| g.material_node(out.node).unwrap().inputs[0].source;
    assert_eq!(
        g.material_node(parent(albedo).node).unwrap().params,
        P::ColorSource(photo(2))
    );
    let bands = parent(sub(layer, OutputPort::Height));
    assert_eq!(
        g.material_node(bands.node).unwrap().params,
        base.material_node(NodeId(3)).unwrap().params
    );
    assert_eq!(parent(bands), albedo);
    for port in [OutputPort::Roughness, OutputPort::Metallic] {
        assert_eq!(parent(sub(layer, port)), albedo);
    }
    assert_eq!(
        g.material_node(NodeId(5)).unwrap().inputs[0].source.node,
        id
    );
    let recipe = instantiate_recipe(&g, photo(5)).unwrap();
    assert_eq!(
        recipe.material_node(NodeId(1)).unwrap().params,
        P::ColorSource(photo(5))
    );
    assert_eq!(
        recipe.material_node(parent(albedo).node).unwrap().params,
        P::ColorSource(photo(2))
    );
}

#[test]
fn add_move_remove_and_replay_restore_the_complete_mixed_stack() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let paint = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::AddDecalLayer {
        token: ImportToken(1),
        source: OpaqueLocator("decal".into()),
    })
    .unwrap();
    s.complete_decal_import(ImportToken(1), photo(3)).unwrap();
    let decal = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::SelectLayer { node: Some(paint) })
        .unwrap();
    let before = graph(&s);
    s.dispatch(CommandRequest::SetExportSettings {
        settings: plan(&before),
    })
    .unwrap();
    let id = add(&mut s, 2);
    let added = graph(&s);
    assert_eq!(layer_stack(&added), [paint, id, decal]);
    assert_eq!(
        added.material_nodes().len(),
        before.material_nodes().len() + 7
    );
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), added);
    s.dispatch(CommandRequest::MoveLayer { node: id, index: 2 })
        .unwrap();
    let moved = graph(&s);
    assert_eq!(layer_stack(&moved), [paint, decal, id]);
    assert_eq!(s.export_settings().unwrap(), &plan(&moved));
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), added);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), moved);
    s.dispatch(CommandRequest::RemoveLayer { node: id })
        .unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), moved);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), before);
}

#[test]
fn stale_failed_and_wrong_purpose_completions_preserve_history() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let before = s.snapshot();
    let history = s.history();
    request(&mut s, ImportToken(2));
    request(&mut s, ImportToken(3));
    assert!(
        s.complete_layer_material_import(ImportToken(2), photo(2))
            .is_err()
    );
    assert!(
        s.complete_material_import(ImportToken(3), photo(2))
            .is_err()
    );
    assert!(s.complete_decal_import(ImportToken(3), photo(2)).is_err());
    let invalid = SourceDescriptor {
        interpretation: InputInterpretation::LinearHeight,
        ..photo(2)
    };
    assert!(
        s.complete_layer_material_import(ImportToken(3), invalid)
            .is_err()
    );
    s.fail_import(ImportToken(3)).unwrap();
    assert!(
        s.complete_layer_material_import(ImportToken(3), photo(2))
            .is_err()
    );
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.history(), history);
    let id = add(&mut s, 2);
    let token = ImportToken(4);
    s.dispatch(CommandRequest::ReplaceMaterialPhoto {
        node: id,
        token,
        source: OpaqueLocator("new".into()),
    })
    .unwrap();
    s.dispatch(CommandRequest::RemoveLayer { node: id })
        .unwrap();
    s.dispatch(CommandRequest::Undo).unwrap();
    let restored = s.snapshot();
    assert_eq!(
        s.complete_layer_material_import(token, photo(3))
            .unwrap_err(),
        CommandError::StaleImport(token)
    );
    assert_eq!(s.snapshot(), restored);
}

#[test]
fn ranged_parameters_group_and_replacement_preserves_edits_and_ids() {
    use ParameterId::*;
    use ParameterValue::{Bool, Float};
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = add(&mut s, 2);
    let before = graph(&s);
    for (p, value) in [
        (HeightOffset, -1.1),
        (HeightOffset, 1.1),
        (HeightSoftness, -0.1),
        (HeightSoftness, 1.1),
        (HeightScale, -0.1),
        (HeightScale, 4.1),
        (HeightScale, f32::NAN),
        (HeightWrap, -0.1),
        (HeightWrap, 1.1),
        (HeightWrap, f32::NAN),
        (PreserveDetails, -0.1),
        (PreserveDetails, 1.1),
        (PreserveDetails, f32::NAN),
        (HeightOffset, f32::NAN),
        (LayerOpacity, 1.1),
    ] {
        assert!(s.dispatch(set(id, p, Float(value), None)).is_err());
    }
    let gesture = GestureId(5);
    s.dispatch(CommandRequest::BeginGesture {
        gesture,
        address: ParameterAddress {
            node: id,
            parameter: HeightOffset,
        },
    })
    .unwrap();
    for (p, v) in [
        (HeightOffset, Float(-1.0)),
        (HeightSoftness, Float(1.0)),
        (HeightScale, Float(2.5)),
        (HeightWrap, Float(0.5)),
        (PreserveDetails, Float(1.0)),
        (CoverFromAbove, Bool(true)),
    ] {
        s.dispatch(set(id, p, v, Some(gesture))).unwrap();
    }
    s.dispatch(CommandRequest::CommitGesture { gesture })
        .unwrap();
    let edited = graph(&s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), edited);
    let token = ImportToken(4);
    let source = OpaqueLocator("replacement".into());
    let outcome = s
        .dispatch(CommandRequest::ReplaceMaterialPhoto {
            node: id,
            token,
            source: source.clone(),
        })
        .unwrap();
    assert_eq!(outcome.effects, [Effect::LoadLayerPhoto { token, source }]);
    s.complete_layer_material_import(token, photo(4)).unwrap();
    let mut expected = MaterialGraphDto::from(edited.clone());
    let old = MaterialNodeParams::ColorSource(photo(2));
    expected
        .graph
        .iter_mut()
        .find(|n| n.params == old)
        .unwrap()
        .params = MaterialNodeParams::ColorSource(photo(4));
    assert_eq!(graph(&s), Graph::try_from(expected).unwrap());
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), edited);
}

fn key(node: &MaterialNode, port: OutputPort, inputs: &[CacheKey]) -> CacheKey {
    let extent = photo(1).extent;
    material_node_cache_key(node, port, inputs, extent, extent, CacheRevisions::CURRENT).unwrap()
}

#[test]
fn channel_controls_keep_legacy_keys_and_undo_one_gesture() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let node = add(&mut s, 2);
    let original = graph(&s);
    let layer = original.material_node(node).unwrap();
    let legacy = serde_json::to_string(layer).unwrap();
    assert!(!legacy.contains("\"channels\""));
    let decoded: MaterialNode = serde_json::from_str(&legacy).unwrap();
    let keys: Vec<_> = (0..layer.inputs.len())
        .map(|i| CacheKey([i as u8; 32]))
        .collect();
    // Schema-2 fixture bytes for the default generated layer at 40 x 20.
    // Include the historical port tags, height settings and edge order independently of the encoder.
    for (port, tag, format, parents) in [
        (OutputPort::Albedo, 0, 1, &[0, 1, 4, 5, 6, 7][..]),
        (OutputPort::Height, 1, 0, &[1, 4, 5, 6, 7]),
        (OutputPort::Roughness, 7, 0, &[2, 1, 4, 5, 6, 7]),
        (OutputPort::Metallic, 8, 0, &[3, 1, 4, 5, 6, 7]),
        (OutputPort::BlendMask, 10, 0, &[1, 5]),
    ] {
        let mut bytes = b"texelith.node-cache\0".to_vec();
        bytes.extend([2u32, 1, 1].into_iter().flat_map(u32::to_le_bytes));
        bytes.extend([18, tag, format, 1, 1]);
        bytes.extend([1f32, 0., 0.25].into_iter().flat_map(f32::to_le_bytes));
        bytes.push(0);
        bytes.extend(1f32.to_le_bytes());
        for &parent in parents {
            bytes.extend([parent; 32]);
        }
        bytes.extend(
            [40u32, 20, 40, 20, 40, 20]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        );
        let golden = CacheKey(*blake3::hash(&bytes).as_bytes());
        assert_eq!(key(layer, port, &keys), golden, "{port:?}");
        assert_eq!(key(&decoded, port, &keys), golden);
    }
    let gesture = GestureId(19);
    let parameter = ParameterId::LayerChannels;
    s.dispatch(CommandRequest::BeginGesture {
        gesture,
        address: ParameterAddress { node, parameter },
    })
    .unwrap();
    let mut channels = LayerChannels::default();
    channels.enabled[1] = false;
    for value in [0.25, 0.75] {
        channels.albedo.brightness = value;
        s.dispatch(set(
            node,
            parameter,
            ParameterValue::LayerChannels(channels),
            Some(gesture),
        ))
        .unwrap();
    }
    s.dispatch(CommandRequest::CommitGesture { gesture })
        .unwrap();
    let edited = graph(&s);
    let changed = edited.material_node(node).unwrap();
    let below = changed
        .inputs
        .iter()
        .position(|e| e.port == InputPort::Height)
        .unwrap();
    assert_eq!(key(changed, OutputPort::Height, &keys), keys[below]);
    for port in [
        OutputPort::BlendMask,
        OutputPort::Roughness,
        OutputPort::Metallic,
    ] {
        assert_eq!(key(layer, port, &keys), key(changed, port, &keys));
    }
    assert_ne!(
        key(changed, OutputPort::Albedo, &keys),
        key(layer, OutputPort::Albedo, &keys)
    );
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), original);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), edited);
}

#[test]
fn placement_round_trips_and_a_drag_is_one_edit() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let node = add(&mut s, 2);
    let before = graph(&s);
    let document = s.layer_document().unwrap();
    assert!(
        !serde_json::to_string(&document.layers)
            .unwrap()
            .contains("placement")
    );
    assert!(
        !serde_json::to_string(&before.material_node(node).unwrap())
            .unwrap()
            .contains("placement")
    );
    let parameter = ParameterId::LayerPlacement;
    let gesture = GestureId(12);
    s.dispatch(CommandRequest::BeginGesture {
        gesture,
        address: ParameterAddress { node, parameter },
    })
    .unwrap();
    let mut placement = Placement {
        mode: PlacementMode::Freeform,
        rotation: -30.,
        offset: [0.1, -0.2],
        ..Default::default()
    };
    for count in [1.5, 3.] {
        placement.scale = [count; 2];
        s.dispatch(set(
            node,
            parameter,
            ParameterValue::Placement(placement),
            Some(gesture),
        ))
        .unwrap();
    }
    s.dispatch(CommandRequest::CommitGesture { gesture })
        .unwrap();
    let edited = graph(&s);
    let doc = s.layer_document().unwrap();
    let saved = serde_json::to_vec(&doc.layers).unwrap();
    let layers: LayerDoc = serde_json::from_slice(&saved).unwrap();
    assert_eq!(layers.layer(LayerId(node.0)).unwrap().placement, placement);
    assert_eq!(
        decompile(&compile(&doc.base, &layers).unwrap()).unwrap().1,
        layers
    );
    let inputs = vec![CacheKey([1; 32]); before.material_node(node).unwrap().inputs.len()];
    for port in CHANNELS.into_iter().chain([OutputPort::BlendMask]) {
        assert_ne!(
            key(before.material_node(node).unwrap(), port, &inputs),
            key(edited.material_node(node).unwrap(), port, &inputs)
        );
    }
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), edited);
}

fn import_set(s: &mut Session, token: ImportToken, maps: SurfaceMaps<SourceDescriptor>) -> NodeId {
    let files = maps
        .try_map(|p, _| Ok::<_, ()>(OpaqueLocator(format!("{p:?}.png"))))
        .unwrap();
    s.dispatch(CommandRequest::AddMaterialSet {
        token,
        files: Box::new(files),
    })
    .unwrap();
    s.complete_material_set_import(token, maps).unwrap();
    s.view_state().selected_layer.unwrap()
}

#[test]
fn atlas_region_and_opacity_survive_compile_and_history() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let maps = SurfaceMaps {
        albedo: Some(photo(2)),
        opacity: Some(SourceDescriptor {
            interpretation: InputInterpretation::LinearHeight,
            ..photo(3)
        }),
        ..Default::default()
    };
    let id = import_set(&mut s, ImportToken(1), maps);
    let before = graph(&s);
    let region = Some([0.25, 0., 0.75, 1.]);
    s.dispatch(set(
        id,
        ParameterId::AtlasRegion,
        ParameterValue::AtlasRegion(region),
        None,
    ))
    .unwrap();
    let doc = s.layer_document().unwrap();
    let layer = &doc.layers.layers[0];
    assert_eq!(layer.placement.mode, PlacementMode::Freeform);
    let LayerKind::Material {
        source: SurfaceSource::Imported(m),
        height_blend,
    } = &layer.kind
    else {
        panic!("atlas");
    };
    assert!(!height_blend.enabled);
    assert_eq!(m.region, region);
    let compiled = doc.compile().unwrap();
    assert_eq!(decompile(&compiled).unwrap().1, doc.layers);
    let saved = serde_json::to_vec(&doc.layers).unwrap();
    assert_eq!(
        serde_json::from_slice::<LayerDoc>(&saved).unwrap(),
        doc.layers
    );
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), before);
}

#[test]
fn atlas_absent_preserves_legacy_surface_encoding_and_keys() {
    let maps = SurfaceMaps {
        albedo: Some(photo(2)),
        ..Default::default()
    };
    let legacy = serde_json::json!({ "albedo": photo(2), "height": null, "roughness": null, "metallic": null, "normal": null, "ao": null });
    assert_eq!(serde_json::to_value(&maps).unwrap(), legacy);
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = import_set(
        &mut s,
        ImportToken(1),
        serde_json::from_value(legacy).unwrap(),
    );
    let g = graph(&s);
    let n = g.material_node(id).unwrap();
    let keys = vec![CacheKey([1; 32]); n.inputs.len()];
    assert_eq!(
        CHANNELS.map(|port| blake3::Hash::from(key(n, port, &keys).0)
            .to_hex()
            .to_string()),
        [
            "d064b26ceb77d502a3212fd4c6c44b26c644a3dd3610c2284d2d145187f8fe77",
            "6baf1aeac688b6b04d258cfd362e016805911241a74841a46b5208f27d744fb1",
            "f99a2f44c3190f19f8ea7ddf2eb104f835f199af4521e5f9a83fb22cc0f1006d",
            "2df108517ff3d3ff1bd6a363af91e34d9206c20d03821693cdd153e990778d7c",
        ]
    );
}

#[test]
fn linked_maps_and_solid_survive_history_gestures_and_reopen() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let maps = SurfaceMaps {
        normal: Some((
            SourceDescriptor {
                interpretation: InputInterpretation::LinearNormal,
                ..photo(2)
            },
            NormalConvention::DirectX,
        )),
        ao: Some(SourceDescriptor {
            interpretation: InputInterpretation::LinearHeight,
            ..photo(3)
        }),
        ..Default::default()
    };
    let base = graph(&s);
    let id = import_set(&mut s, ImportToken(1), maps.clone());
    let initial = graph(&s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), base);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), initial);
    let map = SourceDescriptor {
        interpretation: InputInterpretation::LinearHeight,
        ..photo(4)
    };
    s.dispatch(CommandRequest::ReplaceMaterialMap {
        node: id,
        channel: OutputPort::Ao,
        token: ImportToken(2),
        source: OpaqueLocator("new-ao.png".into()),
    })
    .unwrap();
    s.complete_material_map_import(ImportToken(2), map.clone())
        .unwrap();
    let replaced = graph(&s);
    assert_eq!(
        sub(initial.material_node(id).unwrap(), OutputPort::Ao),
        sub(replaced.material_node(id).unwrap(), OutputPort::Ao)
    );
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), initial);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), replaced);
    s.dispatch(CommandRequest::AddMaterialSolid {
        values: Default::default(),
    })
    .unwrap();
    let solid = s.view_state().selected_layer.unwrap();
    let added = graph(&s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), replaced);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), added);
    let g = GestureId(1);
    s.dispatch(CommandRequest::BeginGesture {
        gesture: g,
        address: ParameterAddress {
            node: solid,
            parameter: ParameterId::SolidHeight,
        },
    })
    .unwrap();
    s.dispatch(set(
        solid,
        ParameterId::SolidHeight,
        ParameterValue::Float(0.8),
        Some(g),
    ))
    .unwrap();
    s.dispatch(CommandRequest::CommitGesture { gesture: g })
        .unwrap();
    let edited = graph(&s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), added);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(graph(&s), edited);
    let node = edited.material_node(solid).unwrap();
    let inputs: Vec<_> = (0..node.inputs.len())
        .map(|i| CacheKey([i as u8; 32]))
        .collect();
    for port in [OutputPort::Normal, OutputPort::Ao] {
        let i = node
            .inputs
            .iter()
            .position(|e| Some(e.port) == port.stack_input())
            .unwrap();
        assert_eq!(key(node, port, &inputs), inputs[i]);
    }
    let assets = [photo(1), maps.normal.unwrap().0, map]
        .into_iter()
        .enumerate()
        .map(|(i, s)| AssetRef {
            id: i as u64 + 1,
            relative_path: format!("map-{i}.png"),
            decoded_hash: s.content_hash,
            interpretation: s.interpretation,
        })
        .collect();
    let doc = s.layer_document().unwrap();
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 2,
        kind: texelith_core::DocumentKind::Material,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        assets,
        export: plan(&edited),
        view: s.view_state().clone().into(),
    };
    let reopened =
        validate_project(serde_json::from_slice(&serde_json::to_vec(&file).unwrap()).unwrap())
            .unwrap();
    assert_eq!(reopened.graph(), &edited);
    assert_eq!(reopened.document(), &file);
}

#[test]
fn set_import_requires_the_requested_channels_and_allows_retry_without_partial_edits() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let token = ImportToken(10);
    let before = s.snapshot().unwrap();
    let history = s.history();
    assert!(
        s.dispatch(CommandRequest::AddMaterialSet {
            token,
            files: Box::default()
        })
        .is_err()
    );
    let files = SurfaceMaps {
        albedo: Some(OpaqueLocator("a.png".into())),
        ao: Some(OpaqueLocator("ao.png".into())),
        ..Default::default()
    };
    s.dispatch(CommandRequest::AddMaterialSet {
        token,
        files: Box::new(files),
    })
    .unwrap();
    let mut maps = SurfaceMaps {
        albedo: Some(photo(2)),
        ..Default::default()
    };
    assert!(s.complete_material_set_import(token, maps.clone()).is_err());
    maps.ao = Some(photo(3));
    assert!(s.complete_material_set_import(token, maps.clone()).is_err());
    assert_eq!(s.snapshot().unwrap(), before);
    assert_eq!(s.history(), history);
    maps.ao.as_mut().unwrap().interpretation = InputInterpretation::LinearHeight;
    s.complete_material_set_import(token, maps).unwrap();
    assert_eq!(s.history().undo_entries, history.undo_entries + 1);
}

#[test]
fn typed_normal_base_skips_layer_detail_normal_including_when_a_mask_has_a_normal() {
    let mut s = session(InputInterpretation::LinearNormal);
    let id = import_set(
        &mut s,
        ImportToken(1),
        SurfaceMaps {
            normal: Some((
                SourceDescriptor {
                    interpretation: InputInterpretation::LinearNormal,
                    ..photo(2)
                },
                NormalConvention::DirectX,
            )),
            ao: Some(SourceDescriptor {
                interpretation: InputInterpretation::LinearHeight,
                ..photo(3)
            }),
            ..Default::default()
        },
    );
    s.dispatch(CommandRequest::AddMask { node: id }).unwrap();
    let g = graph(&s);
    assert!(matches!(
        g.material_node(g.material_outputs().unwrap()[&MapKind::Normal].node)
            .unwrap()
            .params,
        MaterialNodeParams::NormalSource { .. }
    ));
    assert!(
        g.material_nodes()
            .iter()
            .all(|n| n.inputs.iter().all(|e| !matches!(
                e.port,
                InputPort::DetailNormal | InputPort::LayerChannel(OutputPort::Normal)
            )))
    );
    assert!(g.material_node(id).unwrap().has_output(OutputPort::Ao));
    assert_eq!(
        s.layer_document()
            .unwrap()
            .layers
            .clone()
            .sources_mut()
            .count(),
        2
    );
}

#[test]
fn channel_keys_follow_the_weight_and_alias_bypassed_inputs() {
    use ParameterId::*;
    use ParameterValue::{Bool, Float};
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = add(&mut s, 2);
    let g = graph(&s);
    let node = g.material_node(id).unwrap();
    let inputs: Vec<_> = (0..8).map(|i| CacheKey([i; 32])).collect();
    for (parameter, value) in [
        (HeightOffset, Float(0.3)),
        (HeightSoftness, Float(0.8)),
        (HeightScale, Float(0.5)),
        (CoverFromAbove, Bool(true)),
    ] {
        s.dispatch(set(id, parameter, value, None)).unwrap();
        let current = graph(&s);
        for port in CHANNELS {
            assert_ne!(
                key(current.material_node(id).unwrap(), port, &inputs),
                key(node, port, &inputs)
            );
        }
        s.dispatch(CommandRequest::Undo).unwrap();
    }
    for (parameter, value) in [(LayerOpacity, Float(0.0)), (LayerVisible, Bool(false))] {
        s.dispatch(set(id, parameter, value, None)).unwrap();
        let current = graph(&s);
        for (i, port) in CHANNELS.into_iter().enumerate() {
            assert_eq!(
                key(current.material_node(id).unwrap(), port, &inputs),
                inputs[i]
            );
        }
        s.dispatch(CommandRequest::Undo).unwrap();
    }
    s.dispatch(set(id, HeightBlend, Bool(false), None)).unwrap();
    let off = graph(&s);
    for (i, port) in CHANNELS.into_iter().enumerate() {
        for changed in 0..8 {
            let mut modified = inputs.clone();
            modified[changed] = CacheKey([99; 32]);
            assert_eq!(
                key(node, port, &inputs) != key(node, port, &modified),
                changed == i || changed == 1 || changed >= 4
            );
            let off = off.material_node(id).unwrap();
            assert_eq!(
                key(off, port, &inputs) != key(off, port, &modified),
                changed == i || changed == i + 4
            );
        }
    }
    s.dispatch(set(id, HeightScale, Float(0.5), None)).unwrap();
    let scaled_off = graph(&s);
    for port in CHANNELS {
        let before_key = key(off.material_node(id).unwrap(), port, &inputs);
        let after_key = key(scaled_off.material_node(id).unwrap(), port, &inputs);
        if port == OutputPort::Height {
            assert_ne!(after_key, before_key);
        } else {
            assert_eq!(after_key, before_key);
        }
    }
}

#[test]
fn height_only_stack_blends_height_and_requires_it_even_when_blending_is_off() {
    let mut s = session(InputInterpretation::LinearHeight);
    let id = add(&mut s, 2);
    let g = graph(&s);
    let layer = g.material_node(id).unwrap();
    assert_eq!(layer.inputs.len(), 5);
    for port in CHANNELS {
        assert_eq!(layer.has_output(port), port == OutputPort::Height);
        assert_eq!(sub(layer, port).port, port);
    }
    let inputs = [CacheKey([1; 32]); 5];
    let blended = key(layer, OutputPort::Height, &inputs);
    assert_ne!(blended, inputs[0]);
    s.dispatch(set(
        id,
        ParameterId::HeightBlend,
        ParameterValue::Bool(false),
        None,
    ))
    .unwrap();
    assert_ne!(
        key(
            graph(&s).material_node(id).unwrap(),
            OutputPort::Height,
            &inputs
        ),
        blended
    );
    let mut dto = MaterialGraphDto::from(graph(&session(InputInterpretation::SrgbPhoto)));
    dto.outputs.remove(&MapKind::Height);
    let mut no_height = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: Graph::try_from(dto).unwrap(),
    });
    assert!(
        !no_height
            .availability()
            .iter()
            .find(|a| a.id == CommandId::AddMaterialLayer)
            .unwrap()
            .enabled
    );
    assert!(
        no_height
            .dispatch(CommandRequest::AddMaterialLayer {
                token: ImportToken(1),
                source: OpaqueLocator("photo".into())
            })
            .is_err()
    );
}

#[test]
fn seamless_bypass_keeps_owned_nodes_and_follows_the_global_switch() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    s.dispatch(CommandRequest::ConfigureMaterial {
        seamless: false,
        painted_mask: true,
    })
    .unwrap();
    let id = add(&mut s, 2);
    let off = graph(&s);
    let albedo = sub(off.material_node(id).unwrap(), OutputPort::Albedo);
    assert_eq!(
        off.material_node(albedo.node).unwrap().params,
        MaterialNodeParams::ColorSource(photo(2))
    );
    let on = configure_material(&off, true, true).unwrap();
    let layer = on.material_node(id).unwrap();
    let stage = on
        .material_node(sub(layer, OutputPort::Albedo).node)
        .unwrap();
    assert!(matches!(stage.params, MaterialNodeParams::Seamless { .. }));
    assert_eq!(stage.inputs[0].source, albedo);
    for port in [OutputPort::Roughness, OutputPort::Metallic] {
        let surface = on.material_node(sub(layer, port).node).unwrap();
        assert_eq!(surface.inputs.len(), 1);
        assert_eq!(surface.inputs[0].source.node, stage.id);
    }
    assert_eq!(configure_material(&on, false, true).unwrap(), off);
    s.dispatch(CommandRequest::RemoveLayer { node: id })
        .unwrap();
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(graph(&s), off);
}

#[test]
fn rejects_shared_external_and_exported_sub_materials() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let first = add(&mut s, 2);
    let second = add(&mut s, 3);
    let g = graph(&s);
    assert!(matches!(
        g.material_node(second).unwrap().params,
        MaterialNodeParams::MaterialLayer { ordinal: 2, .. }
    ));
    let layer = g.material_node(first).unwrap();
    let private = sub(layer, OutputPort::Height);
    let mut dto = MaterialGraphDto::from(g.clone());
    dto.graph
        .iter_mut()
        .find(|n| n.id == second)
        .unwrap()
        .inputs[4..]
        .clone_from_slice(&layer.inputs[4..]);
    assert!(Graph::try_from(dto).is_err());
    let mut dto = MaterialGraphDto::from(g.clone());
    dto.graph.push(MaterialNode {
        id: NodeId(100),
        params: MaterialNodeParams::NormalizeHeight {},
        inputs: vec![InputEdge {
            port: InputPort::Height,
            source: private,
        }],
    });
    assert!(Graph::try_from(dto).is_err());
    let mut output = plan(&g);
    let roughness = sub(layer, OutputPort::Roughness);
    let reference = output
        .outputs
        .iter_mut()
        .flat_map(|o| &mut o.channels)
        .find_map(|c| match &mut c.source {
            ChannelSource::Map(r, _) if r.port == OutputPort::Roughness => Some(r),
            _ => None,
        })
        .unwrap();
    *reference = roughness;
    assert_eq!(
        validate_export_for_graph(&output, &g),
        Err(CoreError::InvalidMaterial(
            "cannot export private material layer nodes"
        ))
    );
}

#[test]
fn linked_project_reopens_with_both_assets_and_exports_the_stack() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    add(&mut s, 2);
    let g = graph(&s);
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 1,
        kind: texelith_core::DocumentKind::Material,
        export: plan(&g),
        assets: [1u8, 2]
            .map(|id| AssetRef {
                id: u64::from(id),
                relative_path: format!("photo-{id}.png"),
                decoded_hash: photo(id).content_hash,
                interpretation: InputInterpretation::SrgbPhoto,
            })
            .to_vec(),
        graph: g.clone().into(),
        layers: LayerDoc::default(),
        model: None,
        view: s.view_state().clone().into(),
    };
    let mut json = serde_json::to_value(&file).unwrap();
    for node in json["graph"]["graph"].as_array_mut().unwrap() {
        if let Some(source) = node["params"].get("ColorSource") {
            assert_eq!(source.as_object().unwrap().len(), 3);
            assert_eq!(source["content_hash"].as_array().unwrap().len(), 32);
        }
        if let Some(layer) = node["params"].get_mut("MaterialLayer") {
            for field in [
                "height_blend",
                "offset",
                "softness",
                "cover_from_above",
                "height_scale",
            ] {
                layer.as_object_mut().unwrap().remove(field).unwrap();
            }
        }
    }
    let bytes = serde_json::to_string(&json).unwrap();
    assert!(!bytes.contains("pixels") && !bytes.contains("rgba8"));
    let mut opened = Session::new();
    let token = ProjectOpenToken(1);
    opened.begin_project_open(token).unwrap();
    opened
        .complete_project_open(
            token,
            validate_project(serde_json::from_str(&bytes).unwrap()).unwrap(),
        )
        .unwrap();
    assert_eq!(graph(&opened), g);
    assert_eq!(opened.project_assets(), file.assets);
    let outcome = opened.dispatch(CommandRequest::RequestExport {}).unwrap();
    let [Effect::Export { capture, .. }] = outcome.effects.as_slice() else {
        panic!("expected export capture")
    };
    assert!(capture.sources.contains(&photo(1)) && capture.sources.contains(&photo(2)));
    let mut missing = file;
    missing.assets.pop();
    assert!(validate_project(missing).is_err());
}

#[test]
fn wrap_and_preserve_details_default_to_zero_and_only_reshape_the_height_key() {
    use ParameterId::*;
    use ParameterValue::Float;
    for id in [HeightWrap, PreserveDetails] {
        let descriptor = id.material_descriptor();
        assert_eq!(descriptor.node_kinds, ["MaterialLayer"]);
        assert_eq!(
            descriptor.value_schema,
            ParameterSchema::Float {
                min: 0.0,
                max: 1.0,
                min_exclusive: false,
                default: 0.0
            }
        );
    }
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = add(&mut s, 2);
    let initial = graph(&s);
    let node = initial.material_node(id).unwrap();
    let inputs: Vec<_> = (0..8).map(|i| CacheKey([i; 32])).collect();
    // Defaults add nothing to the serialized layer or to any cache key.
    let json = serde_json::to_string(&node.params).unwrap();
    assert!(!json.contains("wrap") && !json.contains("preserve_details"));
    assert_eq!(node.params.parameter(HeightWrap).unwrap(), Float(0.0));
    assert_eq!(node.params.parameter(PreserveDetails).unwrap(), Float(0.0));
    let blend_mask = key(node, OutputPort::BlendMask, &inputs);
    for port in CHANNELS {
        assert_ne!(blend_mask, key(node, port, &inputs));
    }
    for (parameter, value) in [(HeightWrap, 0.4), (PreserveDetails, 0.7)] {
        s.dispatch(set(id, parameter, Float(value), None)).unwrap();
        let current = graph(&s);
        let current = current.material_node(id).unwrap();
        for port in CHANNELS {
            assert_eq!(
                key(current, port, &inputs) != key(node, port, &inputs),
                port == OutputPort::Height,
                "{parameter:?} {port:?}"
            );
        }
        // The blend weight does not depend on either control.
        assert_eq!(key(current, OutputPort::BlendMask, &inputs), blend_mask);
        let json = serde_json::to_string(&current.params).unwrap();
        let restored: MaterialNodeParams = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, current.params);
        s.dispatch(CommandRequest::Undo).unwrap();
        assert_eq!(graph(&s), initial);
    }
}

#[test]
fn blend_mask_output_belongs_to_material_layers_and_follows_the_weight_inputs() {
    use ParameterId::*;
    use ParameterValue::{Bool, Float};
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = add(&mut s, 2);
    let g = graph(&s);
    let node = g.material_node(id).unwrap();
    assert!(node.has_output(OutputPort::BlendMask));
    assert_eq!(OutputPort::BlendMask.map_kind(), MapKind::Mask);
    assert!(OutputPort::BlendMask.stack_input().is_none());
    assert!(!node.detail_passthrough(OutputPort::BlendMask));
    let base = g.material_node(NodeId(2)).unwrap();
    assert!(!base.has_output(OutputPort::BlendMask));
    let inputs: Vec<_> = (0..8).map(|i| CacheKey([i; 32])).collect();
    let reference = key(node, OutputPort::BlendMask, &inputs);
    for (parameter, value) in [
        (LayerOpacity, Float(0.5)),
        (HeightOffset, Float(0.3)),
        (HeightSoftness, Float(0.8)),
        (HeightScale, Float(0.5)),
        (CoverFromAbove, Bool(true)),
        (LayerVisible, Bool(false)),
    ] {
        s.dispatch(set(id, parameter, value, None)).unwrap();
        assert_ne!(
            key(
                graph(&s).material_node(id).unwrap(),
                OutputPort::BlendMask,
                &inputs
            ),
            reference,
            "{parameter:?}"
        );
        s.dispatch(CommandRequest::Undo).unwrap();
    }
    // Only the stack height and the layer's own height feed the weight.
    let height_below = node
        .inputs
        .iter()
        .position(|e| e.port == InputPort::Height)
        .unwrap();
    let layer_height = node
        .inputs
        .iter()
        .position(|e| e.port == InputPort::LayerChannel(OutputPort::Height))
        .unwrap();
    for changed in 0..8 {
        let mut modified = inputs.clone();
        modified[changed] = CacheKey([99; 32]);
        assert_eq!(
            key(node, OutputPort::BlendMask, &inputs)
                != key(node, OutputPort::BlendMask, &modified),
            changed == height_below || changed == layer_height
        );
    }
}

#[test]
fn blur_and_frequency_defaults_keep_legacy_cache_keys() {
    use ParameterId::*;
    use ParameterValue::{Bool, Float};
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = add(&mut s, 2);
    let initial = graph(&s);
    let node = initial.material_node(id).unwrap();
    let inputs: Vec<_> = (0..8).map(|i| CacheKey([i; 32])).collect();
    let ports = CHANNELS.into_iter().chain([OutputPort::BlendMask]);
    let json = serde_json::to_string(&node.params).unwrap();
    assert!(!json.contains("blur_underlying") && !json.contains("frequency_"));
    for port in ports.clone() {
        s.dispatch(set(id, HeightFrequencyRadius, Float(32.0), None))
            .unwrap();
        s.dispatch(set(id, BlurUnderlying, Float(0.0), None))
            .unwrap();
        assert_eq!(
            key(graph(&s).material_node(id).unwrap(), port, &inputs),
            key(node, port, &inputs)
        );
    }

    let weight = key(node, OutputPort::BlendMask, &inputs);
    s.dispatch(set(id, BlurUnderlying, Float(32.0), None))
        .unwrap();
    assert_ne!(
        key(
            graph(&s).material_node(id).unwrap(),
            OutputPort::BlendMask,
            &inputs
        ),
        weight
    );
    s.dispatch(set(id, HeightBlend, Bool(false), None)).unwrap();
    let disabled = graph(&s);
    s.dispatch(set(id, BlurUnderlying, Float(0.0), None))
        .unwrap();
    for port in ports {
        assert_eq!(
            key(graph(&s).material_node(id).unwrap(), port, &inputs),
            key(disabled.material_node(id).unwrap(), port, &inputs),
        );
    }
}

#[test]
fn placement_wrap_and_preserve_details_survive_a_project_round_trip() {
    use ParameterId::*;
    use ParameterValue::Float;
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = add(&mut s, 2);
    s.dispatch(set(id, HeightWrap, Float(0.25), None)).unwrap();
    s.dispatch(set(id, PreserveDetails, Float(0.75), None))
        .unwrap();
    s.dispatch(set(
        id,
        LayerPlacement,
        ParameterValue::Placement(Placement {
            mode: PlacementMode::Freeform,
            scale: [2., 0.5],
            offset: [-0.3, 0.25],
            rotation: 45.,
            ..Default::default()
        }),
        None,
    ))
    .unwrap();
    let mut channels = texelith_core::LayerChannels::default();
    channels.albedo.hue = 95.;
    channels.roughness = [0.2, 0.8];
    s.dispatch(set(
        id,
        LayerChannels,
        ParameterValue::LayerChannels(channels),
        None,
    ))
    .unwrap();
    let edited = graph(&s);
    let revision = s.document_revision();
    s.dispatch(CommandRequest::SetLayerTag {
        node: id,
        tag: Some(TagColour::Purple),
    })
    .unwrap();
    assert_eq!(graph(&s), edited);
    assert_eq!(s.document_revision(), revision + 1);
    let doc = s.layer_document().unwrap();
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 2,
        kind: texelith_core::DocumentKind::Material,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        assets: [1u8, 2]
            .map(|id| AssetRef {
                id: u64::from(id),
                relative_path: format!("photo-{id}.png"),
                decoded_hash: photo(id).content_hash,
                interpretation: InputInterpretation::SrgbPhoto,
            })
            .to_vec(),
        export: plan(&edited),
        view: s.view_state().clone().into(),
    };
    let bytes = serde_json::to_vec(&file).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("preserve_details"));
    let reopened = validate_project(serde_json::from_slice(&bytes).unwrap()).unwrap();
    assert_eq!(reopened.graph(), &edited);
    assert_eq!(reopened.document(), &file);
    let layer = reopened.graph().material_node(id).unwrap();
    assert_eq!(layer.params.parameter(HeightWrap).unwrap(), Float(0.25));
    assert_eq!(
        layer.params.parameter(PreserveDetails).unwrap(),
        Float(0.75)
    );
}

#[test]
fn procedural_surfaces_round_trip_without_assets() {
    let mut s = Session::new();
    s.dispatch(CommandRequest::NewMix {
        base: Some(SolidValues::default()),
        extent: Extent::square(1024),
    })
    .unwrap();
    let noise = NoiseSurface {
        kind: NoiseKind::Worley,
        scale: 64,
        octaves: 8,
        seed: 42,
        ..Default::default()
    };
    let liquid = LiquidSurface {
        level: 0.67,
        colour: [0.25, 0.45, 0.7],
        ..Default::default()
    };
    s.dispatch(CommandRequest::AddMaterialNoise { values: noise })
        .unwrap();
    let lower = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::AddMaterialLiquid { values: liquid })
        .unwrap();
    let upper = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::GroupLayers {
        nodes: vec![lower, upper],
    })
    .unwrap();
    let doc = s.layer_document().unwrap();
    let edited = graph(&s);
    let project = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 2,
        kind: texelith_core::DocumentKind::Material,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        assets: vec![],
        export: plan(&edited),
        view: s.view_state().clone().into(),
    };
    let reopened =
        validate_project(serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap())
            .unwrap();
    assert_eq!(reopened.graph(), &edited);
    assert_eq!(
        decompile(&compile(&doc.base, &doc.layers).unwrap())
            .unwrap()
            .1,
        doc.layers
    );
    let package = SmartMaterial {
        format: SmartMaterial::FORMAT.into(),
        version: 1,
        name: "Water on noise".into(),
        group: doc.layers.layers[0].clone(),
        assets: vec![],
    };
    let decoded: SmartMaterial =
        serde_json::from_slice(&serde_json::to_vec(&package).unwrap()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded, package);
    assert!(
        s.dispatch(set(
            lower,
            ParameterId::NoiseSurface,
            ParameterValue::Noise(NoiseSurface {
                octaves: 9,
                ..noise
            }),
            None
        ))
        .is_err()
    );
    assert!(
        s.dispatch(set(
            upper,
            ParameterId::LiquidSurface,
            ParameterValue::Liquid(LiquidSurface {
                level: f32::NAN,
                ..liquid
            }),
            None
        ))
        .is_err()
    );
}

#[test]
fn liquid_cache_keys_read_entering_height_with_height_blend_off() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    s.dispatch(CommandRequest::AddMaterialLiquid {
        values: Default::default(),
    })
    .unwrap();
    let graph = graph(&s);
    let layer = graph
        .material_node(s.view_state().selected_layer.unwrap())
        .unwrap();
    let i = layer
        .inputs
        .iter()
        .position(|e| e.port == InputPort::Height)
        .unwrap();
    let inputs = vec![CacheKey([1; 32]); layer.inputs.len()];
    let mut raised = inputs.clone();
    raised[i] = CacheKey([2; 32]);
    for port in [
        OutputPort::Albedo,
        OutputPort::Height,
        OutputPort::Roughness,
        OutputPort::Metallic,
        OutputPort::BlendMask,
    ] {
        assert_ne!(key(layer, port, &inputs), key(layer, port, &raised));
    }
}

fn imported_layer(s: &Session, id: NodeId) -> Layer {
    s.layer_document()
        .unwrap()
        .layers
        .layer(LayerId(id.0))
        .unwrap()
        .clone()
}

fn linked_maps(digest: u8, albedo: u8) -> SurfaceMaps<SourceDescriptor> {
    SurfaceMaps {
        albedo: Some(photo(albedo)),
        height: Some(SourceDescriptor {
            interpretation: InputInterpretation::LinearHeight,
            ..photo(3)
        }),
        provenance: Some(Box::new(SurfaceProvenance {
            flattened_from: None,
            path: "/library/Brick.texelith.json".into(),
            relative_path: Some("../library/Brick.texelith.json".into()),
            digest: [digest; 32],
        })),
        ..Default::default()
    }
}

#[test]
fn baked_set_provenance_is_compiled_out_and_survives_validation() {
    let mut linked = session(InputInterpretation::SrgbPhoto);
    let id = import_set(&mut linked, ImportToken(1), linked_maps(1, 2));
    let mut plain = session(InputInterpretation::SrgbPhoto);
    let unlinked = SurfaceMaps {
        provenance: None,
        ..linked_maps(1, 2)
    };
    import_set(&mut plain, ImportToken(1), unlinked);
    // No evaluation effect: the compiled graphs are identical.
    assert_eq!(graph(&linked), graph(&plain));
    let provenance = imported_layer(&linked, id).provenance().cloned().unwrap();
    assert_eq!(provenance.digest, [1; 32]);

    let g = graph(&linked);
    let schema1 = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 1,
        kind: texelith_core::DocumentKind::Material,
        export: BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&g, &[])
            .unwrap(),
        view: linked.view_state().clone().into(),
        graph: g.clone().into(),
        layers: LayerDoc::default(),
        model: None,
        assets: [
            (1, photo(1)),
            (2, photo(2)),
            (
                3,
                SourceDescriptor {
                    interpretation: InputInterpretation::LinearHeight,
                    ..photo(3)
                },
            ),
        ]
        .into_iter()
        .map(|(id, s)| AssetRef {
            id,
            relative_path: format!("{id}.png"),
            decoded_hash: s.content_hash,
            interpretation: s.interpretation,
        })
        .collect(),
    };
    // The saved schema-2 document carries provenance on the imported set.
    let mut saved = validate_project(schema1).unwrap().into_document();
    for layer in &mut saved.layers.layers {
        if let LayerKind::Material {
            source: SurfaceSource::Imported(maps),
            ..
        } = &mut layer.kind
        {
            maps.provenance = Some(Box::new(provenance.clone()));
        }
    }
    let json = serde_json::to_value(&saved).unwrap();
    let reopened = validate_project(serde_json::from_value(json).unwrap()).unwrap();
    assert_eq!(reopened.graph(), &g);
    let kept: Vec<_> = reopened
        .document()
        .layers
        .layers
        .iter()
        .filter_map(Layer::provenance)
        .collect();
    assert_eq!(kept, [&provenance]);

    let mut flattened = saved.clone();
    let coverage_id = NodeId(g.material_nodes().iter().map(|n| n.id.0).max().unwrap() + 1);
    let LayerKind::Material {
        source: SurfaceSource::Imported(maps),
        height_blend,
    } = &mut flattened.layers.layers[0].kind
    else {
        unreachable!()
    };
    height_blend.enabled = false;
    maps.coverage = Some(ImageSource {
        node: coverage_id,
        source: maps.height.as_ref().unwrap().source.clone(),
    });
    maps.provenance = Some(Box::new(SurfaceProvenance {
        flattened_from: Some("Group 1".into()),
        path: String::new(),
        relative_path: None,
        digest: [0; 32],
    }));
    let bytes = serde_json::to_vec(&flattened).unwrap();
    let restored = validate_project(serde_json::from_slice(&bytes).unwrap()).unwrap();
    assert_eq!(restored.document(), &flattened);

    // A provenance path that is not a portable relative path is refused.
    for layer in &mut saved.layers.layers {
        if let LayerKind::Material {
            source: SurfaceSource::Imported(maps),
            ..
        } = &mut layer.kind
        {
            maps.provenance.as_mut().unwrap().relative_path = Some("C:\\x.json".into());
        }
    }
    assert_eq!(
        validate_project(saved).unwrap_err(),
        CoreError::InvalidMaterial("invalid surface provenance")
    );
}

#[test]
fn update_material_set_replaces_maps_and_provenance_in_one_undo_step() {
    let mut s = session(InputInterpretation::SrgbPhoto);
    let id = import_set(&mut s, ImportToken(1), linked_maps(1, 2));
    let before = imported_layer(&s, id);
    let history = s.history().undo_entries;
    let mut next = linked_maps(9, 4);
    next.roughness = Some(SourceDescriptor {
        interpretation: InputInterpretation::LinearHeight,
        ..photo(5)
    });
    let files = next
        .try_map(|p, _| Ok::<_, ()>(OpaqueLocator(format!("{p:?}.png"))))
        .unwrap();
    assert_eq!(
        files.provenance, next.provenance,
        "provenance travels with the files"
    );
    s.dispatch(CommandRequest::UpdateMaterialSet {
        node: id,
        token: ImportToken(2),
        files: Box::new(files),
    })
    .unwrap();
    // A completion with other channels than requested is stale.
    assert!(matches!(
        s.complete_material_set_import(ImportToken(2), linked_maps(9, 4)),
        Err(CommandError::StaleImport(_))
    ));
    s.complete_material_set_import(ImportToken(2), next.clone())
        .unwrap();
    assert_eq!(s.history().undo_entries, history + 1);
    let after = imported_layer(&s, id);
    assert_eq!(after.provenance().unwrap().digest, [9; 32]);
    let images = |layer: &Layer| match &layer.kind {
        LayerKind::Material {
            source: SurfaceSource::Imported(maps),
            ..
        } => maps.as_ref().clone(),
        _ => panic!("imported set"),
    };
    let (old, new) = (images(&before), images(&after));
    // Channels kept their node IDs; the new one got a fresh ID.
    assert_eq!(
        old.albedo.as_ref().unwrap().node,
        new.albedo.as_ref().unwrap().node
    );
    assert_eq!(new.albedo.as_ref().unwrap().source, photo(4));
    assert!(old.roughness.is_none() && new.roughness.is_some());
    assert_eq!(s.view_state().selected_layer, Some(id));
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(imported_layer(&s, id), before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(imported_layer(&s, id), after);
    // Only imported sets can be updated.
    s.dispatch(CommandRequest::AddMaterialSolid {
        values: Default::default(),
    })
    .unwrap();
    let solid = s.view_state().selected_layer.unwrap();
    assert!(
        s.dispatch(CommandRequest::UpdateMaterialSet {
            node: solid,
            token: ImportToken(3),
            files: Box::new(SurfaceMaps {
                albedo: Some(OpaqueLocator("a.png".into())),
                ..Default::default()
            }),
        })
        .is_err()
    );
}
