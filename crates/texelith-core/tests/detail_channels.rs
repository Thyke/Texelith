//! Stack detail channels (F-6). A base that reads a detail normal (on its
//! final `NormalFromHeight`) or an AO channel (on its final `HorizonAo`) has
//! those channels carried through every layer, which passes them through; the
//! final maps read them at the top. A base without them, which is every
//! factory material and every saved project, compiles to exactly the graph and
//! cache keys it always had.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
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

const EXTENT: Extent = Extent {
    width: 48,
    height: 32,
};

type Keys = BTreeMap<(NodeId, MapKind), CacheKey>;

fn source(hash: u8, interpretation: InputInterpretation) -> SourceDescriptor {
    SourceDescriptor {
        content_hash: [hash; 32],
        extent: EXTENT,
        interpretation,
    }
}

fn layer_photo(hash: u8) -> SourceDescriptor {
    SourceDescriptor {
        extent: Extent::new(20, 24).unwrap(),
        ..source(hash, InputInterpretation::SrgbPhoto)
    }
}

/// Every output's key, by node and map.
fn all_keys(graph: &Graph) -> Keys {
    let mut keys = Keys::new();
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
            let key = material_node_cache_key(
                node,
                port,
                &inputs,
                extent,
                extent,
                CacheRevisions::CURRENT,
            )
            .unwrap();
            keys.insert((node.id, port.map_kind()), key);
        }
    }
    keys
}

fn named_keys(graph: &Graph) -> BTreeMap<MapKind, CacheKey> {
    let keys = all_keys(graph);
    graph
        .material_outputs()
        .unwrap()
        .iter()
        .map(|(map, r)| (*map, keys[&(r.node, *map)]))
        .collect()
}

fn edge(port: InputPort, node: NodeId, output: OutputPort) -> InputEdge {
    InputEdge {
        port,
        source: OutputRef { node, port: output },
    }
}

struct Detail {
    normal: NodeId,
    ao: NodeId,
}

/// Give a factory material a detail normal (an imported normal map) and an AO
/// channel (horizon AO of a second imported height), read by its final maps.
fn with_detail(graph: &Graph, convention: NormalConvention) -> (Graph, Detail) {
    let mut dto = MaterialGraphDto::from(graph.clone());
    let next = dto.graph.iter().map(|n| n.id.0).max().unwrap() + 1;
    let (normal, height, ao) = (NodeId(next), NodeId(next + 1), NodeId(next + 2));
    dto.graph.extend([
        MaterialNode {
            id: normal,
            inputs: Vec::new(),
            params: MaterialNodeParams::NormalSource {
                source: source(90, InputInterpretation::LinearNormal),
                convention,
            },
        },
        MaterialNode {
            id: height,
            inputs: Vec::new(),
            params: MaterialNodeParams::HeightSource(source(91, InputInterpretation::LinearHeight)),
        },
        MaterialNode {
            id: ao,
            inputs: vec![edge(InputPort::Height, height, OutputPort::Height)],
            params: MaterialNodeParams::HorizonAo {
                directions: 8,
                steps: 8,
                radius_source_px: 4.0,
                bias: 0.0,
                boundary: Boundary::Repeat,
            },
        },
    ]);
    let final_normal = dto.outputs[&MapKind::Normal].node;
    let final_ao = dto.outputs[&MapKind::Ao].node;
    for node in &mut dto.graph {
        if node.id == final_normal {
            node.inputs
                .push(edge(InputPort::DetailNormal, normal, OutputPort::Normal));
        }
        if node.id == final_ao {
            node.inputs
                .push(edge(InputPort::DetailAo, ao, OutputPort::Ao));
        }
    }
    (Graph::try_from(dto).unwrap(), Detail { normal, ao })
}

fn photo_base() -> Graph {
    demo_material_from_source(source(1, InputInterpretation::SrgbPhoto)).unwrap()
}

