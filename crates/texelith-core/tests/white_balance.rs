//! White balance on the Material module's photo colour source.
use texelith_core::*;

#[path = "test_support/mod.rs"]
mod test_support;

fn session() -> Session {
    let source = test_support::source(1, 64, 32, InputInterpretation::SrgbPhoto);
    Session::from_snapshot(EvaluationSnapshot {
        graph: demo_material_from_source(source).unwrap(),
        generation: 1,
    })
}

fn color_node(s: &Session) -> NodeId {
    s.snapshot()
        .unwrap()
        .graph
        .material_nodes()
        .iter()
        .find(|n| n.params.color_source().is_some())
        .expect("photo colour source")
        .id
}

fn set_gain(s: &mut Session, gain: [f32; 3]) -> Result<CommandOutcome, CommandError> {
    let node = color_node(s);
    s.dispatch(CommandRequest::SetParameter {
        address: ParameterAddress {
            node,
            parameter: ParameterId::WhiteBalance,
        },
        value: ParameterValue::Color(gain),
        gesture: None,
    })
}

fn graph_bytes(s: &Session) -> Vec<u8> {
    serde_json::to_vec(&MaterialGraphDto::from(s.snapshot().unwrap().graph)).unwrap()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn default_photo_graph_is_unchanged_and_reads_identity() {
    let s = session();
    let bytes = graph_bytes(&s);
    // A new photo material still stores the plain colour source.
    assert!(!String::from_utf8_lossy(&bytes).contains("BalancedColorSource"));
    let node = s
        .snapshot()
        .unwrap()
        .graph
        .material_node(color_node(&s))
        .unwrap()
        .clone();
    assert!(matches!(node.params, MaterialNodeParams::ColorSource(_)));
    assert_eq!(
        node.params.parameter(ParameterId::WhiteBalance).unwrap(),
        ParameterValue::Color([1.0; 3])
    );
}

#[test]
fn white_balance_is_one_undo_step_and_identity_restores_the_exact_graph() {
    let mut s = session();
    let original = fnv1a(&graph_bytes(&s));
    let gain = [1.25, 1.0, 0.8];
    set_gain(&mut s, gain).unwrap();
    let node = color_node(&s);
    let graph = s.snapshot().unwrap().graph;
    assert!(matches!(
        graph.material_node(node).unwrap().params,
        MaterialNodeParams::BalancedColorSource { gain: g, .. } if g == gain
    ));
    assert_ne!(fnv1a(&graph_bytes(&s)), original);
    // Every map derives from the balanced photo: the colour node keeps its id
    // and edges, so all consumers now read the corrected colour.
    assert!(
        graph
            .material_nodes()
            .iter()
            .any(|n| n.inputs.iter().any(|e| e.source.node == node))
    );

    // One undo step returns the plain source, byte for byte.
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(fnv1a(&graph_bytes(&s)), original);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_ne!(fnv1a(&graph_bytes(&s)), original);

    // Reset (gain one) also restores the original graph.
    set_gain(&mut s, [1.0; 3]).unwrap();
    assert_eq!(fnv1a(&graph_bytes(&s)), original);
}

#[test]
fn white_balance_rejects_out_of_range_gain() {
    let mut s = session();
    assert!(set_gain(&mut s, [0.0, 1.0, 1.0]).is_err());
    assert!(set_gain(&mut s, [f32::NAN, 1.0, 1.0]).is_err());
    assert!(set_gain(&mut s, [50.0, 1.0, 1.0]).is_err());
    // The gain from a picked pixel lands in range and neutralises it.
    let gain = white_balance_gain([0.4, 0.3, 0.2], [1.0; 3]).unwrap();
    set_gain(&mut s, gain).unwrap();
}

#[test]
fn balanced_sources_keep_their_photo_for_projects_and_cache_keys() {
    let mut s = session();
    let before = s.snapshot().unwrap().graph;
    set_gain(&mut s, [1.1, 1.0, 0.9]).unwrap();
    let after = s.snapshot().unwrap().graph;
    let node = after.material_node(color_node(&s)).unwrap();
    assert_eq!(
        node.params.color_source(),
        before.material_node(node.id).unwrap().params.color_source()
    );
    // The balanced graph round-trips through the DTO.
    let dto = MaterialGraphDto::from(after.clone());
    let json = serde_json::to_string(&dto).unwrap();
    let back: MaterialGraphDto = serde_json::from_str(&json).unwrap();
    assert_eq!(Graph::try_from(back).unwrap(), after);
}
