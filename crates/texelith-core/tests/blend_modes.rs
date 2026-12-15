//! Layer blend modes (B-2): document, parameters, cache identity and projects.
//! The GPU formulas are checked against hand-computed pixels in
//! `texelith-gpu/tests/layer_blend_modes.rs`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use texelith_core::*;

const PORTS: [OutputPort; 11] = [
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
    OutputPort::BlendMask,
];

/// Every node output's cache key, by node and map.
fn node_keys(graph: &Graph) -> BTreeMap<(NodeId, MapKind), CacheKey> {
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

fn output_keys(graph: &Graph) -> BTreeMap<MapKind, CacheKey> {
    let keys = node_keys(graph);
    graph
        .material_outputs()
        .unwrap()
        .iter()
        .map(|(map, r)| (*map, keys[&(r.node, *map)]))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Output cache keys of the saved F-3 fixture projects, captured from the code
/// before blend modes existed (commit 093efb7), with the resaved document.
/// Equal keys select the same GPU passes with the same parameters, so the
/// projects render bit-identically.
const FIXTURE_OUTPUT_DIGESTS: [(&str, &str); 7] = [
    (
        "deep.v1",
        "f10ea64ba03cb4b90078f55290ca5f6274291094706e59a809c3fce28ce3198a",
    ),
    (
        "generated.v2",
        "d253fad6d7cf7a33af00c146e19a17a9604b8d301c54f95227b46613e708f083",
    ),
    (
        "height.v1",
        "28d0b2e6393bdfe6f031118f8944b1acab9572f005bafc0ead870c11fa6dfe5e",
    ),
    (
        "normal.v1",
        "419d20bd3248d9a9ef63632e8098d75b665597ee05454331730ecee8a1c88aca",
    ),
    (
        "photo-bypassed.v1",
        "64dbe128e5581e422d77cf285adc9bb765958f0bfcfbe4aed6b5e36c08248ed0",
    ),
    (
        "photo-final.v1",
        "9989c70a7b403105922ad24754c69e86cf4decc9a185f84064f03e27c4988e69",
    ),
    (
        "photo-mixed.v1",
        "8ad25e5b0dab990a19e0e0493a12f1ef764206e7cbdbff9ac149ccb07b46ce2d",
    ),
];

#[test]
fn old_fixture_projects_keep_their_output_keys_and_saved_bytes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/f3");
    let mut mismatches = Vec::new();
    for (name, expected) in FIXTURE_OUTPUT_DIGESTS {
        let text = std::fs::read_to_string(root.join(format!("{name}.texelith.json"))).unwrap();
        let opened = validate_project(serde_json::from_str(&text).unwrap()).unwrap();
        let keys: Vec<_> = output_keys(opened.graph())
            .into_iter()
            .map(|(map, key)| format!("{map:?}={}", hex(&key.0)))
            .collect();
        // Default modes never reach the saved file: it resaves byte for byte.
        let saved = serde_json::to_string(opened.document()).unwrap();
        let digest = hex(blake3::hash(format!("{};{saved}", keys.join(";")).as_bytes()).as_bytes());
        if digest != expected {
            mismatches.push(format!("(\"{name}\", \"{digest}\"),"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

fn mix_with_solid_layer() -> (Session, NodeId) {
    let mut session = Session::new();
    session
        .dispatch(CommandRequest::NewMix {
            base: Some(SolidValues {
                albedo: [0.25, 0.5, 0.75],
                ..Default::default()
            }),
            extent: Extent::square(1024),
        })
        .unwrap();
    session
        .dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.5, 0.25, 0.8],
                ..Default::default()
            },
        })
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    (session, node)
}

fn set(session: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    session
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress { node, parameter },
            value,
            gesture: None,
        })
        .unwrap();
}

fn layer(session: &Session, node: NodeId) -> Layer {
    session
        .layer_document()
        .unwrap()
        .layers
        .layer(LayerId(node.0))
        .unwrap()
        .clone()
}

fn channels(session: &Session, node: NodeId) -> LayerChannels {
    layer(session, node).channels
}