/// Paint, decal and masked material layers over `base`, with painted strokes.
fn stack(base: Graph) -> (Session, Vec<NodeId>) {
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: base,
    });
    let mut ids = Vec::new();
    session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let paint = session.view_state().selected_layer.unwrap();
    ids.push(paint);
    let stroke_id = StrokeId(7);
    session
        .dispatch(CommandRequest::BeginPaintStroke {
            node: paint,
            stroke_id,
            brush: Brush {
                radius: 0.1,
                hardness: 0.8,
                opacity: 1.0,
                mode: MaskMode::Replace,
                dynamics: Default::default(),
            },
            paint: PaintValues {
                // Every base has a height; typed imports have no albedo.
                height: Some(0.7),
                ..Default::default()
            },
            erase: false,
            clone: None,
            sample: BrushSample {
                uv: [0.25, 0.25],
                pressure: 1.0,
            },
        })
        .unwrap();
    session
        .dispatch(CommandRequest::CommitStroke { stroke_id })
        .unwrap();
    session
        .dispatch(CommandRequest::AddDecalLayer {
            token: ImportToken(1),
            source: OpaqueLocator("decal.png".into()),
        })
        .unwrap();
    session
        .complete_decal_import(ImportToken(1), layer_photo(2))
        .unwrap();
    ids.push(session.view_state().selected_layer.unwrap());
    session
        .dispatch(CommandRequest::AddMaterialLayer {
            token: ImportToken(2),
            source: OpaqueLocator("layer.png".into()),
        })
        .unwrap();
    session
        .complete_layer_material_import(ImportToken(2), layer_photo(3))
        .unwrap();
    let material = session.view_state().selected_layer.unwrap();
    ids.push(material);
    session
        .dispatch(CommandRequest::AddMask { node: material })
        .unwrap();
    (session, ids)
}

fn detail_edge(node: &MaterialNode, port: InputPort) -> Option<OutputRef> {
    node.inputs
        .iter()
        .find(|e| e.port == port)
        .map(|e| e.source)
}

#[test]
fn detail_channels_pass_through_every_layer_kind_to_the_final_maps() {
    let (base, detail) = with_detail(&photo_base(), NormalConvention::OpenGl);
    let (session, ids) = stack(base);
    let graph = session.snapshot().unwrap().graph;
    assert_eq!(layer_stack(&graph), ids);

    // Each layer reads both channels from the one below and exports them.
    let mut below = [
        OutputRef {
            node: detail.normal,
            port: OutputPort::Normal,
        },
        OutputRef {
            node: detail.ao,
            port: OutputPort::Ao,
        },
    ];
    for id in &ids {
        let layer = graph.material_node(*id).unwrap();
        for (input, below) in [InputPort::DetailNormal, InputPort::DetailAo]
            .into_iter()
            .zip(&mut below)
        {
            assert_eq!(detail_edge(layer, input), Some(*below));
            assert!(layer.has_output(below.port));
            *below = OutputRef {
                node: *id,
                port: below.port,
            };
        }
    }
    // The final maps read the top of the stack; nothing else reads a channel.
    let outputs = graph.material_outputs().unwrap();
    let final_normal = graph.material_node(outputs[&MapKind::Normal].node).unwrap();
    let final_ao = graph.material_node(outputs[&MapKind::Ao].node).unwrap();
    assert_eq!(
        detail_edge(final_normal, InputPort::DetailNormal),
        Some(below[0])
    );
    assert_eq!(detail_edge(final_ao, InputPort::DetailAo), Some(below[1]));
    let readers = graph
        .material_nodes()
        .iter()
        .flat_map(|n| &n.inputs)
        .filter(|e| matches!(e.port, InputPort::DetailNormal | InputPort::DetailAo))
        .count();
    assert_eq!(readers, 2 * (ids.len() + 1));

    // The compiled graph is canonical and the document holds the base edges.
    let dto = MaterialGraphDto::from(graph.clone());
    assert_eq!(Graph::try_from(dto.clone()).unwrap(), graph);
    let document = MaterialDocument::from_graph(&graph).unwrap();
    let base_normal = document
        .base
        .graph
        .iter()
        .find(|n| n.id == final_normal.id)
        .unwrap();
    assert_eq!(
        detail_edge(base_normal, InputPort::DetailNormal),
        Some(OutputRef {
            node: detail.normal,
            port: OutputPort::Normal
        })
    );
    assert_eq!(document.compile().unwrap(), dto);

    // Passthrough is free: every layer's channel key is the source's key.
    let keys = all_keys(&graph);
    for id in &ids {
        assert_eq!(
            keys[&(*id, MapKind::Normal)],
            keys[&(detail.normal, MapKind::Normal)]
        );
        assert_eq!(keys[&(*id, MapKind::Ao)], keys[&(detail.ao, MapKind::Ao)]);
    }
    // The detail channel is part of the final maps' identity...
    let (plain, _) = stack(photo_base());
    let plain = plain.snapshot().unwrap().graph;
    let with = named_keys(&graph);
    let without = named_keys(&plain);
    assert_ne!(with[&MapKind::Normal], without[&MapKind::Normal]);
    assert_ne!(with[&MapKind::Ao], without[&MapKind::Ao]);
    // ...and of the curvature maps derived from the final normal, which see
    // its detail; the four named channels and the mask keep their keys.
    for (map, key) in &without {
        let follows_normal = matches!(map, MapKind::Curvature | MapKind::Edge | MapKind::Cavity);
        if follows_normal {
            assert_ne!(with[map], *key, "{map:?}");
        } else if !matches!(map, MapKind::Normal | MapKind::Ao) {
            assert_eq!(with[map], *key, "{map:?}");
        }
    }
    // Node budget: the detail sources only, no node per layer.
    assert_eq!(
        graph.material_nodes().len(),
        plain.material_nodes().len() + 3
    );
}

