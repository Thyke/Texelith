use std::collections::BTreeMap;
use texelith_core::*;

fn photo(edge: u32, hash: u8) -> SourceDescriptor {
    SourceDescriptor {
        content_hash: [hash; 32],
        extent: Extent::new(edge, edge).unwrap(),
        interpretation: InputInterpretation::SrgbPhoto,
    }
}

fn session(edge: u32) -> Session {
    Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: demo_material_from_source(photo(edge, 1)).unwrap(),
    })
}

fn solid(s: &mut Session) -> NodeId {
    s.dispatch(CommandRequest::AddMaterialSolid {
        values: SolidValues::default(),
    })
    .unwrap();
    s.view_state().selected_layer.unwrap()
}

fn group(s: &mut Session, nodes: Vec<NodeId>) -> Layer {
    s.dispatch(CommandRequest::GroupLayers { nodes }).unwrap();
    s.layer_document()
        .unwrap()
        .layers
        .layers
        .last()
        .unwrap()
        .clone()
}

fn children(group: &Layer) -> &[Layer] {
    let LayerKind::Group { children } = &group.kind else {
        panic!("expected a group")
    };
    children
}

fn package() -> SmartMaterial {
    let mut s = session(1024);
    let base = solid(&mut s);
    let source = photo(32, 2);
    let token = ImportToken(3);
    s.dispatch(CommandRequest::AddDecalLayer {
        token,
        source: OpaqueLocator("decal".into()),
    })
    .unwrap();
    s.complete_decal_import(token, source.clone()).unwrap();
    let decal = s.view_state().selected_layer.unwrap();
    s.dispatch(CommandRequest::SetClip {
        node: decal,
        clip: true,
    })
    .unwrap();
    s.dispatch(CommandRequest::EditMaskItem {
        node: decal,
        edit: MaskItemEdit::Add {
            id: 5,
            index: 0,
            kind: MaskItemKind::Component {
                source: MaskComponent::Paint { white: true },
                op: MaskOp::Normal,
                opacity: 1.,
            },
        },
    })
    .unwrap();
    let inner = group(&mut s, vec![base, decal]);
    let root = group(&mut s, vec![inner.id.node()]);
    SmartMaterial {
        format: SmartMaterial::FORMAT.into(),
        version: 1,
        name: "Edge wear".into(),
        group: root,
        assets: vec![AssetRef {
            id: 42,
            relative_path: "assets/decal.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
    }
}

fn request(package: &SmartMaterial, above: Option<NodeId>) -> CommandRequest {
    CommandRequest::InsertGroup {
        token: ImportToken(9),
        group: Box::new(package.group.clone()),
        above,
        files: [(42, OpaqueLocator("image".into()))].into(),
        assets: package.assets.clone(),
    }
}

#[test]
fn round_trip_and_insert_nested_group_at_double_resolution() {
    let original = package();
    let package: SmartMaterial =
        serde_json::from_slice(&serde_json::to_vec(&original).unwrap()).unwrap();
    package.validate().unwrap();
    assert_eq!(original, package);
    let mut s = session(2048);
    let anchor = solid(&mut s);
    group(&mut s, vec![anchor]);
    let before = s.layer_document().unwrap().clone();
    let history = s.history().undo_entries;
    s.dispatch(request(&package, Some(anchor))).unwrap();
    let mut decoded = BTreeMap::from([(42, photo(32, 99))]);
    assert!(s.complete_group_import(ImportToken(9), &decoded).is_err());
    assert_eq!(s.layer_document().unwrap(), &before);
    assert_eq!(s.history().undo_entries, history);
    decoded.insert(42, photo(32, 2));
    s.complete_group_import(ImportToken(9), &decoded).unwrap();
    let after = s.layer_document().unwrap().clone();
    let level = children(&after.layers.layers[0]);
    assert_eq!(level.len(), 2);
    assert_eq!(level[0].id.node(), anchor);
    assert_eq!(s.view_state().selected_layer, Some(level[1].id.node()));
    let pasted = &children(&children(&level[1])[0])[1];
    let saved = &children(&children(&original.group)[0])[1];
    assert!(pasted.clip_to_below);
    assert_ne!(pasted.id, saved.id);
    let decal = |layer: &Layer| match &layer.kind {
        LayerKind::Decal {
            image,
            center,
            size,
            ..
        } => (image.clone(), *center, *size),
        _ => panic!("expected a decal"),
    };
    let (old_image, old_center, old_size) = decal(saved);
    let (image, center, size) = decal(pasted);
    assert_eq!(image.source, old_image.source);
    assert_ne!(image.node, old_image.node);
    assert_eq!((center, size), (old_center, old_size));
    assert_eq!(pasted.extent, Extent::new(2048, 2048).unwrap());
    let mask = pasted.mask.as_ref().unwrap();
    assert_ne!(mask.output.id, saved.mask.as_ref().unwrap().output.id);
    assert!(
        matches!(mask.items[0].derived[0].params, MaterialNodeParams::PaintMask { extent, .. } if extent == pasted.extent)
    );
    assert_eq!(s.history().undo_entries, history + 1);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(s.layer_document().unwrap(), &before);
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(s.layer_document().unwrap(), &after);

    s.dispatch(request(&package, Some(pasted.id.node())))
        .unwrap();
    assert!(s.complete_group_import(ImportToken(9), &decoded).is_err());
    assert_eq!(s.layer_document().unwrap(), &after);
    assert_eq!(s.history().undo_entries, history + 1);
}

#[test]
fn rejects_unsafe_or_inconsistent_manifests() {
    let mut p = package();
    let mut json = serde_json::to_value(&p).unwrap();
    json["unknown"] = true.into();
    assert!(serde_json::from_value::<SmartMaterial>(json).is_err());
    p.version = 2;
    assert!(p.validate().is_err());
    p.version = 1;
    p.assets[0].relative_path = "assets/../image.png".into();
    assert!(p.validate().is_err());
    p.assets.clear();
    assert!(p.validate().is_err());
}
