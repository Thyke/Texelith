use std::collections::BTreeMap;
use texelith_core::*;

#[path = "test_support/mod.rs"]
mod test_support;

fn photo(edge: u32, hash: u8) -> SourceDescriptor {
    test_support::source(hash, edge, edge, InputInterpretation::SrgbPhoto)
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
fn mask_package_remaps_internal_targets_and_detaches_external_ones() {
    let mut s = session(32);
    let external = solid(&mut s);
    let internal = solid(&mut s);
    let consumer = solid(&mut s);
    let source = photo(8, 23);
    for (index, component) in [
        MaskComponent::TextureMap {
            image: ImageSource {
                source: source.clone(),
                node: NodeId(0),
            },
            channel: MaskChannel::Blue,
            tiling: 2,
            offset: [0.0; 2],
            library: false,
            adjustments: Default::default(),
        },
        MaskComponent::Layer {
            layer: LayerId(internal.0),
            channel: LayerMaskChannel::Height,
            adjustments: Default::default(),
        },
        MaskComponent::Layer {
            layer: LayerId(external.0),
            channel: LayerMaskChannel::Coverage,
            adjustments: Default::default(),
        },
    ]
    .into_iter()
    .enumerate()
    {
        s.dispatch(CommandRequest::EditMaskItem {
            node: consumer,
            edit: MaskItemEdit::Add {
                id: index as u64 + 1,
                index,
                kind: MaskItemKind::Component {
                    source: component,
                    op: MaskOp::Add,
                    opacity: 1.0,
                },
            },
        })
        .unwrap();
    }
    let mut saved = group(&mut s, vec![internal, consumer]);
    assert!(saved.detach_external_mask_targets());
    let package = SmartMaterial {
        format: SmartMaterial::FORMAT.into(),
        version: 1,
        name: "Linked".into(),
        group: saved,
        assets: vec![AssetRef {
            id: 42,
            relative_path: "assets/mask.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
    };
    let package: SmartMaterial =
        serde_json::from_slice(&serde_json::to_vec(&package).unwrap()).unwrap();
    package.validate().unwrap();
    s.dispatch(request(&package, None)).unwrap();
    s.complete_group_import(ImportToken(9), &[(42, source)].into())
        .unwrap();
    let doc = &s.layer_document().unwrap().layers;
    let inserted = doc
        .layer(LayerId(s.view_state().selected_layer.unwrap().0))
        .unwrap();
    let layers = children(inserted);
    let items = &layers[1].mask.as_ref().unwrap().items;
    assert_ne!(layers[0].id, LayerId(internal.0));
    assert_eq!(items[1].kind.layer_target(), Some(layers[0].id));
    let dangling = items[2].kind.layer_target().unwrap();
    assert!(doc.layer(dangling).is_none());
    assert!(solid(&mut s).0 > dangling.0);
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
fn smart_material_preserves_surface_placement_and_mask_items() {
    let mut s = session(1024);
    let source = photo(32, 2);
    let token = ImportToken(3);
    s.dispatch(CommandRequest::AddMaterialLayer {
        token,
        source: OpaqueLocator("wood".into()),
    })
    .unwrap();
    s.complete_layer_material_import(token, source.clone())
        .unwrap();
    let node = s.view_state().selected_layer.unwrap();
    let placement = Placement {
        mode: PlacementMode::Freeform,
        scale: [2., 3.],
        offset: [0.25, -1.],
        rotation: 30.,
        ..Default::default()
    };
    s.dispatch(CommandRequest::SetParameter {
        address: ParameterAddress {
            node,
            parameter: ParameterId::LayerPlacement,
        },
        value: ParameterValue::Placement(placement),
        gesture: None,
    })
    .unwrap();
    let channels = LayerChannels {
        enabled: [true, false, true, true, false, true],
        metallic: [0.1, 0.9],
        ..Default::default()
    };
    s.dispatch(CommandRequest::SetParameter {
        address: ParameterAddress {
            node,
            parameter: ParameterId::LayerChannels,
        },
        value: ParameterValue::LayerChannels(channels),
        gesture: None,
    })
    .unwrap();
    s.dispatch(CommandRequest::SetLayerTag {
        node,
        tag: Some(TagColour::Orange),
    })
    .unwrap();
    let projection = MaskItemKind::Modifier(MaskModifier::Projection {
        scale: [4., 1.],
        offset: [0.1, 0.],
        rotation: -45.,
    });
    let mask_items = [
        MaskItemKind::Component {
            source: MaskComponent::Height,
            op: MaskOp::Normal,
            opacity: 1.,
        },
        projection,
        MaskItemKind::Component {
            source: MaskComponent::PositionGradient {
                angle: 30.0,
                offset: 0.1,
                softness: 0.8,
                mirror: true,
            },
            op: MaskOp::Multiply,
            opacity: 0.7,
        },
        MaskItemKind::Component {
            source: MaskComponent::NormalDirection {
                angle: 110.0,
                tilt: 25.0,
                softness: 0.2,
            },
            op: MaskOp::Max,
            opacity: 0.4,
        },
        MaskItemKind::Modifier(MaskModifier::GradientRemap {
            stops: vec![GradientStop::new(0.0, 1.0), GradientStop::new(1.0, 0.0)],
        }),
        MaskItemKind::Modifier(MaskModifier::Distort {
            strength: 0.04,
            scale: 8,
            seed: 123,
            kind: NoiseKind::Perlin,
        }),
    ];
    for (index, kind) in mask_items.iter().cloned().enumerate() {
        s.dispatch(CommandRequest::EditMaskItem {
            node,
            edit: MaskItemEdit::Add {
                id: index as u64 + 1,
                index,
                kind,
            },
        })
        .unwrap();
    }
    let package = SmartMaterial {
        format: SmartMaterial::FORMAT.into(),
        version: 1,
        name: "Wood patch".into(),
        group: group(&mut s, vec![node]),
        assets: vec![AssetRef {
            id: 42,
            relative_path: "assets/wood.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
    };
    let stored: SmartMaterial =
        serde_json::from_slice(&serde_json::to_vec(&package).unwrap()).unwrap();
    stored.validate().unwrap();
    let mut destination = session(2048);
    destination.dispatch(request(&stored, None)).unwrap();
    destination
        .complete_group_import(ImportToken(9), &BTreeMap::from([(42, source)]))
        .unwrap();
    let layer = &children(&destination.layer_document().unwrap().layers.layers[0])[0];
    assert_eq!(layer.placement, placement);
    assert_eq!(layer.channels, channels);
    assert_eq!(layer.tag, Some(TagColour::Orange));
    assert_eq!(
        layer
            .mask
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|item| &item.kind)
            .collect::<Vec<_>>(),
        mask_items.iter().collect::<Vec<_>>(),
    );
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
