use std::collections::HashSet;
use texelith_core::{
    Brush, BrushSample, CommandId, CommandRequest, Effect, GestureId, ImportToken,
    MATERIAL_PARAMETER_DESCRIPTORS, MapKind, MaskMode, MaskSource, NodeId, OpaqueLocator,
    ParameterAddress, ParameterId, ParameterValue, PayloadSchema, StrokeId, command_descriptors,
};

#[test]
fn solid_mix_from_creation_through_edits_and_project_reopen() {
    use texelith_core::*;
    let mut session = Session::new();
    let base = SolidValues {
        albedo: [0.43, 0.48, 0.51],
        roughness: 0.6,
        metallic: 0.,
        height: 0.5,
    };
    let default: CommandRequest = serde_json::from_value(serde_json::json!({
        "id": "document.new_mix", "payload": { "base": base }
    }))
    .unwrap();
    assert_eq!(
        default,
        CommandRequest::NewMix {
            base: Some(base),
            extent: Extent::square(2048),
        }
    );
    assert_eq!(
        serde_json::to_value(default).unwrap()["payload"]["extent"],
        2048
    );
    for extent in [1024, 2048, 4096].map(Extent::square) {
        session
            .dispatch(CommandRequest::NewMix {
                base: Some(base),
                extent,
            })
            .unwrap();
        let graph = session.snapshot().unwrap().graph;
        for output in graph.material_outputs().unwrap().values() {
            assert_eq!(graph.material_output_extent(*output).unwrap(), extent);
        }
        assert_eq!(session.view_state().workspace, WorkspaceMode::Mix);
        assert_eq!(session.history().undo_entries, 0);
        assert!(session.layer_document().unwrap().layers.is_empty());
        session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    }
    let snapshot = session.snapshot().unwrap();
    assert!(
        session
            .dispatch(CommandRequest::NewMix {
                base: Some(base),
                extent: Extent::square(512),
            })
            .is_err()
    );
    assert_eq!(snapshot, session.snapshot().unwrap());
    session
        .dispatch(CommandRequest::AddMaterialSolid { values: base })
        .unwrap();
    let layer = session.view_state().selected_layer.unwrap();
    session
        .dispatch(CommandRequest::AddMask { node: layer })
        .unwrap();
    session
        .dispatch(CommandRequest::GroupLayers { nodes: vec![layer] })
        .unwrap();
    let template = session
        .layer_document()
        .unwrap()
        .layers
        .layers
        .iter()
        .find(|layer| matches!(layer.kind, LayerKind::Group { .. }))
        .unwrap()
        .clone();
    session
        .dispatch(CommandRequest::InsertGroup {
            token: ImportToken(27),
            group: Box::new(template),
            assets: vec![],
            files: Default::default(),
            above: None,
        })
        .unwrap();
    let (node, _) = session.layer_document().unwrap().base_solid().unwrap();
    let address = ParameterAddress {
        node,
        parameter: ParameterId::BaseSolid,
    };
    let gesture = GestureId(3);
    let previous = session.history().undo_entries;
    session
        .dispatch(CommandRequest::BeginGesture { address, gesture })
        .unwrap();
    let edited = SolidValues {
        albedo: [0.1, 0.2, 0.7],
        roughness: 0.2,
        ..base
    };
    for values in [
        SolidValues {
            roughness: 0.4,
            ..base
        },
        edited,
    ] {
        session
            .dispatch(CommandRequest::SetBaseSolid {
                values,
                gesture: Some(gesture),
            })
            .unwrap();
    }
    session
        .dispatch(CommandRequest::CommitGesture { gesture })
        .unwrap();
    assert_eq!(session.history().undo_entries, previous + 1);
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(
        session.layer_document().unwrap().base_solid(),
        Some((node, base))
    );
    session.dispatch(CommandRequest::Redo).unwrap();
    let document = session.layer_document().unwrap();
    assert_eq!(document.base_solid(), Some((node, edited)));
    let graph = session.snapshot().unwrap().graph;
    let export = BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(&graph, &[])
        .unwrap();
    let saved = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: DocumentKind::Mix,
        graph: document.base.clone(),
        layers: document.layers.clone(),
        model: None,
        assets: vec![],
        export,
        view: session.view_state().clone().into(),
    };
    let bytes = serde_json::to_vec(&saved).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("placeholder"));
    let loaded = validate_project(serde_json::from_slice(&bytes).unwrap()).unwrap();
    assert_eq!(loaded.document(), &saved);
    assert_eq!(loaded.graph(), &graph);
}

