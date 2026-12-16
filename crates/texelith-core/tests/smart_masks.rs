use texelith_core::*;

#[path = "test_support/mod.rs"]
mod test_support;

fn photo(hash: u8) -> SourceDescriptor {
    test_support::source(hash, 24, 32, InputInterpretation::SrgbPhoto)
}

#[test]
fn duplicate_group_remaps_internal_mask_targets_and_keeps_external_targets() {
    let mut s = session();
    let external = add_layer(&mut s, true);
    let lower = add_layer(&mut s, true);
    let upper = add_layer(&mut s, true);
    for (index, target) in [lower, external].into_iter().enumerate() {
        edit(
            &mut s,
            CommandRequest::EditMaskItem {
                node: upper,
                edit: MaskItemEdit::Add {
                    id: index as u64 + 1,
                    index,
                    kind: MaskItemKind::Component {
                        source: MaskComponent::Layer {
                            layer: LayerId(target.0),
                            channel: LayerMaskChannel::Coverage,
                            adjustments: Default::default(),
                        },
                        op: MaskOp::Normal,
                        opacity: 1.0,
                    },
                },
            },
        );
    }
    edit(
        &mut s,
        CommandRequest::GroupLayers {
            nodes: vec![lower, upper],
        },
    );
    let group = s.layer_document().unwrap().layers.layers[1].id;
    let undo = s.history().undo_entries;
    s.dispatch(CommandRequest::RenameLayer {
        node: group.node(),
        name: "Stone".into(),
    })
    .unwrap();
    let before = s.layer_document().unwrap().layers.clone();
    assert_eq!(s.history().undo_entries, undo + 1);

    edit(
        &mut s,
        CommandRequest::DuplicateLayer { node: group.node() },
    );
    let doc = &s.layer_document().unwrap().layers;
    let copy = &doc.layers[2];
    assert_ne!(copy.id, group);
    assert_eq!(copy.name.as_deref(), Some("Stone"));
    let LayerKind::Group { children } = &copy.kind else {
        panic!("duplicated group expected")
    };
    assert_ne!(children[0].id.node(), lower);
    assert_ne!(children[1].id.node(), upper);
    let copied_mask = children[1].mask.as_ref().unwrap();
    assert_eq!(
        copied_mask.items[0].kind.layer_target(),
        Some(children[0].id)
    );
    assert_eq!(
        copied_mask.items[1].kind.layer_target(),
        Some(LayerId(external.0))
    );
    let round_trip: LayerDoc = serde_json::from_slice(&serde_json::to_vec(doc).unwrap()).unwrap();
    assert_eq!(&round_trip, doc);
    assert_eq!(s.history().undo_entries, undo + 2);

    edit(&mut s, CommandRequest::Undo);
    assert_eq!(s.layer_document().unwrap().layers, before);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(s.layer_document().unwrap().layers.layers[1].name, None);
}

