use texelith_core::*;

fn photo(hash: u8) -> SourceDescriptor {
    SourceDescriptor {
        content_hash: [hash; 32],
        interpretation: InputInterpretation::SrgbPhoto,
        extent: Extent::new(24, 32).unwrap(),
    }
}

fn session() -> Session {
    Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: demo_material_from_source(photo(1)).unwrap(),
    })
}

fn graph(s: &Session) -> Graph {
    s.snapshot().unwrap().graph
}

fn edit(s: &mut Session, request: CommandRequest) -> Graph {
    s.dispatch(request).unwrap();
    let g = graph(s);
    let mut seen = std::collections::HashSet::new();
    for n in g.topological_material_nodes() {
        assert!(n.inputs.iter().all(|e| seen.contains(&e.source.node)));
        assert!(seen.insert(n.id));
    }
    assert_eq!(seen.len(), g.material_nodes().len());
    g
}

fn add_layer(s: &mut Session, material: bool) -> NodeId {
    let token = ImportToken(2);
    let source = OpaqueLocator("layer.png".into());
    if material {
        s.dispatch(CommandRequest::AddMaterialLayer { token, source })
            .unwrap();
        s.complete_layer_material_import(token, photo(2)).unwrap();
    } else {
        s.dispatch(CommandRequest::AddDecalLayer { token, source })
            .unwrap();
        s.complete_decal_import(token, photo(2)).unwrap();
    }
    s.view_state().selected_layer.unwrap()
}

fn input(g: &Graph, id: NodeId, port: InputPort) -> OutputRef {
    g.material_node(id)
        .unwrap()
        .inputs
        .iter()
        .find(|e| e.port == port)
        .unwrap()
        .source
}