#[test]
fn rectangle_mix_keeps_its_extent_in_the_graph_project_and_export_plan() {
    use texelith_core::*;

    for long in [1024, 2048, 4096] {
        for ratio in [2, 4, 8] {
            for (width, height) in [(long, long / ratio), (long / ratio, long)] {
                let extent = Extent { width, height };
                let payload = serde_json::json!({
                    "id": "document.new_mix", "payload": { "extent": extent }
                });
                let request = serde_json::from_value(payload.clone()).unwrap();
                assert_eq!(serde_json::to_value(&request).unwrap(), payload);
                let mut session = Session::new();
                session.dispatch(request).unwrap();
                session
                    .dispatch(CommandRequest::AddMaterialSolid {
                        values: SolidValues::default(),
                    })
                    .unwrap();

                let graph = session.snapshot().unwrap().graph;
                for output in graph.material_outputs().unwrap().values() {
                    assert_eq!(graph.material_output_extent(*output).unwrap(), extent);
                }
                let mut export = BuiltinExportPresets
                    .find("unreal-v1", 1)
                    .unwrap()
                    .bind(&graph, &[])
                    .unwrap();
                export.size = SizePolicy::Keep;
                assert_eq!(export.source_extent, extent);
                validate_export_for_graph(&export, &graph).unwrap();

                let document = session.layer_document().unwrap();
                let saved = ProjectFile {
                    format: "texelith.project".into(),
                    schema_version: PROJECT_SCHEMA_VERSION,
                    kind: DocumentKind::Mix,
                    graph: document.base.clone(),
                    layers: document.layers.clone(),
                    model: None,
                    assets: vec![],
                    export,
                    view: session.view_state().clone().into(),
                };
                let bytes = serde_json::to_vec(&saved).unwrap();
                let loaded = validate_project(serde_json::from_slice(&bytes).unwrap()).unwrap();
                assert_eq!(loaded.graph(), &graph);
                assert_eq!(loaded.document(), &saved);
            }
        }
    }

    let mut session = Session::new();
    assert!(
        session
            .dispatch(CommandRequest::NewMix {
                base: None,
                extent: Extent {
                    width: 1024,
                    height: 341,
                },
            })
            .is_err()
    );
}