#[test]
fn linked_mask_sources_round_trip_and_follow_structural_edits() {
    let mut s = session();
    let lower = add_layer(&mut s, true);
    let upper = add_layer(&mut s, false);
    let add = |node, id, index, source| CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Add {
            id,
            index,
            kind: MaskItemKind::Component {
                source,
                op: MaskOp::Normal,
                opacity: 1.0,
            },
        },
    };
    let target = |n: NodeId| MaskComponent::Layer {
        layer: LayerId(n.0),
        channel: LayerMaskChannel::Coverage,
        adjustments: Default::default(),
    };
    assert!(s.dispatch(add(upper, 1, 0, target(upper))).is_err());
    assert!(s.dispatch(add(lower, 1, 0, target(upper))).is_err());
    let image = MaskComponent::TextureMap {
        image: ImageSource {
            node: NodeId(0),
            source: photo(3),
        },
        channel: MaskChannel::Red,
        tiling: 2,
        offset: [-0.25, 0.5],
        library: false,
        adjustments: Default::default(),
    };
    edit(&mut s, add(upper, 1, 0, image));
    let valid = edit(&mut s, add(upper, 2, 1, target(lower)));
    let mask = input(&valid, upper, InputPort::Mask);
    assert_eq!(
        input(&valid, mask.node, InputPort::Mask),
        OutputRef {
            node: lower,
            port: OutputPort::BlendMask
        }
    );
    let doc = s.layer_document().unwrap();
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: texelith_core::DocumentKind::Material,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        view: s.view_state().clone().into(),
        export: plan(&valid),
        assets: (1..=3)
            .map(|n| AssetRef {
                id: u64::from(n),
                relative_path: format!("{n}.png"),
                decoded_hash: photo(n).content_hash,
                interpretation: photo(n).interpretation,
            })
            .collect(),
    };
    let json = serde_json::to_vec(&file).unwrap();
    assert_eq!(
        validate_project(serde_json::from_slice(&json).unwrap())
            .unwrap()
            .graph(),
        &valid
    );
    // A reopened project has no undo history to reserve the missing target.
    let mut dangling = file;
    let stack = dangling.layers.layers[1].mask.as_mut().unwrap();
    let MaskItemKind::Component {
        source: MaskComponent::Layer { layer, .. },
        ..
    } = &mut stack.items[1].kind
    else {
        panic!("expected a layer reference");
    };
    *layer = LayerId(10_000);
    let mut reopened = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: validate_project(dangling).unwrap().graph().clone(),
    });
    assert!(add_layer(&mut reopened, true).0 > 10_000);
    let moved = edit(
        &mut s,
        CommandRequest::MoveLayer {
            node: lower,
            index: 1,
        },
    );
    assert!(matches!(
        moved.material_node(mask.node).unwrap().params,
        MaterialNodeParams::MaskStage {
            kernel: MaskKernel::Generate(MaskComponent::TextureMap { .. }),
            ..
        }
    ));
    assert_eq!(edit(&mut s, CommandRequest::Undo), valid);
    let deleted = edit(&mut s, CommandRequest::RemoveLayer { node: lower });
    assert!(matches!(
        deleted.material_node(mask.node).unwrap().params,
        MaterialNodeParams::MaskStage {
            kernel: MaskKernel::Generate(MaskComponent::TextureMap { .. }),
            ..
        }
    ));
    assert_eq!(edit(&mut s, CommandRequest::Undo), valid);
    edit(&mut s, CommandRequest::GroupLayers { nodes: vec![upper] });
    let group = s.view_state().selected_layer.unwrap();
    assert!(s.dispatch(add(upper, 3, 2, target(group))).is_err());
    assert!(s.dispatch(add(group, 1, 0, target(upper))).is_err());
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

#[test]
fn ordered_items_roundtrip_history_and_node_counts() {
    use MaskItemEdit as E;
    use MaskItemKind::{Component, Modifier};
    let mut s = session();
    let node = add_layer(&mut s, true);
    let baseline = graph(&s).material_nodes().len();
    edit(&mut s, CommandRequest::AddMask { node });
    let fused = edit(
        &mut s,
        CommandRequest::SetMaskSource {
            node,
            source: MaskSource::Height,
        },
    );
    let output = input(&fused, node, InputPort::Mask);
    let request = |edit| CommandRequest::EditMaskItem { node, edit };
    let solid = |value| Component {
        source: MaskComponent::Solid { value },
        op: MaskOp::Add,
        opacity: 0.5,
    };
    let three = edit(
        &mut s,
        request(E::Add {
            id: 9,
            index: 2,
            kind: solid(0.4),
        }),
    );
    let four = edit(
        &mut s,
        request(E::Add {
            id: 10,
            index: 3,
            kind: Modifier(MaskModifier::Invert),
        }),
    );
    // Height, Levels, Solid, Add, Invert. Invert takes the stable output ID.
    assert_eq!(four.material_nodes().len() - baseline, 5);
    assert_eq!(fused.material_nodes().len() - baseline, 1);
    let doc = s.layer_document().unwrap().layers.clone();
    assert_eq!(
        serde_json::from_slice::<LayerDoc>(&serde_json::to_vec(&doc).unwrap()).unwrap(),
        doc
    );
    assert_eq!(decompile(&four.clone().into()).unwrap().1, doc);
    assert_eq!(input(&four, node, InputPort::Mask), output);
    let moved = edit(&mut s, request(E::Move { id: 10, index: 1 }));
    assert_ne!(key(&moved, output), key(&four, output));
    assert_eq!(edit(&mut s, CommandRequest::Undo), four);
    assert_eq!(edit(&mut s, CommandRequest::Redo), moved);
    edit(&mut s, CommandRequest::Undo);
    edit(&mut s, request(E::Remove { id: 10 }));
    assert_eq!(graph(&s), three);
    assert_eq!(edit(&mut s, CommandRequest::Undo), four);
    assert_eq!(edit(&mut s, CommandRequest::Redo), three);
    let disabled = edit(
        &mut s,
        request(E::Enable {
            id: 9,
            enabled: false,
        }),
    );
    assert_eq!(
        disabled.material_nodes().len(),
        fused.material_nodes().len()
    );
    assert_eq!(key(&disabled, output), key(&fused, output));
    assert_eq!(edit(&mut s, CommandRequest::Undo), three);
    assert_eq!(edit(&mut s, CommandRequest::Redo), disabled);
    edit(&mut s, CommandRequest::Undo);
    let history = s.history().undo_entries;
    let token = GestureId(55);
    edit(
        &mut s,
        request(E::BeginGesture {
            id: 9,
            gesture: token,
        }),
    );
    for value in [0.7, 0.2, 0.9] {
        edit(
            &mut s,
            request(E::Set {
                id: 9,
                kind: solid(value),
                gesture: Some(token),
            }),
        );
        assert_eq!(s.history().undo_entries, history);
    }
    let changed = edit(&mut s, CommandRequest::CommitGesture { gesture: token });
    assert_eq!(s.history().undo_entries, history + 1);
    assert_eq!(edit(&mut s, CommandRequest::Undo), three);
    assert_eq!(edit(&mut s, CommandRequest::Redo), changed);
}