#[test]
fn undo_and_removal_restore_the_base_detail_edges() {
    let (base, _) = with_detail(&photo_base(), NormalConvention::OpenGl);
    let (mut session, ids) = stack(base.clone());
    for id in ids.iter().rev() {
        session
            .dispatch(CommandRequest::RemoveLayer { node: *id })
            .unwrap();
    }
    let removed = session.snapshot().unwrap().graph;
    assert_eq!(all_keys(&removed), all_keys(&base));
    assert_eq!(
        MaterialGraphDto::from(removed).graph,
        MaterialGraphDto::from(base.clone()).graph
    );
    // Undo back to the full stack and forward again.
    for _ in &ids {
        session.dispatch(CommandRequest::Undo).unwrap();
    }
    let full = session.snapshot().unwrap().graph;
    assert_eq!(layer_stack(&full), ids);
    let moved = {
        session
            .dispatch(CommandRequest::MoveLayer {
                node: ids[2],
                index: 0,
            })
            .unwrap();
        session.snapshot().unwrap().graph
    };
    let outputs = moved.material_outputs().unwrap();
    let top = *layer_stack(&moved).last().unwrap();
    let final_normal = moved.material_node(outputs[&MapKind::Normal].node).unwrap();
    assert_eq!(
        detail_edge(final_normal, InputPort::DetailNormal),
        Some(OutputRef {
            node: top,
            port: OutputPort::Normal
        })
    );
}

#[test]
fn a_layer_passes_the_detail_normal_convention_through() {
    for convention in [NormalConvention::OpenGl, NormalConvention::DirectX] {
        let (base, _) = with_detail(&photo_base(), convention);
        let (session, ids) = stack(base);
        let graph = session.snapshot().unwrap().graph;
        for id in ids {
            let output = OutputRef {
                node: id,
                port: OutputPort::Normal,
            };
            assert_eq!(
                graph.output_normal_convention(output).unwrap(),
                Some(convention)
            );
        }
        // The final normal keeps the base's own convention.
        let normal = graph.material_outputs().unwrap()[&MapKind::Normal];
        assert_eq!(
            graph.output_normal_convention(normal).unwrap(),
            Some(NormalConvention::OpenGl)
        );
    }
}