fn mask(g: &Graph, layer: NodeId) -> NodeId {
    input(g, layer, InputPort::Mask).node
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

fn plan(g: &Graph) -> ExportPlan {
    BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(g, &[])
        .unwrap()
}

#[test]
fn both_layer_kinds_own_the_entire_mask_in_history() {
    for material in [true, false] {
        let mut s = session();
        let node = add_layer(&mut s, material);
        let unmasked = graph(&s);
        let history = s.history().undo_entries;
        let masked = edit(&mut s, CommandRequest::AddMask { node });
        assert_eq!(s.history().undo_entries, history + 1);
        assert_eq!(
            masked.material_nodes().len(),
            unmasked.material_nodes().len() + 3
        );
        assert_eq!(material_options(&masked), material_options(&unmasked));
        let id = mask(&masked, node);
        assert_eq!(
            masked.material_node(id).unwrap().params,
            MaterialNodeParams::SmartMask {
                source: MaskSource::Cavities,
                detail: 0.25,
                invert: false,
                low: 0.2,
                high: 0.6,
                breakup: 0.0,
                noise_scale: 8,
                seed: 1,
            }
        );
        assert!(s.dispatch(CommandRequest::AddMask { node }).is_err());
        assert_eq!(edit(&mut s, CommandRequest::Undo), unmasked);
        assert_eq!(edit(&mut s, CommandRequest::Redo), masked);
        assert_eq!(edit(&mut s, CommandRequest::RemoveMask { node }), unmasked);
        assert_eq!(edit(&mut s, CommandRequest::Undo), masked);
        assert_eq!(edit(&mut s, CommandRequest::Redo), unmasked);
        edit(&mut s, CommandRequest::Undo);
        let no_layer = edit(&mut s, CommandRequest::RemoveLayer { node });
        assert_eq!(no_layer, graph(&session()));
        assert_eq!(edit(&mut s, CommandRequest::Undo), masked);
    }
}

fn branch_height(g: &Graph, id: NodeId) -> Option<OutputRef> {
    let mask = g.material_node(id).unwrap();
    let MaterialNodeParams::SmartMask { source, .. } = mask.params else {
        panic!("expected mask")
    };
    if source == MaskSource::Noise {
        assert!(mask.inputs.is_empty());
        return None;
    }
    let parent = mask.inputs[0].source;
    match source {
        MaskSource::Edges | MaskSource::Cavities => {
            assert_eq!(
                parent.port,
                if source == MaskSource::Edges {
                    OutputPort::Edge
                } else {
                    OutputPort::Cavity
                }
            );
            let normal = input(g, parent.node, InputPort::Normal);
            Some(input(g, normal.node, InputPort::Height))
        }
        MaskSource::AmbientOcclusion => {
            assert_eq!(parent.port, OutputPort::Ao);
            Some(input(g, parent.node, InputPort::Height))
        }
        MaskSource::Height => Some(parent),
        MaskSource::Noise => unreachable!(),
    }
}

#[test]
fn source_changes_replace_only_the_derivation_in_one_undo_step() {
    let mut s = session();
    let node = add_layer(&mut s, true);
    let unmasked_count = graph(&s).material_nodes().len();
    let masked = edit(&mut s, CommandRequest::AddMask { node });
    let id = mask(&masked, node);
    edit(
        &mut s,
        set(id, ParameterId::MaskSeed, ParameterValue::UInt(51), None),
    );
    for (source, count) in [
        (MaskSource::AmbientOcclusion, 2),
        (MaskSource::Noise, 1),
        (MaskSource::Height, 1),
        (MaskSource::Edges, 3),
        (MaskSource::Cavities, 3),
    ] {
        let before = graph(&s);
        let history = s.history().undo_entries;
        let after = edit(&mut s, CommandRequest::SetMaskSource { node, source });
        assert_eq!(s.history().undo_entries, history + 1);
        assert_eq!(mask(&after, node), id);
        assert_eq!(after.material_nodes().len(), unmasked_count + count);
        assert!(
            matches!(after.material_node(id).unwrap().params, MaterialNodeParams::SmartMask { seed: 51, source: s, .. } if s == source)
        );
        let levels = if source == MaskSource::AmbientOcclusion {
            [0.72, 0.97]
        } else {
            [0.2, 0.6]
        };
        let params = &after.material_node(id).unwrap().params;
        assert_eq!(
            params.parameter(ParameterId::MaskLow),
            Ok(ParameterValue::Float(levels[0]))
        );
        assert_eq!(
            params.parameter(ParameterId::MaskHigh),
            Ok(ParameterValue::Float(levels[1]))
        );
        assert_eq!(
            branch_height(&after, id),
            (source != MaskSource::Noise).then(|| input(&after, node, InputPort::Height))
        );
        assert_eq!(edit(&mut s, CommandRequest::Undo), before);
        assert_eq!(edit(&mut s, CommandRequest::Redo), after);
    }
    edit(
        &mut s,
        set(id, ParameterId::MaskLow, ParameterValue::Float(0.3), None),
    );
    let changed = edit(
        &mut s,
        CommandRequest::SetMaskSource {
            node,
            source: MaskSource::AmbientOcclusion,
        },
    );
    assert_eq!(
        changed
            .material_node(id)
            .unwrap()
            .params
            .parameter(ParameterId::MaskLow),
        Ok(ParameterValue::Float(0.3))
    );
}

#[test]
fn parameter_limits_and_grouped_thresholds_survive_replay_across_the_old_interval() {
    use ParameterId::*;
    use ParameterValue::{Float, UInt};
    let mut s = session();
    let node = add_layer(&mut s, false);
    let initial = edit(&mut s, CommandRequest::AddMask { node });
    let id = mask(&initial, node);
    let history = s.history().undo_entries;
    for (p, v) in [
        (MaskDetail, Float(-0.01)),
        (MaskDetail, Float(1.01)),
        (MaskDetail, Float(f32::NAN)),
        (MaskLow, Float(-0.01)),
        (MaskLow, Float(0.6)),
        (MaskHigh, Float(0.2)),
        (MaskHigh, Float(1.01)),
        (MaskBreakup, Float(f32::NAN)),
        (MaskBreakup, Float(1.1)),
        (MaskNoiseScale, UInt(0)),
        (MaskNoiseScale, UInt(65)),
    ] {
        assert!(s.dispatch(set(id, p, v, None)).is_err());
    }
    assert_eq!(graph(&s), initial);
    let gesture = GestureId(5);
    edit(
        &mut s,
        CommandRequest::BeginGesture {
            gesture,
            address: ParameterAddress {
                node: id,
                parameter: MaskHigh,
            },
        },
    );
    edit(&mut s, set(id, MaskHigh, Float(1.0), Some(gesture)));
    edit(&mut s, set(id, MaskLow, Float(0.8), Some(gesture)));
    let changed = edit(&mut s, CommandRequest::CommitGesture { gesture });
    assert_eq!(s.history().undo_entries, history + 1);
    assert_eq!(edit(&mut s, CommandRequest::Undo), initial);
    assert_eq!(edit(&mut s, CommandRequest::Redo), changed);
    for (p, v) in [
        (MaskBreakup, Float(1.0)),
        (MaskNoiseScale, UInt(64)),
        (MaskSeed, UInt(u32::MAX)),
        (Invert, ParameterValue::Bool(true)),
    ] {
        edit(&mut s, set(id, p, v, None));
    }
}

#[test]
fn moving_the_masked_layer_rebinds_each_height_source_and_preserves_base_derivations() {
    for source in [
        MaskSource::Cavities,
        MaskSource::AmbientOcclusion,
        MaskSource::Height,
    ] {
        let mut s = session();
        let base = graph(&s);
        let normal = base.material_outputs().unwrap()[&MapKind::Normal];
        let height = base.material_outputs().unwrap()[&MapKind::Height];
        let node = add_layer(&mut s, true);
        let masked = edit(&mut s, CommandRequest::AddMask { node });
        let id = mask(&masked, node);
        edit(&mut s, CommandRequest::SetMaskSource { node, source });
        edit(&mut s, CommandRequest::AddPaintLayer {});
        let paint = s.view_state().selected_layer.unwrap();
        assert!(s.dispatch(CommandRequest::AddMask { node: paint }).is_err());
        for (index, below, top) in [
            (
                1,
                OutputRef {
                    node: paint,
                    port: OutputPort::Height,
                },
                node,
            ),
            (0, height, paint),
        ] {
            let moved = edit(&mut s, CommandRequest::MoveLayer { node, index });
            assert_eq!(input(&moved, node, InputPort::Height), below);
            assert_eq!(branch_height(&moved, id), Some(below));
            assert_eq!(input(&moved, normal.node, InputPort::Height).node, top);
            for enabled in [false, true] {
                let configured = edit(
                    &mut s,
                    CommandRequest::ConfigureMaterial {
                        seamless: enabled,
                        painted_mask: enabled,
                    },
                );
                assert_eq!(
                    branch_height(&configured, id),
                    Some(input(&configured, node, InputPort::Height))
                );
                assert_eq!(input(&configured, normal.node, InputPort::Height).node, top);
            }
        }
        edit(&mut s, CommandRequest::MoveLayer { node, index: 1 });
        let removed = edit(&mut s, CommandRequest::RemoveLayer { node: paint });
        assert_eq!(branch_height(&removed, id), Some(height));
    }
}

#[test]
fn heightless_decal_accepts_only_noise() {
    let mut dto = MaterialGraphDto::from(graph(&session()));
    dto.outputs.remove(&MapKind::Height);
    let mut s = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: Graph::try_from(dto).unwrap(),
    });
    let node = add_layer(&mut s, false);
    let noise = edit(&mut s, CommandRequest::AddMask { node });
    assert_eq!(branch_height(&noise, mask(&noise, node)), None);
    assert_eq!(
        noise
            .material_output_extent(input(&noise, node, InputPort::Mask))
            .unwrap(),
        photo(1).extent
    );
    let history = s.history();
    for source in [
        MaskSource::Edges,
        MaskSource::Cavities,
        MaskSource::AmbientOcclusion,
        MaskSource::Height,
    ] {
        assert!(
            s.dispatch(CommandRequest::SetMaskSource { node, source })
                .is_err()
        );
        assert_eq!(graph(&s), noise);
        assert_eq!(s.history(), history);
    }
}