#[test]
fn weathering_mask_items_roundtrip_and_identity_remap_skips_a_pass() {
    let mut s = session();
    let lower = add_layer(&mut s, true);
    let node = add_layer(&mut s, true);
    let component = |source, op| MaskItemKind::Component {
        source,
        op,
        opacity: 1.0,
    };
    let request = |index, kind| CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Add {
            id: index as u64 + 1,
            index,
            kind,
        },
    };
    edit(
        &mut s,
        request(
            0,
            component(
                MaskComponent::PositionGradient {
                    angle: 33.0,
                    offset: -0.1,
                    softness: 0.9,
                    mirror: true,
                },
                MaskOp::Normal,
            ),
        ),
    );
    let direction = edit(
        &mut s,
        request(
            1,
            component(
                MaskComponent::NormalDirection {
                    angle: 90.0,
                    tilt: 20.0,
                    softness: 0.2,
                },
                MaskOp::Multiply,
            ),
        ),
    );
    let normal_stage = direction
        .material_nodes()
        .iter()
        .find(|n| {
            matches!(
                n.params,
                MaterialNodeParams::MaskStage {
                    kernel: MaskKernel::Generate(MaskComponent::NormalDirection { .. }),
                    ..
                }
            )
        })
        .unwrap();
    let normal = input(&direction, normal_stage.id, InputPort::Normal);
    assert_ne!(
        normal,
        direction.material_outputs().unwrap()[&MapKind::Normal]
    );
    assert_eq!(
        input(&direction, normal.node, InputPort::Height).node,
        lower
    );
    let before = edit(
        &mut s,
        request(
            2,
            MaskItemKind::Modifier(MaskModifier::Distort {
                strength: 0.03,
                scale: 12,
                seed: 35,
                kind: NoiseKind::Perlin,
            }),
        ),
    );
    let identity = edit(
        &mut s,
        request(
            3,
            MaskItemKind::Modifier(MaskModifier::GradientRemap {
                stops: GradientStop::identity(),
            }),
        ),
    );
    assert_eq!(
        identity.material_nodes().len(),
        before.material_nodes().len()
    );
    let output = input(&identity, node, InputPort::Mask);
    assert_eq!(key(&identity, output), key(&before, output));
    let band = vec![
        GradientStop::new(0.0, 0.0),
        GradientStop::new(0.5, 1.0),
        GradientStop::new(1.0, 0.0),
    ];
    let changed = edit(
        &mut s,
        CommandRequest::EditMaskItem {
            node,
            edit: MaskItemEdit::Set {
                id: 4,
                gesture: None,
                kind: MaskItemKind::Modifier(MaskModifier::GradientRemap { stops: band }),
            },
        },
    );
    assert_eq!(
        changed.material_nodes().len(),
        before.material_nodes().len() + 1
    );
    assert_ne!(key(&changed, output), key(&before, output));
    let authored = s.layer_document().unwrap();
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: texelith_core::DocumentKind::Material,
        export: plan(&changed),
        assets: [1u8, 2]
            .map(|id| AssetRef {
                id: u64::from(id),
                relative_path: format!("{id}.png"),
                decoded_hash: photo(id).content_hash,
                interpretation: InputInterpretation::SrgbPhoto,
            })
            .to_vec(),
        graph: authored.base.clone(),
        layers: authored.layers.clone(),
        model: None,
        view: s.view_state().clone().into(),
    };
    let decoded = serde_json::from_slice(&serde_json::to_vec(&file).unwrap()).unwrap();
    let mut reopened = Session::new();
    let token = ProjectOpenToken(1);
    reopened.begin_project_open(token).unwrap();
    reopened
        .complete_project_open(token, validate_project(decoded).unwrap())
        .unwrap();
    assert_eq!(reopened.layer_document().unwrap().layers, authored.layers);
    assert_eq!(graph(&reopened), changed);
}