#[test]
fn empty_mix_base_follows_layer_order_and_survives_reopen() {
    use texelith_core::*;
    let mut session = Session::new();
    let request = serde_json::from_value(serde_json::json!({
        "id": "document.new_mix", "payload": { "extent": 1024 }
    }))
    .unwrap();
    session.dispatch(request).unwrap();
    let doc = session.layer_document().unwrap();
    assert!(doc.has_mix_placeholder());
    assert!(doc.layers.is_empty());
    assert!(doc.base_solid().is_none());
    assert_eq!(session.view_state().mesh, PreviewMesh::Plane);
    let camera = session.view_state().camera;
    assert_eq!(camera.yaw, 0.);
    assert_eq!(camera.pitch, 35_f32.to_radians());
    assert_eq!(camera.target, [0.; 3]);

    session
        .dispatch(CommandRequest::SetMesh {
            mesh: PreviewMesh::Sphere,
        })
        .unwrap();
    assert_eq!(session.view_state().camera.yaw, 30_f32.to_radians());
    assert_eq!(session.view_state().camera.pitch, 20_f32.to_radians());
    session
        .dispatch(CommandRequest::SetMesh {
            mesh: PreviewMesh::Plane,
        })
        .unwrap();
    assert_eq!(session.view_state().camera, camera);

    let add = |session: &mut Session| {
        session
            .dispatch(CommandRequest::AddMaterialSolid {
                values: SolidValues::default(),
            })
            .unwrap();
        session.view_state().selected_layer.unwrap()
    };
    let bottom = add(&mut session);
    let top = add(&mut session);
    let assert_base = |session: &Session, base: NodeId, above: Option<NodeId>| {
        assert_eq!(
            session.layer_document().unwrap().mix_base_layer(),
            Some(LayerId(base.0))
        );
        let graph = session.snapshot().unwrap().graph;
        assert!(matches!(
            graph.material_node(base).unwrap().params,
            MaterialNodeParams::MaterialLayer {
                full_coverage: true,
                ..
            }
        ));
        if let Some(above) = above {
            assert!(matches!(
                graph.material_node(above).unwrap().params,
                MaterialNodeParams::MaterialLayer {
                    full_coverage: false,
                    ..
                }
            ));
        }
    };
    session
        .dispatch(CommandRequest::AddMask { node: bottom })
        .unwrap();
    session
        .dispatch(CommandRequest::SetMaskSource {
            node: bottom,
            source: MaskSource::Noise,
        })
        .unwrap();
    session
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node: bottom,
                parameter: ParameterId::LayerOpacity,
            },
            value: ParameterValue::Float(0.25),
            gesture: None,
        })
        .unwrap();
    assert_base(&session, bottom, Some(top));
    let before = session.history().undo_entries;
    session
        .dispatch(CommandRequest::MoveLayer {
            node: top,
            index: 0,
        })
        .unwrap();
    assert_eq!(session.history().undo_entries, before + 1);
    assert_base(&session, top, Some(bottom));
    let doc = session.layer_document().unwrap();
    let promoted = doc.layers.layer(LayerId(bottom.0)).unwrap();
    assert_eq!(promoted.opacity, 0.25);
    assert!(promoted.mask.is_some());
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_base(&session, bottom, Some(top));
    session
        .dispatch(CommandRequest::RemoveLayer { node: bottom })
        .unwrap();
    assert_eq!(session.history().undo_entries, before + 1);
    assert_base(&session, top, None);
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_base(&session, bottom, Some(top));

    let graph = session.snapshot().unwrap().graph;
    let doc = session.layer_document().unwrap();
    let saved = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: DocumentKind::Mix,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        assets: vec![],
        export: BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&graph, &[])
            .unwrap(),
        view: session.view_state().clone().into(),
    };
    let loaded =
        validate_project(serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap())
            .unwrap();
    assert_eq!(loaded.graph(), &graph);
    assert_eq!(loaded.document(), &saved);
}

#[test]
fn first_imported_set_covers_the_solid_base_and_later_sets_keep_their_height_blend() {
    use texelith_core::*;
    let mut session = Session::new();
    session
        .dispatch(CommandRequest::NewMix {
            base: Some(SolidValues::default()),
            extent: texelith_core::Extent::square(1024),
        })
        .unwrap();
    let maps = SurfaceMaps {
        albedo: Some(SourceDescriptor {
            content_hash: [17; 32],
            extent: Extent::new(16, 16).unwrap(),
            interpretation: InputInterpretation::SrgbPhoto,
        }),
        ..Default::default()
    };
    for (token, blend) in [(ImportToken(4), false), (ImportToken(5), true)] {
        let files = maps
            .try_map(|_, _| Ok::<_, ()>(OpaqueLocator("image".into())))
            .unwrap();
        session
            .dispatch(CommandRequest::AddMaterialSet {
                token,
                files: Box::new(files),
            })
            .unwrap();
        session
            .complete_material_set_import(token, maps.clone())
            .unwrap();
        let node = session.view_state().selected_layer.unwrap();
        let layer = session
            .layer_document()
            .unwrap()
            .layers
            .layer(LayerId(node.0))
            .unwrap();
        assert_eq!(layer.opacity, 1.);
        assert!(
            matches!(&layer.kind, LayerKind::Material { height_blend, .. } if height_blend.enabled == blend)
        );
    }
}