fn key(g: &Graph, output: OutputRef) -> CacheKey {
    let node = g.material_node(output.node).unwrap();
    let inputs: Vec<_> = node.inputs.iter().map(|e| key(g, e.source)).collect();
    let extent = g.material_output_extent(output).unwrap();
    material_node_cache_key(
        node,
        output.port,
        &inputs,
        extent,
        extent,
        CacheRevisions::CURRENT,
    )
    .unwrap()
}

#[test]
fn legacy_masks_default_detail_and_restore_the_private_settings() {
    let mut s = session();
    let node = add_layer(&mut s, true);
    let initial = edit(&mut s, CommandRequest::AddMask { node });
    let mask = mask(&initial, node);
    let curve = input(&initial, mask, InputPort::Mask).node;
    let normal = input(&initial, curve, InputPort::Normal).node;
    let mut dto = MaterialGraphDto::from(initial.clone());
    for node in &mut dto.graph {
        match &mut node.params {
            MaterialNodeParams::NormalFromHeight { scale_weights, .. } if node.id == normal => {
                *scale_weights = vec![0.0, 0.0, 1.0];
            }
            MaterialNodeParams::Curvature {
                edge_scale,
                cavity_scale,
                ..
            } if node.id == curve => {
                *edge_scale = 1.0;
                *cavity_scale = 1.0;
            }
            _ => {}
        }
    }
    let mut json = serde_json::to_value(dto).unwrap();
    let params = json["graph"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find_map(|node| node["params"].get_mut("SmartMask"))
        .unwrap();
    assert_eq!(
        params.as_object_mut().unwrap().remove("detail").unwrap(),
        0.25
    );
    let decoded: MaterialGraphDto = serde_json::from_value(json).unwrap();
    assert_eq!(Graph::try_from(decoded).unwrap(), initial);
}

#[test]
fn detail_gesture_updates_private_derivations_and_cache_keys_in_one_undo_step() {
    use ParameterId::MaskDetail;
    use ParameterValue::Float;
    let mut s = session();
    let node = add_layer(&mut s, true);
    edit(&mut s, CommandRequest::AddMask { node });
    for source in [
        MaskSource::Cavities,
        MaskSource::Edges,
        MaskSource::AmbientOcclusion,
        MaskSource::Height,
    ] {
        let before = edit(&mut s, CommandRequest::SetMaskSource { node, source });
        let output = input(&before, node, InputPort::Mask);
        let parent = before.material_node(output.node).unwrap().inputs[0].source;
        let derived_scale = match source {
            MaskSource::Cavities => Some(ParameterId::CavityScale),
            MaskSource::Edges => Some(ParameterId::EdgeScale),
            MaskSource::AmbientOcclusion => Some(ParameterId::RadiusSourcePx),
            _ => None,
        };
        if let Some(parameter) = derived_scale {
            assert!(
                s.dispatch(set(parent.node, parameter, Float(2.0), None))
                    .is_err()
            );
        }
        let history = s.history().undo_entries;
        let gesture = GestureId(6);
        edit(
            &mut s,
            CommandRequest::BeginGesture {
                gesture,
                address: ParameterAddress {
                    node: output.node,
                    parameter: MaskDetail,
                },
            },
        );
        for value in [0.0, 0.75, 1.0] {
            edit(
                &mut s,
                set(output.node, MaskDetail, Float(value), Some(gesture)),
            );
        }
        let after = edit(&mut s, CommandRequest::CommitGesture { gesture });
        assert_eq!(s.history().undo_entries, history + 1);
        assert_ne!(key(&before, output), key(&after, output));
        assert_eq!(
            key(&before, parent) == key(&after, parent),
            source == MaskSource::Height
        );
        assert_eq!(material_options(&before), material_options(&after));
        assert_eq!(edit(&mut s, CommandRequest::Undo), before);
        assert_eq!(edit(&mut s, CommandRequest::Redo), after);
        assert_eq!(edit(&mut s, CommandRequest::Undo), before);
    }
}

#[test]
fn changing_the_stack_height_invalidates_only_height_based_mask_keys() {
    let mut s = session();
    let base_height = graph(&s).material_outputs().unwrap()[&MapKind::Height];
    let bands = input(&graph(&s), base_height.node, InputPort::Height).node;
    let node = add_layer(&mut s, true);
    let masked = edit(&mut s, CommandRequest::AddMask { node });
    let reference = input(&masked, node, InputPort::Mask);
    for source in [
        MaskSource::Edges,
        MaskSource::Cavities,
        MaskSource::AmbientOcclusion,
        MaskSource::Height,
        MaskSource::Noise,
    ] {
        let before = edit(&mut s, CommandRequest::SetMaskSource { node, source });
        let after = edit(
            &mut s,
            set(
                bands,
                ParameterId::CoarseWeight,
                ParameterValue::Float(0.5),
                None,
            ),
        );
        assert_eq!(
            key(&before, reference) == key(&after, reference),
            source == MaskSource::Noise
        );
        assert_eq!(edit(&mut s, CommandRequest::Undo), before);
    }
}

#[test]
fn contributing_channel_keys_include_mask_parameters_and_restore_exactly() {
    for material in [true, false] {
        let mut s = session();
        let node = add_layer(&mut s, material);
        if !material {
            for p in [
                ParameterId::DecalRoughnessEnabled,
                ParameterId::DecalHeightEnabled,
                ParameterId::DecalMetallicEnabled,
            ] {
                edit(&mut s, set(node, p, ParameterValue::Bool(true), None));
            }
        }
        let keys = |g: &Graph| {
            [
                OutputPort::Albedo,
                OutputPort::Height,
                OutputPort::Roughness,
                OutputPort::Metallic,
            ]
            .map(|port| key(g, OutputRef { node, port }))
        };
        let original = keys(&graph(&s));
        let masked = edit(&mut s, CommandRequest::AddMask { node });
        let changed = edit(
            &mut s,
            set(
                mask(&masked, node),
                ParameterId::MaskBreakup,
                ParameterValue::Float(0.4),
                None,
            ),
        );
        assert!(keys(&masked).iter().zip(original).all(|(a, b)| *a != b));
        assert!(
            keys(&masked)
                .iter()
                .zip(keys(&changed))
                .all(|(a, b)| *a != b)
        );
        assert_eq!(
            keys(&edit(&mut s, CommandRequest::RemoveMask { node })),
            original
        );
    }
}

#[test]
fn project_roundtrip_exports_the_layer_and_rejects_private_outputs() {
    for material in [true, false] {
        let mut s = session();
        let node = add_layer(&mut s, material);
        let g = edit(&mut s, CommandRequest::AddMask { node });
        let file = ProjectFile {
            format: "texelith.project".into(),
            schema_version: 1,
            export: plan(&g),
            assets: [1u8, 2]
                .map(|id| AssetRef {
                    id: u64::from(id),
                    relative_path: format!("{id}.png"),
                    decoded_hash: photo(id).content_hash,
                    interpretation: InputInterpretation::SrgbPhoto,
                })
                .to_vec(),
            graph: g.clone().into(),
            layers: LayerDoc::default(),
            view: s.view_state().clone().into(),
        };
        let json = serde_json::to_string(&file).unwrap();
        assert!(!json.contains("pixels") && !json.contains("rgba8"));
        let mut reopened = Session::new();
        let token = ProjectOpenToken(1);
        reopened.begin_project_open(token).unwrap();
        reopened
            .complete_project_open(
                token,
                validate_project(serde_json::from_str(&json).unwrap()).unwrap(),
            )
            .unwrap();
        assert_eq!(graph(&reopened), g);
        assert!(matches!(
            reopened
                .dispatch(CommandRequest::RequestExport {})
                .unwrap()
                .effects
                .as_slice(),
            [Effect::Export { .. }]
        ));

        let mask = input(&g, node, InputPort::Mask);
        let curvature = g.material_node(mask.node).unwrap().inputs[0].source;
        let normal = input(&g, curvature.node, InputPort::Normal);
        for private in [mask, curvature, normal] {
            let mut dto = MaterialGraphDto::from(g.clone());
            dto.outputs.insert(private.port.map_kind(), private);
            assert!(Graph::try_from(dto).is_err());
            let mut export = file.export.clone();
            let channel = export
                .outputs
                .iter_mut()
                .flat_map(|o| &mut o.channels)
                .find(|c| {
                    matches!(
                        c.source,
                        ChannelSource::Map(
                            OutputRef {
                                port: OutputPort::Roughness,
                                ..
                            },
                            _
                        )
                    )
                })
                .unwrap();
            channel.source = ChannelSource::Map(private, Component::R);
            assert_eq!(
                validate_export_for_graph(&export, &g),
                Err(CoreError::InvalidMaterial(
                    "cannot export private material layer nodes"
                ))
            );
        }
        let mut shared = MaterialGraphDto::from(g);
        let surface = shared
            .graph
            .iter_mut()
            .find(|n| matches!(n.params, MaterialNodeParams::Roughness { .. }))
            .unwrap();
        surface.inputs.push(InputEdge {
            port: InputPort::Mask,
            source: mask,
        });
        assert!(Graph::try_from(shared).is_err());
    }
}

#[test]
fn arbitrary_dtos_cannot_share_private_branches_or_bypass_the_height_entering_the_layer() {
    let mut s = session();
    edit(&mut s, CommandRequest::AddPaintLayer {});
    let node = add_layer(&mut s, true);
    let g = edit(&mut s, CommandRequest::AddMask { node });
    let mask = input(&g, node, InputPort::Mask);
    let curvature = g.material_node(mask.node).unwrap().inputs[0].source;
    let normal = input(&g, curvature.node, InputPort::Normal);
    let dto = MaterialGraphDto::from(g);
    let mut shared = dto.clone();
    shared.graph.push(MaterialNode {
        id: NodeId(240),
        params: shared
            .graph
            .iter()
            .find(|n| n.id == curvature.node)
            .unwrap()
            .params
            .clone(),
        inputs: vec![InputEdge {
            port: InputPort::Normal,
            source: normal,
        }],
    });
    assert!(Graph::try_from(shared).is_err());
    let mut orphan = dto.clone();
    orphan
        .graph
        .iter_mut()
        .find(|n| n.id == node)
        .unwrap()
        .inputs
        .pop();
    assert!(Graph::try_from(orphan).is_err());
    let mut wrong_height = dto.clone();
    let base_height = graph(&session()).material_outputs().unwrap()[&MapKind::Height];
    wrong_height
        .graph
        .iter_mut()
        .find(|n| n.id == normal.node)
        .unwrap()
        .inputs[0]
        .source = base_height;
    assert!(Graph::try_from(wrong_height).is_err());
    let mut cycle = dto;
    cycle
        .graph
        .iter_mut()
        .find(|n| n.id == normal.node)
        .unwrap()
        .inputs[0]
        .source = OutputRef {
        node,
        port: OutputPort::Height,
    };
    assert!(matches!(Graph::try_from(cycle), Err(CoreError::Cycle(_))));
}