#[test]
fn fused_stack_without_levels_keeps_inactive_items_through_inspector_edits() {
    let mut s = session();
    let node = add_layer(&mut s, false);
    let command = |edit| CommandRequest::EditMaskItem { node, edit };
    edit(&mut s, CommandRequest::AddMask { node });
    edit(
        &mut s,
        CommandRequest::SetMaskSource {
            node,
            source: MaskSource::Height,
        },
    );
    let before = edit(
        &mut s,
        command(MaskItemEdit::Enable {
            id: 2,
            enabled: false,
        }),
    );
    let id = mask(&before, node);
    assert!(matches!(
        before.material_node(id).unwrap().params,
        MaterialNodeParams::SmartMask { .. }
    ));
    assert!(
        before
            .material_node(id)
            .unwrap()
            .params
            .bypass_mask_levels()
    );
    let token = GestureId(9);
    edit(
        &mut s,
        CommandRequest::BeginGesture {
            gesture: token,
            address: ParameterAddress {
                node: id,
                parameter: ParameterId::MaskLow,
            },
        },
    );
    edit(
        &mut s,
        set(
            id,
            ParameterId::MaskLow,
            ParameterValue::Float(0.3),
            Some(token),
        ),
    );
    edit(
        &mut s,
        set(
            id,
            ParameterId::Invert,
            ParameterValue::Bool(true),
            Some(token),
        ),
    );
    let after = edit(&mut s, CommandRequest::CommitGesture { gesture: token });
    assert!(!after.material_node(id).unwrap().params.bypass_mask_levels());
    let stack = s.layer_document().unwrap().layers.layers[0]
        .mask
        .as_ref()
        .unwrap();
    assert!(stack.items.iter().any(|i| i.id == 2 && !i.enabled));
    assert_eq!(edit(&mut s, CommandRequest::Undo), before);
    assert_eq!(edit(&mut s, CommandRequest::Redo), after);
}

#[test]
fn old_document_preserves_idle_noise_and_custom_private_parameters() {
    let mut s = session();
    let node = add_layer(&mut s, false);
    let before = edit(&mut s, CommandRequest::AddMask { node });
    let output = input(&before, node, InputPort::Mask);
    let curve = before.material_node(output.node).unwrap().inputs[0]
        .source
        .node;
    let normal = input(&before, curve, InputPort::Normal).node;
    edit(
        &mut s,
        set(
            normal,
            ParameterId::Strength,
            ParameterValue::Float(0.125),
            None,
        ),
    );
    let before = graph(&s);
    let after = edit(
        &mut s,
        set(
            output.node,
            ParameterId::MaskSeed,
            ParameterValue::UInt(93),
            None,
        ),
    );
    assert_eq!(key(&after, output), key(&before, output));
    let stack = s.layer_document().unwrap().layers.layers[0]
        .mask
        .as_ref()
        .unwrap();
    let legacy = serde_json::json!({"items": [{"Smart": {"mask":stack.output, "derived":stack.items[0].derived}}]});
    let migrated: MaskStack = serde_json::from_value(legacy).unwrap();
    assert_eq!(&migrated, stack);
    assert!(matches!(
        migrated.items[2].kind,
        MaskItemKind::Component {
            source: MaskComponent::Noise { seed: 93, .. },
            op: MaskOp::Subtract,
            opacity: 0.0
        }
    ));
    assert_eq!(
        migrated.items[0].derived[1]
            .params
            .parameter(ParameterId::Strength),
        Ok(ParameterValue::Float(0.125))
    );
}