#[test]
fn workspace_is_view_only_and_round_trips_in_project_files() {
    use texelith_core::*;
    let source = SourceDescriptor {
        content_hash: [21; 32],
        extent: Extent::new(16, 16).unwrap(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let graph = material_from_source(source.clone()).unwrap();
    let export = BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(&graph, &[])
        .unwrap();
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 7,
        graph: graph.clone(),
    });
    let history = session.history();
    let revision = session.document_revision();
    session
        .dispatch(CommandRequest::SetWorkspace {
            mode: WorkspaceMode::Tile,
        })
        .unwrap();
    assert_eq!(session.history(), history);
    assert_eq!(session.document_revision(), revision);
    assert_eq!(session.snapshot().unwrap().generation, 7);
    let file = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 1,
        kind: texelith_core::DocumentKind::Material,
        graph: graph.into(),
        layers: LayerDoc::default(),
        model: None,
        assets: vec![AssetRef {
            id: 1,
            relative_path: "source.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
        export,
        view: session.view_state().clone().into(),
    };
    let mut json = serde_json::to_value(file).unwrap();
    for expected in [WorkspaceMode::Tile, WorkspaceMode::Generate] {
        let file = validate_project(serde_json::from_value(json.clone()).unwrap()).unwrap();
        let mut opened = Session::new();
        let token = ProjectOpenToken(1);
        opened.begin_project_open(token).unwrap();
        opened.complete_project_open(token, file).unwrap();
        assert_eq!(opened.view_state().workspace, expected);
        json["view"].as_object_mut().unwrap().remove("workspace");
    }
}

#[test]
fn descriptors_and_request_payloads_have_a_one_to_one_mapping() {
    let address = ParameterAddress {
        node: NodeId(2),
        parameter: ParameterId::Gamma,
    };
    let requests = [
        (
            CommandRequest::SendToMix {},
            "document.send_to_mix",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::NewMix {
                base: Default::default(),
                extent: texelith_core::Extent::square(2048),
            },
            "document.new_mix",
            PayloadSchema::NewMix,
        ),
        (
            CommandRequest::NewModel {
                mesh: OpaqueLocator("mesh".into()),
                extent: texelith_core::Extent::new(2048, 1024).unwrap(),
            },
            "document.new_model",
            PayloadSchema::NewModel,
        ),
        (
            CommandRequest::SetModelBinding {
                binding: Box::new(texelith_core::ModelBinding {
                    mesh: texelith_core::MeshAssetRef {
                        relative_path: "mesh.obj".into(),
                        content_hash: [1; 32],
                    },
                    extent: texelith_core::Extent::new(2048, 1024).unwrap(),
                    texture_set: 0,
                    mesh_maps: Default::default(),
                }),
            },
            "document.set_model_binding",
            PayloadSchema::ModelBinding,
        ),
        (
            CommandRequest::SetBaseSolid {
                values: Default::default(),
                gesture: None,
            },
            "material.set_base_solid",
            PayloadSchema::BaseSolid,
        ),
        (
            CommandRequest::InsertGroup {
                token: ImportToken(1),
                group: Box::new(texelith_core::Layer {
                    id: texelith_core::LayerId(1),
                    placement: Default::default(),
                    channels: Default::default(),
                    tag: None,
                    ordinal: 1,
                    name: None,
                    visible: true,
                    opacity: 1.,
                    clip_to_below: false,
                    blend: texelith_core::LayerBlend::Normal,
                    extent: texelith_core::Extent::new(32, 32).unwrap(),
                    kind: texelith_core::LayerKind::Group { children: vec![] },
                    mask: None,
                }),
                assets: vec![],
                files: Default::default(),
                above: None,
            },
            "layer.insert_group",
            PayloadSchema::InsertGroup,
        ),
        (
            CommandRequest::AddMaterialSet {
                token: ImportToken(1),
                files: Default::default(),
            },
            "layer.add_material_set",
            PayloadSchema::MaterialSet,
        ),
        (
            CommandRequest::AddMaterialSolid {
                values: Default::default(),
            },
            "layer.add_material_solid",
            PayloadSchema::SolidValues,
        ),
        (
            CommandRequest::AddMaterialNoise {
                values: Default::default(),
            },
            "layer.add_material_noise",
            PayloadSchema::NoiseSurface,
        ),
        (
            CommandRequest::AddMaterialLiquid {
                values: Default::default(),
            },
            "layer.add_material_liquid",
            PayloadSchema::LiquidSurface,
        ),
        (
            CommandRequest::UpdateMaterialSet {
                node: NodeId(1),
                token: ImportToken(1),
                files: Default::default(),
            },
            "layer.update_material_set",
            PayloadSchema::MaterialSet,
        ),
        (
            CommandRequest::ReplaceMaterialMap {
                node: NodeId(1),
                channel: texelith_core::OutputPort::Height,
                token: ImportToken(1),
                source: OpaqueLocator("height".into()),
            },
            "layer.replace_material_map",
            PayloadSchema::MaterialMap,
        ),
        (
            CommandRequest::AddMask { node: NodeId(2) },
            "layer.add_mask",
            PayloadSchema::Layer,
        ),
        (
            CommandRequest::RemoveMask { node: NodeId(2) },
            "layer.remove_mask",
            PayloadSchema::Layer,
        ),
        (
            CommandRequest::SetMaskSource {
                node: NodeId(2),
                source: MaskSource::Height,
            },
            "layer.set_mask_source",
            PayloadSchema::MaskSource,
        ),
        (
            CommandRequest::EditMaskItem {
                node: NodeId(1),
                edit: texelith_core::MaskItemEdit::Enable {
                    id: 4,
                    enabled: false,
                },
            },
            "mask.edit_item",
            PayloadSchema::MaskItemEdit,
        ),
        (
            CommandRequest::AddMaterialLayer {
                token: ImportToken(4),
                source: OpaqueLocator("layer-photo".into()),
            },
            "layer.add_material",
            PayloadSchema::Import,
        ),
        (
            CommandRequest::ReplaceMaterialPhoto {
                node: NodeId(2),
                token: ImportToken(5),
                source: OpaqueLocator("replacement-photo".into()),
            },
            "layer.replace_material_photo",
            PayloadSchema::LayerImport,
        ),
        (
            CommandRequest::AddDecalLayer {
                token: ImportToken(2),
                source: OpaqueLocator("decal-token".into()),
            },
            "layer.add_decal",
            PayloadSchema::Import,
        ),
        (
            CommandRequest::ReplaceDecalImage {
                node: NodeId(2),
                token: ImportToken(3),
                source: OpaqueLocator("replacement-decal-token".into()),
            },
            "layer.replace_decal_image",
            PayloadSchema::LayerImport,
        ),
        (
            CommandRequest::AddPaintLayer {},
            "layer.add_paint",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::RemoveLayer { node: NodeId(2) },
            "layer.remove",
            PayloadSchema::Layer,
        ),
        (
            CommandRequest::MoveLayer {
                node: NodeId(2),
                index: 0,
            },
            "layer.move",
            PayloadSchema::LayerMove,
        ),
        (
            CommandRequest::GroupLayers {
                nodes: vec![NodeId(2)],
            },
            "layer.group",
            PayloadSchema::LayerList,
        ),
        (
            CommandRequest::UngroupLayer { node: NodeId(2) },
            "layer.ungroup",
            PayloadSchema::Layer,
        ),
        (
            CommandRequest::SetLayerTag {
                node: NodeId(2),
                tag: Some(texelith_core::TagColour::Teal),
            },
            "layer.set_tag",
            PayloadSchema::LayerTag,
        ),
        (
            CommandRequest::RenameLayer {
                node: NodeId(2),
                name: "Stone".into(),
            },
            "layer.rename",
            PayloadSchema::LayerName,
        ),
        (
            CommandRequest::DuplicateLayer { node: NodeId(2) },
            "layer.duplicate",
            PayloadSchema::Layer,
        ),
        (
            CommandRequest::SetClip {
                node: NodeId(2),
                clip: true,
            },
            "layer.set_clip",
            PayloadSchema::LayerClip,
        ),
        (
            CommandRequest::SelectLayer { node: None },
            "layer.select",
            PayloadSchema::LayerSelection,
        ),
        (
            CommandRequest::BeginPaintStroke {
                node: NodeId(2),
                stroke_id: StrokeId(6),
                brush: Brush {
                    radius: 0.2,
                    hardness: 0.5,
                    opacity: 1.0,
                    mode: MaskMode::Replace,
                    dynamics: Default::default(),
                },
                paint: texelith_core::PaintValues {
                    height: Some(0.5),
                    ..Default::default()
                },
                erase: false,
                clone: None,
                sample: BrushSample {
                    uv: [0.2; 2],
                    pressure: 1.0,
                },
            },
            "layer.begin_paint_stroke",
            PayloadSchema::BeginPaintStroke,
        ),
        (
            CommandRequest::NewFromImage {
                token: ImportToken(1),
                source: OpaqueLocator("source-token".into()),
            },
            "document.new_from_image",
            PayloadSchema::Import,
        ),
        (
            CommandRequest::SetParameter {
                address,
                value: ParameterValue::Float(2.0),
                gesture: Some(GestureId(5)),
            },
            "node.set_parameter",
            PayloadSchema::Parameter {
                parameters: &MATERIAL_PARAMETER_DESCRIPTORS,
            },
        ),
        (
            CommandRequest::BeginGesture {
                gesture: GestureId(5),
                address,
            },
            "edit.begin_gesture",
            PayloadSchema::BeginGesture,
        ),
        (
            CommandRequest::CommitGesture {
                gesture: GestureId(5),
            },
            "edit.commit_gesture",
            PayloadSchema::Gesture,
        ),
        (
            CommandRequest::CancelGesture {
                gesture: GestureId(5),
            },
            "edit.cancel_gesture",
            PayloadSchema::Gesture,
        ),
        (
            CommandRequest::BeginStroke {
                node: NodeId(4),
                stroke_id: StrokeId(6),
                brush: Brush {
                    radius: 0.2,
                    hardness: 0.5,
                    opacity: 0.75,
                    mode: MaskMode::Add,
                    dynamics: Default::default(),
                },
                sample: BrushSample {
                    uv: [0.1, 0.5],
                    pressure: 1.0,
                },
            },
            "mask.begin_stroke",
            PayloadSchema::BeginStroke,
        ),
        (
            CommandRequest::BeginMaskStroke {
                node: NodeId(2),
                item: 3,
                stroke_id: StrokeId(7),
                brush: Brush {
                    radius: 0.2,
                    hardness: 0.5,
                    opacity: 1.0,
                    mode: MaskMode::Add,
                    dynamics: Default::default(),
                },
                erase: true,
                sample: BrushSample {
                    uv: [0.4, 0.5],
                    pressure: 1.0,
                },
            },
            "mask.begin_paint_stroke",
            PayloadSchema::BeginMaskStroke,
        ),
        (
            CommandRequest::AppendStroke {
                stroke_id: StrokeId(6),
                samples: vec![BrushSample {
                    uv: [0.3, 0.5],
                    pressure: 0.5,
                }],
            },
            "mask.append_stroke",
            PayloadSchema::AppendStroke,
        ),
        (
            CommandRequest::CommitStroke {
                stroke_id: StrokeId(6),
            },
            "mask.commit_stroke",
            PayloadSchema::Stroke,
        ),
        (
            CommandRequest::CancelStroke {
                stroke_id: StrokeId(6),
            },
            "mask.cancel_stroke",
            PayloadSchema::Stroke,
        ),
        (CommandRequest::Undo, "edit.undo", PayloadSchema::Empty),
        (CommandRequest::Redo, "edit.redo", PayloadSchema::Empty),
        (
            CommandRequest::SelectOutput { output: NodeId(3) },
            "view.select_output",
            PayloadSchema::Output,
        ),
        (
            CommandRequest::SelectMap { map: MapKind::Edge },
            "material.select_map",
            PayloadSchema::Map,
        ),
        (
            CommandRequest::SavePng {
                destination: OpaqueLocator("destination-token".into()),
                map: MapKind::Normal,
            },
            "image.save_png",
            PayloadSchema::Export,
        ),
        (
            CommandRequest::SetVisible {
                map: MapKind::Height,
                visible: false,
            },
            "material.set_visible",
            PayloadSchema::MapVisible,
        ),
        (
            CommandRequest::SetLocked {
                map: MapKind::Height,
                locked: true,
            },
            "material.set_locked",
            PayloadSchema::MapLocked,
        ),
        (
            CommandRequest::SetWorkspace {
                mode: texelith_core::WorkspaceMode::Paint,
            },
            "view.set_workspace",
            PayloadSchema::WorkspaceMode,
        ),
        (
            CommandRequest::SetMode {
                mode: Default::default(),
            },
            "view.set_mode",
            PayloadSchema::ViewMode,
        ),
        (
            CommandRequest::SetMesh {
                mesh: Default::default(),
            },
            "view.set_mesh",
            PayloadSchema::ViewMesh,
        ),
        (
            CommandRequest::SetLight {
                light: Default::default(),
            },
            "view.set_light",
            PayloadSchema::ViewLight,
        ),
        (
            CommandRequest::SetTiles {
                tiles: Default::default(),
            },
            "view.set_tiles",
            PayloadSchema::ViewTiles,
        ),
        (
            CommandRequest::SetPom {
                pom: Default::default(),
            },
            "view.set_pom",
            PayloadSchema::ViewPom,
        ),
        (
            CommandRequest::SetDisplacement {
                displacement: Default::default(),
            },
            "view.set_displacement",
            PayloadSchema::ViewDisplacement,
        ),
        (
            CommandRequest::SetPreviewSetup {
                setup: Default::default(),
            },
            "view.set_setup",
            PayloadSchema::ViewSetup,
        ),
        (
            CommandRequest::SetCamera {
                camera: Default::default(),
            },
            "view.set_camera",
            PayloadSchema::ViewCamera,
        ),
        (
            CommandRequest::CaptureA {},
            "view.capture_a",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::CaptureB {},
            "view.capture_b",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::SetSplit { fraction: 0.5 },
            "view.set_split",
            PayloadSchema::ViewSplit,
        ),
        (
            CommandRequest::SetExportSettings {
                settings: texelith_core::ExportPlan {
                    source_extent: texelith_core::Extent {
                        width: 1,
                        height: 1,
                    },
                    size: texelith_core::SizePolicy::Keep,
                    padding: texelith_core::Boundary::Repeat,
                    displacement: texelith_core::DisplacementSettings::default(),
                    naming: "{name}".into(),
                    profile: texelith_core::EngineProfile {
                        id: "custom".into(),
                        revision: 1,
                        engine_safe_srgb: false,
                        normal_convention: texelith_core::NormalConvention::OpenGl,
                    },
                    outputs: vec![texelith_core::ExportOutput {
                        name: "data".into(),
                        format: texelith_core::ExportFormat::Png8,
                        channels: vec![texelith_core::ChannelSpec {
                            source: texelith_core::ChannelSource::Constant(1.0),
                            invert: false,
                            transfer: texelith_core::Transfer::Linear,
                        }],
                        normal_has_negative_z: false,
                        quantization: None,
                        import_hints: None,
                    }],
                },
            },
            "export.set_settings",
            PayloadSchema::ExportSettings,
        ),
        (
            CommandRequest::RequestExport {},
            "export.request",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::BatchStart {},
            "batch.start",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::BatchCancel {},
            "batch.cancel",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::BatchRetryFailed {},
            "batch.retry_failed",
            PayloadSchema::Empty,
        ),
        (
            CommandRequest::OpenProject {
                token: texelith_core::ProjectOpenToken(84),
                source: OpaqueLocator("project-token".into()),
            },
            "project.open",
            PayloadSchema::ProjectOpen,
        ),
        (
            CommandRequest::ConfigureMaterial {
                seamless: true,
                painted_mask: false,
            },
            "material.configure",
            PayloadSchema::MaterialOptions,
        ),
        (
            CommandRequest::SetMaterialIntent {
                intent: texelith_core::MaterialIntent::UvTexture,
            },
            "material.set_intent",
            PayloadSchema::MaterialIntent,
        ),
        (
            CommandRequest::InspectSeams { enabled: true },
            "view.inspect_seams",
            PayloadSchema::Toggle,
        ),
        (
            CommandRequest::CancelExport { job_id: 82 },
            "export.cancel",
            PayloadSchema::ExportJob,
        ),
        (
            CommandRequest::SaveExportPreset {
                destination: OpaqueLocator("presets-token".into()),
                preset: texelith_core::ExportPresetTable::presets(
                    &texelith_core::BuiltinExportPresets,
                )[0]
                .clone(),
            },
            "export.save_preset",
            PayloadSchema::ExportPreset,
        ),
    ];
    let requests = requests
        .into_iter()
        .chain([
            (
                CommandRequest::SaveProject {
                    destination: OpaqueLocator("save".into()),
                },
                "project.save",
                PayloadSchema::ProjectSave,
            ),
            (
                CommandRequest::SaveProjectAs {
                    destination: OpaqueLocator("save-as".into()),
                },
                "project.save_as",
                PayloadSchema::ProjectSave,
            ),
        ])
        .collect::<Vec<_>>();
    let descriptors = command_descriptors();
    assert_eq!(descriptors.len(), requests.len());
    let mut ids = HashSet::new();
    for (request, stable_id, payload) in requests {
        assert!(ids.insert(request.id()));
        assert_eq!(request.id().as_str(), stable_id);
        let matching: Vec<_> = descriptors
            .iter()
            .filter(|descriptor| descriptor.id == request.id())
            .collect();
        assert_eq!(matching.len(), 1);
        assert_eq!(matching[0].payload, payload);
        assert!(!matching[0].label.is_empty());
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["id"], stable_id);
        if let CommandRequest::BeginPaintStroke {
            node,
            stroke_id,
            brush,
            sample,
            ..
        } = &request
        {
            let mut legacy = value.clone();
            legacy["payload"].as_object_mut().unwrap().remove("clone");
            assert_eq!(
                legacy["payload"].as_object_mut().unwrap().remove("erase"),
                Some(false.into())
            );
            assert_eq!(
                serde_json::from_value::<CommandRequest>(legacy).unwrap(),
                request
            );
            let erase = CommandRequest::BeginPaintStroke {
                node: *node,
                stroke_id: *stroke_id,
                brush: *brush,
                paint: Default::default(),
                erase: true,
                clone: None,
                sample: *sample,
            };
            let encoded = serde_json::to_value(&erase).unwrap();
            assert_eq!(encoded["payload"]["erase"], true);
            assert_eq!(
                serde_json::from_value::<CommandRequest>(encoded).unwrap(),
                erase
            );
            let mut clone = erase;
            if let CommandRequest::BeginPaintStroke { erase, clone, .. } = &mut clone {
                *erase = false;
                *clone = Some(texelith_core::CloneSource {
                    offset: [-0.25, 0.5],
                    mode: texelith_core::CloneMode::Heal,
                });
            }
            assert_eq!(
                serde_json::from_value::<CommandRequest>(serde_json::to_value(&clone).unwrap())
                    .unwrap(),
                clone
            );
        }
        assert_eq!(
            serde_json::from_value::<CommandRequest>(value).unwrap(),
            request
        );
        let descriptor_json = serde_json::to_value(matching[0]).unwrap();
        assert_eq!(descriptor_json["id"], stable_id);
        assert_eq!(
            serde_json::from_value::<CommandId>(descriptor_json["id"].clone()).unwrap(),
            request.id()
        );
    }
    assert!(
        descriptors
            .iter()
            .all(|descriptor| ids.contains(&descriptor.id))
    );
}

