use super::*;

#[test]
fn f20_builtin_masks_replace_or_add_with_one_undo() {
    let mut s = Session::new();
    s.dispatch(CommandRequest::NewMix {
        base: Some(SolidValues::default()),
        extent: texelith_core::Extent::square(1024),
    })
    .unwrap();
    s.dispatch(CommandRequest::AddMaterialSolid {
        values: Default::default(),
    })
    .unwrap();
    let node = s.view_state().selected_layer.unwrap();
    for preset in builtins() {
        let before = s.layer_document().unwrap().clone();
        let count = s.history().undo_entries;
        let request = CommandRequest::LoadMaskPreset {
            node,
            token: ImportToken(9),
            mask: Box::new(preset.clone()),
            files: Default::default(),
        };
        s.dispatch(request.clone()).unwrap();
        assert_eq!(s.history().undo_entries, count + 1);
        let installed = s
            .layer_document()
            .unwrap()
            .layers
            .layer(LayerId(node.0))
            .unwrap()
            .mask
            .as_ref()
            .unwrap();
        assert_eq!(installed.items.len(), preset.items.len());
        s.dispatch(CommandRequest::Undo).unwrap();
        assert_eq!(s.layer_document(), Some(&before));
        s.dispatch(request).unwrap();
    }
}

#[test]
fn f20_mask_package_verifies_copied_image_and_detaches_layer_references() {
    let root_fixture = crate::test_support::unique_temp_dir("mask-presets");
    let root = root_fixture.path().to_path_buf();
    let path = root.join("mask.png");
    use texelith_io::encoders::*;
    fs::write(
        &path,
        encode_png16(
            2,
            1,
            PngChannels::Scalar,
            PngColorIntent::Linear,
            &[0, 65535],
        )
        .unwrap(),
    )
    .unwrap();
    let source = crate::material_ui::decode_source(
        &path,
        crate::material_ui::ImportKind::Height,
        NormalConvention::OpenGl,
        true,
    )
    .unwrap()
    .descriptor;
    let mut mask = builtins()[3].clone();
    let component = |id, source| {
        MaskItem::new(
            id,
            MaskItemKind::Component {
                source,
                op: MaskOp::Normal,
                opacity: 1.,
            },
        )
    };
    mask.items.push(component(
        55,
        MaskComponent::TextureMap {
            image: ImageSource {
                node: NodeId(74),
                source: source.clone(),
            },
            channel: MaskChannel::Red,
            tiling: 1,
            offset: [0., 0.],
            library: false,
            adjustments: Default::default(),
        },
    ));
    mask.items.push(component(
        56,
        MaskComponent::Layer {
            layer: LayerId(123),
            channel: LayerMaskChannel::Height,
            adjustments: Default::default(),
        },
    ));
    mask.detach_layer_targets();
    let folder = root.join("test.texelith-mask");
    let save = Save {
        root,
        name: "test".into(),
        sources: vec![path.clone()],
        manifest: Manifest {
            version: 1,
            mask: mask.clone(),
            assets: vec![AssetRef {
                id: 1,
                relative_path: "assets/mask.png".into(),
                decoded_hash: source.content_hash,
                interpretation: source.interpretation,
            }],
        },
    };
    save.write().unwrap();
    fs::remove_file(path).unwrap();
    let loaded = load(&folder).unwrap();
    assert_eq!(loaded.mask, mask);
    assert!(!loaded.mask.items.last().unwrap().enabled);
    assert_eq!(loaded.files[&1].0, source);
    let mut session = Session::new();
    session
        .dispatch(CommandRequest::NewMix {
            base: Some(SolidValues::default()),
            extent: texelith_core::Extent::square(1024),
        })
        .unwrap();
    session
        .dispatch(CommandRequest::AddMaterialSolid {
            values: Default::default(),
        })
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    let previous = session.layer_document().unwrap().clone();
    let token = ImportToken(45);
    let files = BTreeMap::from([(
        1,
        GroupAssetFile {
            source: OpaqueLocator("packaged image".into()),
            expected: source.clone(),
            convention: NormalConvention::OpenGl,
        },
    )]);
    let request = session
        .dispatch(CommandRequest::LoadMaskPreset {
            node,
            token,
            files,
            mask: Box::new(loaded.mask),
        })
        .unwrap();
    assert!(matches!(
        request.effects.as_slice(),
        [Effect::LoadGroupAssets { .. }]
    ));
    assert_eq!(session.layer_document(), Some(&previous));
    session
        .complete_group_import(token, &BTreeMap::from([(1, source.clone())]))
        .unwrap();
    let installed = session.layer_document().unwrap().layers.layers[0]
        .mask
        .as_ref()
        .unwrap();
    assert_eq!(installed.images().next().unwrap().source, source);
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(session.layer_document(), Some(&previous));
    fs::write(folder.join("assets/mask.png"), b"damaged").unwrap();
    assert!(load(&folder).is_err());
}