#[test]
fn deep_project_fuses_and_expanded_project_retains_authored_branches() {
    let file: ProjectFile =
        serde_json::from_str(include_str!("fixtures/f3/deep.v1.texelith.json")).unwrap();
    let saved_count = file.graph.graph.len();
    let opened = validate_project(file).unwrap();
    assert_eq!(opened.graph().material_nodes().len(), saved_count);
    let mut project = opened.document().clone();
    let layer = project
        .layers
        .layers
        .iter()
        .find(|l| {
            matches!(
                l.mask.as_ref().unwrap().items[0].kind,
                MaskItemKind::Component {
                    source: MaskComponent::Curvature { .. },
                    ..
                }
            )
        })
        .unwrap()
        .id
        .node();
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: opened.graph().clone(),
    });
    let kind = MaskItemKind::Component {
        source: MaskComponent::Curvature {
            mode: CurvatureMode::Edges,
            detail: 0.25,
        },
        op: MaskOp::Add,
        opacity: 0.5,
    };
    edit(
        &mut session,
        CommandRequest::EditMaskItem {
            node: layer,
            edit: MaskItemEdit::Add {
                id: 7,
                index: 2,
                kind,
            },
        },
    );
    let mut doc = session.layer_document().unwrap().clone();
    let shared = doc.compile().unwrap();
    let first_curve = doc
        .layers
        .layer(LayerId(layer.0))
        .unwrap()
        .mask
        .as_ref()
        .unwrap()
        .items[0]
        .derived[0]
        .id;
    let readers = shared
        .graph
        .iter()
        .filter(|n| n.inputs.iter().any(|e| e.source.node == first_curve))
        .count();
    assert_eq!(readers, 2);
    let stack = doc
        .layers
        .layers
        .iter_mut()
        .find(|l| l.id.node() == layer)
        .unwrap()
        .mask
        .as_mut()
        .unwrap();
    let normal = &mut stack.items[2].derived[1];
    normal.params = normal
        .params
        .with_parameter(ParameterId::Strength, ParameterValue::Float(0.375))
        .unwrap();
    let separate = doc.compile().unwrap();
    assert_eq!(separate.graph.len(), shared.graph.len() + 2);
    project.layers = doc.layers;
    let reopened =
        validate_project(serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap())
            .unwrap();
    assert_eq!(reopened.document(), &project);
    assert_eq!(MaterialGraphDto::from(reopened.graph().clone()), separate);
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
                document: None,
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
            kind: texelith_core::DocumentKind::Material,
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
            model: None,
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

fn paint_component(white: bool, op: MaskOp, opacity: f32) -> MaskItemKind {
    MaskItemKind::Component {
        source: MaskComponent::Paint { white },
        op,
        opacity,
    }
}

fn mask_stack(s: &Session, node: NodeId) -> MaskStack {
    s.layer_document()
        .unwrap()
        .layers
        .layer(LayerId(node.0))
        .unwrap()
        .mask
        .clone()
        .unwrap()
}

fn mask_strokes(s: &Session, node: NodeId, item: u64) -> (NodeId, [u8; 32], Vec<BrushStroke>) {
    let stack = mask_stack(s, node);
    let (paint, _) = stack.paint_node(item).unwrap();
    let MaterialNodeParams::PaintMask {
        stroke_digest,
        strokes,
        ..
    } = &paint.params
    else {
        unreachable!("paint node")
    };
    (paint.id, *stroke_digest, strokes.clone())
}

fn mask_stroke(
    node: NodeId,
    item: u64,
    id: u64,
    erase: bool,
    uv: [[f32; 2]; 2],
) -> [CommandRequest; 3] {
    let sample = |uv| BrushSample { uv, pressure: 1.0 };
    [
        CommandRequest::BeginMaskStroke {
            node,
            item,
            stroke_id: StrokeId(id),
            brush: Brush {
                radius: 0.1,
                hardness: 0.5,
                opacity: 1.0,
                mode: MaskMode::Replace,
                dynamics: Default::default(),
            },
            erase,
            sample: sample(uv[0]),
        },
        CommandRequest::AppendStroke {
            stroke_id: StrokeId(id),
            samples: vec![sample(uv[1])],
        },
        CommandRequest::CommitStroke {
            stroke_id: StrokeId(id),
        },
    ]
}