#[test]
fn every_mode_change_is_one_undo_step_and_survives_save_and_reopen() {
    let (mut s, node) = mix_with_solid_layer();
    let before = s.layer_document().unwrap().clone();
    let entries = s.history().undo_entries;
    set(
        &mut s,
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Multiply),
    );
    assert_eq!(s.history().undo_entries, entries + 1);
    let modes = LayerChannels {
        height_mode: HeightBlendMode::Add,
        surface_mode: SurfaceBlendMode::Min,
        normal_mode: NormalBlendMode::Combine,
        ..channels(&s, node)
    };
    set(
        &mut s,
        node,
        ParameterId::LayerChannels,
        ParameterValue::LayerChannels(modes),
    );
    assert_eq!(s.history().undo_entries, entries + 2);
    assert_eq!(layer(&s, node).blend, LayerBlend::Multiply);
    assert_eq!(channels(&s, node), modes);
    let graph = s.snapshot().unwrap().graph;
    assert!(matches!(
        graph.material_node(node).unwrap().params,
        MaterialNodeParams::MaterialLayer {
            blend: LayerBlend::Multiply,
            channels,
            ..
        } if channels == modes
    ));

    // The saved layer document carries the modes and reopens onto the same graph.
    let doc = s.layer_document().unwrap().clone();
    let json = serde_json::to_value(&doc.layers).unwrap();
    let saved = &json["layers"][0];
    assert_eq!(saved["blend"], "Multiply");
    assert_eq!(saved["channels"]["height_mode"], "Add");
    assert_eq!(saved["channels"]["surface_mode"], "Min");
    assert_eq!(saved["channels"]["normal_mode"], "Combine");
    let reopened: LayerDoc = serde_json::from_value(json).unwrap();
    assert_eq!(reopened, doc.layers);
    let compiled = Graph::try_from(compile(&doc.base, &reopened).unwrap()).unwrap();
    assert_eq!(compiled, graph);
    let (_, recovered) = decompile(&MaterialGraphDto::from(compiled)).unwrap();
    assert_eq!(recovered.layers[0].blend, LayerBlend::Multiply);
    assert_eq!(recovered.layers[0].channels, modes);

    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(layer(&s, node).blend, LayerBlend::Multiply);
    assert_eq!(channels(&s, node).height_mode, HeightBlendMode::Normal);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(s.layer_document().unwrap(), &before);
}

#[test]
fn modes_change_only_the_keys_of_their_own_channels() {
    let (mut s, node) = mix_with_solid_layer();
    let keys = |s: &Session| node_keys(&s.snapshot().unwrap().graph);
    let normal = keys(&s);
    let key = |k: &BTreeMap<(NodeId, MapKind), CacheKey>, map| k[&(node, map)];

    set(
        &mut s,
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Screen),
    );
    let screen = keys(&s);
    assert_ne!(key(&screen, MapKind::Albedo), key(&normal, MapKind::Albedo));
    for map in [MapKind::Height, MapKind::Roughness, MapKind::Metallic] {
        assert_eq!(key(&screen, map), key(&normal, map), "{map:?}");
    }

    let mut modes = channels(&s, node);
    modes.height_mode = HeightBlendMode::Max;
    set(
        &mut s,
        node,
        ParameterId::LayerChannels,
        ParameterValue::LayerChannels(modes),
    );
    let height = keys(&s);
    assert_ne!(key(&height, MapKind::Height), key(&normal, MapKind::Height));
    assert_eq!(key(&height, MapKind::Albedo), key(&screen, MapKind::Albedo));
    assert_eq!(
        key(&height, MapKind::Roughness),
        key(&normal, MapKind::Roughness)
    );

    modes.surface_mode = SurfaceBlendMode::Multiply;
    set(
        &mut s,
        node,
        ParameterId::LayerChannels,
        ParameterValue::LayerChannels(modes),
    );
    let surface = keys(&s);
    for map in [MapKind::Roughness, MapKind::Metallic] {
        assert_ne!(key(&surface, map), key(&normal, map), "{map:?}");
    }
    assert_eq!(
        key(&surface, MapKind::Height),
        key(&height, MapKind::Height)
    );

    // Back to Normal everywhere: the original keys return.
    set(
        &mut s,
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Normal),
    );
    set(
        &mut s,
        node,
        ParameterId::LayerChannels,
        ParameterValue::LayerChannels(LayerChannels::default()),
    );
    assert_eq!(keys(&s), normal);
}

#[test]
fn groups_take_a_colour_mode_that_saves_and_keys_albedo_only() {
    let (mut s, node) = mix_with_solid_layer();
    s.dispatch(CommandRequest::GroupLayers { nodes: vec![node] })
        .unwrap();
    let group = s.layer_document().unwrap().layers.layers[0].id.node();
    let before = node_keys(&s.snapshot().unwrap().graph);
    set(
        &mut s,
        group,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Multiply),
    );
    assert_eq!(layer(&s, group).blend, LayerBlend::Multiply);
    let after = node_keys(&s.snapshot().unwrap().graph);
    assert_ne!(
        after[&(group, MapKind::Albedo)],
        before[&(group, MapKind::Albedo)]
    );
    for map in [MapKind::Height, MapKind::Roughness, MapKind::Metallic] {
        assert_eq!(after[&(group, map)], before[&(group, map)], "{map:?}");
    }
    let doc = s.layer_document().unwrap();
    let (_, recovered) =
        decompile(&MaterialGraphDto::from(s.snapshot().unwrap().graph.clone())).unwrap();
    assert_eq!(recovered.layers[0].blend, LayerBlend::Multiply);
    assert_eq!(recovered, doc.layers);
}

