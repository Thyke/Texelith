use serde_json::json;
use texelith_core::*;

#[test]
fn preset_and_custom_layouts_partition_the_canvas_in_pixels() {
    let extent = Extent::new(4096, 1024).unwrap();
    for preset in [
        TrimLayoutPreset::EightEqual,
        TrimLayoutPreset::MixedPowers,
        TrimLayoutPreset::Classic,
    ] {
        let layout = TrimLayout::weighted(extent, preset.weights()).unwrap();
        let mut top = 0;
        for strip in layout.strips {
            assert_eq!(strip.top, top);
            top += strip.height;
        }
        assert_eq!(top, extent.height);
    }
    let layout = TrimLayout::weighted(extent, &[128, 256, 640]).unwrap();
    assert_eq!(
        layout
            .strips
            .iter()
            .map(|strip| strip.height)
            .collect::<Vec<_>>(),
        [128, 256, 640]
    );
    assert!(TrimLayout::weighted(extent, &[0, 256]).is_err());
}

#[test]
fn trim_profiles_sample_their_cross_sections() {
    let bevel = StripEdge {
        profile: TrimProfile::Bevel,
        width: 8,
        depth: 0.5,
    };
    let chamfer = StripEdge {
        profile: TrimProfile::Chamfer,
        ..bevel
    };
    let groove = StripEdge {
        profile: TrimProfile::Groove,
        ..bevel
    };
    assert_eq!(
        [0.0, 2.0, 4.0, 8.0].map(|x| bevel.height_delta(x)),
        [-0.5, -0.421875, -0.25, 0.0]
    );
    assert_eq!(chamfer.height_delta(2.0), -0.375);
    assert_eq!(groove.height_delta(4.0), -0.5);
    assert_eq!(groove.height_delta(6.0), -0.25);
}

#[test]
fn strip_template_group_compiles_and_exports_authored_rects() {
    let extent = Extent::new(1024, 256).unwrap();
    let mut layout = TrimLayout::weighted(extent, &[1, 3]).unwrap();
    let edge = StripEdge {
        profile: TrimProfile::Bevel,
        width: 5,
        depth: 0.2,
    };
    layout.set_edge(0, edge).unwrap();
    assert_eq!(layout.strips[0].lower, layout.strips[1].upper);
    let group = layout.group("Workshop".into(), |i| format!("Strip {i}"), None);
    let LayerKind::Group { children } = &group.kind else {
        panic!("expected trim group")
    };
    assert_eq!(children.len(), 2);
    for layer in children {
        assert!(matches!(layer.kind, LayerKind::Material { .. }));
        assert!(matches!(layer.placement.mode, PlacementMode::Strip(_)));
        assert!(layer.mask.as_ref().unwrap().items.is_empty());
    }

    let mut session = Session::new();
    session
        .dispatch(CommandRequest::NewMix { base: None, extent })
        .unwrap();
    session
        .dispatch(CommandRequest::InsertGroup {
            token: ImportToken(1),
            group: Box::new(group),
            assets: Vec::new(),
            files: Default::default(),
            above: None,
        })
        .unwrap();
    let graph = session.snapshot().unwrap().graph;
    let sidecar = serde_json::to_value(trim_export_layout(&graph, extent).unwrap()).unwrap();
    assert_eq!(sidecar["origin"], "top-left");
    assert_eq!(sidecar["canvas"], json!({"width":1024,"height":256}));
    assert_eq!(
        sidecar["strips"][1]["pixels"],
        json!({"x":0,"y":64,"width":1024,"height":192})
    );
    assert_eq!(
        sidecar["strips"][1]["uv"],
        json!({"u_min":0.0,"v_min":0.25,"u_max":1.0,"v_max":1.0})
    );
}