#[test]
fn detail_inputs_are_typed_and_must_come_from_the_top_of_the_stack() {
    let (base, detail) = with_detail(&photo_base(), NormalConvention::OpenGl);
    let dto = MaterialGraphDto::from(base.clone());
    let final_normal = dto.outputs[&MapKind::Normal].node;
    let final_ao = dto.outputs[&MapKind::Ao].node;
    let reject = |id: NodeId, edit: &dyn Fn(&mut MaterialNode)| {
        let mut dto = dto.clone();
        edit(dto.graph.iter_mut().find(|n| n.id == id).unwrap());
        assert!(Graph::try_from(dto).is_err());
    };
    // A normal cannot feed AO, an AO cannot feed the normal.
    reject(final_normal, &|n| {
        n.inputs[1] = edge(InputPort::DetailNormal, detail.ao, OutputPort::Ao);
    });
    reject(final_ao, &|n| {
        n.inputs[1] = edge(InputPort::DetailAo, detail.normal, OutputPort::Normal);
    });
    // Ports belong to their final map.
    reject(final_ao, &|n| n.inputs[1].port = InputPort::DetailNormal);
    // At most one detail input, after the height.
    reject(final_normal, &|n| n.inputs.swap(0, 1));
    reject(final_normal, &|n| {
        n.inputs.push(edge(
            InputPort::DetailNormal,
            detail.normal,
            OutputPort::Normal,
        ));
    });

    // With layers, the final normal must read the top layer's channel.
    let (session, ids) = stack(base);
    let mut stacked = MaterialGraphDto::from(session.snapshot().unwrap().graph);
    let n = stacked
        .graph
        .iter_mut()
        .find(|n| n.id == final_normal)
        .unwrap();
    n.inputs[1].source.node = ids[0];
    assert!(Graph::try_from(stacked).is_err());
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/f3")
}

#[test]
fn neutral_channels_leave_factory_and_saved_graphs_unchanged() {
    let no_detail = |graph: &Graph| {
        graph
            .material_nodes()
            .iter()
            .flat_map(|n| &n.inputs)
            .all(|e| !matches!(e.port, InputPort::DetailNormal | InputPort::DetailAo))
    };
    // Factory materials of every interpretation, with every layer kind.
    for interpretation in [
        InputInterpretation::SrgbPhoto,
        InputInterpretation::LinearHeight,
        InputInterpretation::LinearNormal,
    ] {
        let base = demo_material_from_source(source(1, interpretation)).unwrap();
        let (session, ids) = stack(base.clone());
        let graph = session.snapshot().unwrap().graph;
        assert!(no_detail(&base) && no_detail(&graph));
        for id in ids {
            let layer = graph.material_node(id).unwrap();
            assert!(!layer.has_output(OutputPort::Normal));
            assert!(!layer.has_output(OutputPort::Ao));
        }
        // A typed normal import keeps its imported normal as the final map.
        if interpretation == InputInterpretation::LinearNormal {
            let normal = graph.material_outputs().unwrap()[&MapKind::Normal];
            assert!(matches!(
                graph.material_node(normal.node).unwrap().params,
                MaterialNodeParams::NormalSource { .. }
            ));
        }
    }
    // Saved schema-1 projects (F-3) open onto the graph they saved, with the
    // keys of that graph. The scripts in `layer_document.rs` compare every
    // step's graph digest and keys with captures from before the document.
    for capture in [
        "photo-mixed",
        "photo-bypassed",
        "photo-final",
        "height",
        "normal",
        "deep",
    ] {
        let text = std::fs::read_to_string(fixtures().join(format!("{capture}.v1.texelith.json")))
            .unwrap();
        let v1: Value = serde_json::from_str(&text).unwrap();
        let saved: MaterialGraphDto = serde_json::from_value(v1["graph"].clone()).unwrap();
        let opened = validate_project(serde_json::from_value(v1).unwrap()).unwrap();
        assert!(no_detail(opened.graph()), "{capture}");
        assert_eq!(MaterialGraphDto::from(opened.graph().clone()), saved);
        assert_eq!(
            all_keys(opened.graph()),
            all_keys(&Graph::try_from(saved).unwrap()),
            "{capture}"
        );
    }
}