#[test]
fn paint_and_decal_layers_accept_the_new_colour_modes() {
    let mut s = Session::new();
    s.dispatch(CommandRequest::NewMix {
        base: Some(SolidValues::default()),
        extent: Extent::square(1024),
    })
    .unwrap();
    s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let paint = s.view_state().selected_layer.unwrap();
    for mode in LayerBlend::ALL {
        set(
            &mut s,
            paint,
            ParameterId::LayerBlend,
            ParameterValue::LayerBlend(mode),
        );
        assert_eq!(layer(&s, paint).blend, mode);
    }
    // Channel modes belong to material layers only.
    let error = s
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node: paint,
                parameter: ParameterId::LayerChannels,
            },
            value: ParameterValue::LayerChannels(LayerChannels {
                height_mode: HeightBlendMode::Add,
                ..Default::default()
            }),
            gesture: None,
        })
        .unwrap_err();
    assert!(
        matches!(error, CommandError::Core(CoreError::InvalidMaterial(_))),
        "{error:?}"
    );
}

#[test]
fn the_mix_base_ignores_blend_modes_in_its_keys() {
    let mut s = Session::new();
    s.dispatch(CommandRequest::NewMix {
        base: None,
        extent: Extent::square(1024),
    })
    .unwrap();
    s.dispatch(CommandRequest::AddMaterialSolid {
        values: SolidValues::default(),
    })
    .unwrap();
    let base = s.view_state().selected_layer.unwrap();
    let before = output_keys(&s.snapshot().unwrap().graph);
    set(
        &mut s,
        base,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Multiply),
    );
    assert_eq!(output_keys(&s.snapshot().unwrap().graph), before);
}

#[test]
fn channel_mode_tags_follow_the_shared_operation_table() {
    let c = LayerChannels {
        height_mode: HeightBlendMode::Min,
        surface_mode: SurfaceBlendMode::Max,
        normal_mode: NormalBlendMode::Combine,
        ..Default::default()
    };
    assert_eq!(
        c.blend_tag(LayerBlend::Overlay, OutputPort::Albedo),
        LayerBlend::Overlay.tag()
    );
    assert_eq!(
        c.blend_tag(LayerBlend::Overlay, OutputPort::Height),
        LayerBlend::Darken.tag()
    );
    assert_eq!(
        c.blend_tag(LayerBlend::Overlay, OutputPort::Metallic),
        LayerBlend::Lighten.tag()
    );
    assert_eq!(
        c.blend_tag(LayerBlend::Overlay, OutputPort::Normal),
        NormalBlendMode::COMBINE_TAG
    );
    assert_eq!(c.blend_tag(LayerBlend::Overlay, OutputPort::Ao), 0);
    // The original four tags keep their values, so saved paint keys are unchanged.
    assert_eq!(
        [
            LayerBlend::Normal,
            LayerBlend::Multiply,
            LayerBlend::Screen,
            LayerBlend::Overlay,
            LayerBlend::Add
        ]
        .map(LayerBlend::tag),
        [0, 1, 2, 3, 4]
    );
}

#[test]
fn smart_materials_keep_group_and_layer_modes() {
    let (mut s, node) = mix_with_solid_layer();
    set(
        &mut s,
        node,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Overlay),
    );
    let modes = LayerChannels {
        height_mode: HeightBlendMode::Subtract,
        ..Default::default()
    };
    set(
        &mut s,
        node,
        ParameterId::LayerChannels,
        ParameterValue::LayerChannels(modes),
    );
    s.dispatch(CommandRequest::GroupLayers { nodes: vec![node] })
        .unwrap();
    let group = s.layer_document().unwrap().layers.layers[0].id.node();
    set(
        &mut s,
        group,
        ParameterId::LayerBlend,
        ParameterValue::LayerBlend(LayerBlend::Screen),
    );
    let package = SmartMaterial {
        format: SmartMaterial::FORMAT.into(),
        version: 1,
        name: "Grime".into(),
        group: layer(&s, group),
        assets: Vec::new(),
    };
    package.validate().unwrap();
    let json = serde_json::to_string(&package).unwrap();
    let reopened: SmartMaterial = serde_json::from_str(&json).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened.group.blend, LayerBlend::Screen);
    let LayerKind::Group { children } = &reopened.group.kind else {
        panic!("expected a group")
    };
    assert_eq!(children[0].blend, LayerBlend::Overlay);
    assert_eq!(children[0].channels, modes);
}