#[test]
fn paint_component_creates_the_mask_and_strokes_are_single_undo_steps() {
    use MaskItemEdit as E;
    let mut s = session();
    let node = add_layer(&mut s, true);
    let before = graph(&s);
    let history = s.history().undo_entries;
    let request = |edit| CommandRequest::EditMaskItem { node, edit };
    let added = edit(
        &mut s,
        request(E::Add {
            id: 1,
            index: 0,
            kind: paint_component(true, MaskOp::Normal, 1.0),
        }),
    );
    assert_eq!(s.history().undo_entries, history + 1);
    let stack = mask_stack(&s, node);
    assert_eq!(stack.items.len(), 1);
    let (paint, digest, strokes) = mask_strokes(&s, node, 1);
    assert_eq!((digest, strokes.len()), ([0; 32], 0));
    // The paint node and its stage, which takes the mask's output ID.
    assert_eq!(
        added.material_nodes().len(),
        before.material_nodes().len() + 2
    );
    let output = input(&added, node, InputPort::Mask);
    assert_eq!(output.node, stack.output.id);
    assert_eq!(input(&added, output.node, InputPort::Mask).node, paint);
    assert!(matches!(
        added.material_node(output.node).unwrap().params,
        MaterialNodeParams::MaskStage {
            kernel: MaskKernel::Generate(MaskComponent::Paint { white: true }),
            ..
        }
    ));
    assert_eq!(edit(&mut s, CommandRequest::Undo), before);
    assert_eq!(edit(&mut s, CommandRequest::Redo), added);

    // Erasing a white component hides: the raster, relative to white, grows.
    for request in mask_stroke(node, 1, 1, true, [[0.2, 0.5], [0.7, 0.5]]) {
        edit(&mut s, request);
    }
    let painted = graph(&s);
    assert_eq!(s.history().undo_entries, history + 2);
    let (_, digest, strokes) = mask_strokes(&s, node, 1);
    assert_eq!(strokes.len(), 1);
    assert_eq!(strokes[0].brush.mode, MaskMode::Add);
    assert!(strokes[0].points.len() > 2);
    assert_eq!(digest, stroke_digest(&strokes).unwrap());
    // The incremental update is the graph a recompile gives.
    let recompiled = Graph::try_from(s.layer_document().unwrap().compile().unwrap()).unwrap();
    assert_eq!(painted, recompiled);
    assert_ne!(key(&painted, output), key(&added, output));
    for request in mask_stroke(node, 1, 2, false, [[0.4, 0.2], [0.4, 0.8]]) {
        edit(&mut s, request);
    }
    let revealed = graph(&s);
    assert_eq!(
        mask_strokes(&s, node, 1).2[1].brush.mode,
        MaskMode::Subtract
    );
    assert_eq!(s.history().undo_entries, history + 3);
    assert_eq!(edit(&mut s, CommandRequest::Undo), painted);
    assert_eq!(key(&graph(&s), output), key(&painted, output));
    assert_eq!(edit(&mut s, CommandRequest::Redo), revealed);

    // Escape cancels the open stroke without a history entry.
    let [begin, append, _] = mask_stroke(node, 1, 3, true, [[0.1, 0.1], [0.3, 0.1]]);
    edit(&mut s, begin);
    edit(&mut s, append);
    assert_ne!(graph(&s), revealed);
    assert_eq!(s.history().active_stroke, Some(StrokeId(3)));
    let cancelled = edit(
        &mut s,
        CommandRequest::CancelStroke {
            stroke_id: StrokeId(3),
        },
    );
    assert_eq!(cancelled, revealed);
    assert_eq!(s.history().undo_entries, history + 3);

    // A disabled item is not compiled but keeps its strokes.
    let disabled = edit(
        &mut s,
        request(E::Enable {
            id: 1,
            enabled: false,
        }),
    );
    assert!(disabled.material_node(paint).is_none());
    assert_eq!(mask_strokes(&s, node, 1).2.len(), 2);
    assert_eq!(edit(&mut s, CommandRequest::Undo), revealed);

    // Op and opacity edits keep the strokes; Clear is one step.
    let subtract = edit(
        &mut s,
        request(E::Set {
            id: 1,
            kind: paint_component(true, MaskOp::Subtract, 0.5),
            gesture: None,
        }),
    );
    assert_eq!(mask_strokes(&s, node, 1).2.len(), 2);
    let entries = s.history().undo_entries;
    edit(&mut s, request(E::ClearPaint { id: 1 }));
    assert_eq!(s.history().undo_entries, entries + 1);
    assert_eq!(mask_strokes(&s, node, 1).1, [0; 32]);
    assert!(mask_strokes(&s, node, 1).2.is_empty());
    assert_eq!(edit(&mut s, CommandRequest::Undo), subtract);

    // Removing the component removes its strokes; undo brings them back.
    let entries = s.history().undo_entries;
    edit(&mut s, request(E::Remove { id: 1 }));
    assert!(graph(&s).material_node(paint).is_none());
    assert_eq!(edit(&mut s, CommandRequest::Undo), subtract);
    assert_eq!(s.history().undo_entries, entries);
    assert_eq!(mask_strokes(&s, node, 1).2.len(), 2);

    // Painting targets Paint components only.
    for (id, kind) in [
        (
            2,
            MaskItemKind::Component {
                source: MaskComponent::Solid { value: 0.5 },
                op: MaskOp::Multiply,
                opacity: 1.0,
            },
        ),
        (3, paint_component(false, MaskOp::Max, 1.0)),
    ] {
        edit(
            &mut s,
            request(E::Add {
                id,
                index: id as usize - 1,
                kind,
            }),
        );
    }
    let [mut begin, ..] = mask_stroke(node, 2, 4, false, [[0.5; 2]; 2]);
    assert!(s.dispatch(begin.clone()).is_err());
    assert!(s.dispatch(request(E::ClearPaint { id: 2 })).is_err());
    // A black component reveals with a plain stroke.
    if let CommandRequest::BeginMaskStroke { item, .. } = &mut begin {
        *item = 3;
    }
    edit(&mut s, begin);
    edit(
        &mut s,
        CommandRequest::CommitStroke {
            stroke_id: StrokeId(4),
        },
    );
    assert_eq!(mask_strokes(&s, node, 3).2[0].brush.mode, MaskMode::Add);

    // Another source replaces a Paint item's branch, and back.
    let ao = MaskItemKind::Component {
        source: MaskComponent::AmbientOcclusion { detail: 0.5 },
        op: MaskOp::Max,
        opacity: 1.0,
    };
    for kind in [ao, paint_component(false, MaskOp::Max, 1.0)] {
        edit(
            &mut s,
            request(E::Set {
                id: 3,
                kind,
                gesture: None,
            }),
        );
    }
    assert!(mask_strokes(&s, node, 3).2.is_empty());
}