#[test]
fn json_routing_rejects_unknown_ids_mismatched_payloads_and_unknown_fields() {
    for bad in [
        r#"{"id":"unknown.command"}"#,
        r#"{"id":"node.set_parameter","payload":{"output":2}}"#,
        r#"{"id":"view.select_output","payload":{"output":2,"unknown":true}}"#,
        r#"{"id":"view.select_output","payload":{"output":2},"unknown":true}"#,
        r#"{"id":"node.set_parameter","payload":{"address":{"node":2,"parameter":"Unknown"},"value":{"Float":1.0}}}"#,
        r#"{"id":"edit.undo","payload":{"output":2}}"#,
    ] {
        assert!(
            serde_json::from_str::<CommandRequest>(bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn effect_dtos_roundtrip_opaque_tokens_without_native_services() {
    let effects = [
        Effect::LoadLayerPhoto {
            token: ImportToken(901),
            source: OpaqueLocator("opaque:layer".into()),
        },
        Effect::LoadImage {
            token: ImportToken(900),
            source: OpaqueLocator("opaque:input/ü".into()),
        },
        Effect::SavePng {
            destination: OpaqueLocator("opaque:output".into()),
            map: MapKind::Height,
            output: NodeId(3),
            generation: 42,
        },
    ];
    for effect in effects {
        let json = serde_json::to_string(&effect).unwrap();
        assert_eq!(serde_json::from_str::<Effect>(&json).unwrap(), effect);
    }
}