#[test]
fn paint_component_project_roundtrip_stores_strokes_not_pixels() {
    let mut s = session();
    let node = add_layer(&mut s, false);
    s.dispatch(CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Add {
            id: 1,
            index: 0,
            kind: paint_component(false, MaskOp::Normal, 1.0),
        },
    })
    .unwrap();
    for request in mask_stroke(node, 1, 1, false, [[0.95, 0.5], [0.05, 0.5]]) {
        s.dispatch(request).unwrap();
    }
    let g = graph(&s);
    let document = s.layer_document().unwrap().clone();
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: texelith_core::DocumentKind::Material,
        export: plan(&g),
        assets: [1u8, 2]
            .map(|id| AssetRef {
                id: u64::from(id),
                relative_path: format!("{id}.png"),
                decoded_hash: photo(id).content_hash,
                interpretation: InputInterpretation::SrgbPhoto,
            })
            .to_vec(),
        graph: document.base.clone(),
        layers: document.layers.clone(),
        model: None,
        view: s.view_state().clone().into(),
    };
    let json = serde_json::to_string(&file).unwrap();
    assert!(json.contains("PaintMask") && json.contains("points"));
    assert!(!json.contains("pixels") && !json.contains("rgba8"));
    let validated = validate_project(serde_json::from_str(&json).unwrap()).unwrap();
    assert_eq!(validated.document().layers, document.layers);
    let mut reopened = Session::new();
    let token = ProjectOpenToken(1);
    reopened.begin_project_open(token).unwrap();
    reopened.complete_project_open(token, validated).unwrap();
    assert_eq!(graph(&reopened), g);
    assert_eq!(
        mask_strokes(&reopened, node, 1).2,
        mask_strokes(&s, node, 1).2
    );
    assert_eq!(decompile(&g.clone().into()).unwrap().1, document.layers);

    // A paint mask must repeat so the mask tiles.
    let mut clamped = document.layers.clone();
    let paint = &mut clamped.layers[0].mask.as_mut().unwrap().items[0].derived[0];
    let MaterialNodeParams::PaintMask { boundary, .. } = &mut paint.params else {
        unreachable!()
    };
    *boundary = Boundary::Clamp;
    assert!(compile(&document.base, &clamped).is_err());
}
