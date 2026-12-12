use texelith_core::*;

fn start_model() -> Session {
    let mut session = Session::new();
    let mesh = OpaqueLocator("locator".into());
    let extent = Extent::new(128, 64).unwrap();
    let request: CommandRequest = serde_json::from_value(serde_json::json!({
        "id": "document.new_model",
        "payload": { "mesh": mesh.0, "extent": { "width": 128, "height": 64 } }
    }))
    .unwrap();
    let pending = session.dispatch(request).unwrap();
    assert_eq!(
        pending.effects,
        [Effect::LoadModel {
            mesh: mesh.clone(),
            extent
        }]
    );
    assert!(!session.has_document());
    session
        .complete_model_import(
            mesh,
            extent,
            MeshAssetRef {
                relative_path: "mesh/cube.obj".into(),
                content_hash: [19; 32],
            },
        )
        .unwrap();
    session
}

fn project(session: &Session) -> ProjectFile {
    let doc = session.layer_document().unwrap();
    let snapshot = session.snapshot().unwrap();
    ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: DocumentKind::Mix,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: doc.model.clone(),
        assets: vec![],
        export: BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&snapshot.graph, &[])
            .unwrap(),
        view: session.view_state().clone().into(),
    }
}

#[test]
fn projected_paint_round_trips_and_uses_one_history_entry_per_stroke() {
    let mut session = start_model();
    session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let node = session.view_state().selected_layer.unwrap();
    let stroke_id = StrokeId(1);
    let before = session.history().undo_entries;
    let sample = BrushSample {
        uv: [0.5, 0.5],
        pressure: 1.,
    };
    session
        .dispatch(CommandRequest::BeginProjectedStroke {
            node,
            item: None,
            stroke_id,
            brush: Brush {
                radius: 0.1,
                hardness: 0.5,
                opacity: 1.,
                mode: MaskMode::Replace,
                dynamics: Default::default(),
            },
            paint: PaintValues {
                color: Some([1., 0., 0.]),
                ..Default::default()
            },
            erase: false,
            footprint: Box::new(ProjectedFootprint::Stamps {
                camera: ProjectionCamera {
                    viewport: Extent::new(640, 480).unwrap(),
                    clip_rows: [
                        [1., 0., 0., 0.],
                        [0., 1., 0., 0.],
                        [0., 0., 1., 0.],
                        [0., 0., 0., 1.],
                    ],
                    eye: [0., 0., 3.],
                },
                stamps: vec![sample],
                facing: true,
            }),
        })
        .unwrap();
    session
        .dispatch(CommandRequest::AppendStroke {
            stroke_id,
            samples: vec![BrushSample {
                uv: [0.58, 0.51],
                pressure: 0.4,
            }],
        })
        .unwrap();
    assert_eq!(session.history().undo_entries, before);
    session
        .dispatch(CommandRequest::CommitStroke { stroke_id })
        .unwrap();
    assert_eq!(session.history().undo_entries, before + 1);
    let painted = session.snapshot().unwrap().graph;
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_ne!(session.snapshot().unwrap().graph, painted);
    session.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(session.snapshot().unwrap().graph, painted);

    let file = serde_json::to_vec(&project(&session)).unwrap();
    let opened = validate_project(serde_json::from_slice(&file).unwrap()).unwrap();
    assert_eq!(opened.graph(), &painted);
    let authored = session.layer_document().unwrap();
    assert_eq!(opened.document().layers, authored.layers);
    assert_eq!(opened.document().model, authored.model);

    let original = authored.model.clone().unwrap();
    let mut replacement = original.clone();
    replacement.mesh.content_hash = [8; 32];
    session
        .dispatch(CommandRequest::SetModelBinding {
            binding: Box::new(replacement),
        })
        .unwrap();
    let replacement_graph = session.snapshot().unwrap().graph;
    assert!(matches!(
        &replacement_graph.material_node(node).unwrap().params,
        MaterialNodeParams::PaintLayer { strokes, .. } if strokes.is_empty()
    ));
    assert_eq!(
        session.layer_document().unwrap().layers,
        opened.document().layers
    );
    session.dispatch(CommandRequest::Undo).unwrap();
    session.dispatch(CommandRequest::Redo).unwrap();
    session
        .dispatch(CommandRequest::SetModelBinding {
            binding: Box::new(original.clone()),
        })
        .unwrap();
    assert_eq!(session.snapshot().unwrap().graph, painted);

    session
        .dispatch(CommandRequest::SetMesh {
            mesh: PreviewMesh::Plane,
        })
        .unwrap();
    assert!(session.model_binding().is_none());
    assert_eq!(session.material_intent(), MaterialIntent::Tileable);
    let plane = session.snapshot().unwrap().graph;
    assert!(matches!(
        &plane.material_node(node).unwrap().params,
        MaterialNodeParams::PaintLayer { strokes, .. } if strokes.is_empty()
    ));
    let unbound = validate_project(project(&session)).unwrap();
    assert_eq!(unbound.graph(), &plane);
    assert_eq!(
        unbound.document().layers.layers,
        opened.document().layers.layers
    );
    let mesh = OpaqueLocator("same-mesh".into());
    session
        .dispatch(CommandRequest::NewModel {
            mesh: mesh.clone(),
            extent: original.extent,
        })
        .unwrap();
    session
        .complete_model_import(mesh, original.extent, original.mesh)
        .unwrap();
    assert_eq!(session.material_intent(), MaterialIntent::UvTexture);
    assert_eq!(session.snapshot().unwrap().graph, painted);
}

#[test]
fn projected_mask_fill_survives_replacing_and_restoring_the_mesh() {
    let mut session = start_model();
    session
        .dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        })
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    session
        .dispatch(CommandRequest::EditMaskItem {
            node,
            edit: MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: MaskItemKind::Component {
                    source: MaskComponent::Paint { white: true },
                    op: MaskOp::Normal,
                    opacity: 1.,
                },
            },
        })
        .unwrap();
    let stroke_id = StrokeId(1);
    session
        .dispatch(CommandRequest::BeginProjectedStroke {
            node,
            item: Some(1),
            stroke_id,
            brush: Brush {
                radius: 0.1,
                hardness: 0.5,
                opacity: 0.2,
                mode: MaskMode::Add,
                dynamics: Default::default(),
            },
            paint: PaintValues::default(),
            erase: true,
            footprint: Box::new(ProjectedFootprint::Fill { island: 9 }),
        })
        .unwrap();
    session
        .dispatch(CommandRequest::CommitStroke { stroke_id })
        .unwrap();
    let authored_graph = session.snapshot().unwrap().graph;
    let original = session.model_binding().unwrap().clone();
    let mut replacement = original.clone();
    replacement.mesh.content_hash = [8; 32];
    session
        .dispatch(CommandRequest::SetModelBinding {
            binding: Box::new(replacement),
        })
        .unwrap();
    let replacement_graph = session.snapshot().unwrap().graph;
    assert!(
        !replacement_graph
            .material_nodes()
            .iter()
            .any(|n| n.params.has_projected_strokes(original.mesh.content_hash))
    );
    let file = serde_json::to_vec(&project(&session)).unwrap();
    let reopened = validate_project(serde_json::from_slice(&file).unwrap()).unwrap();
    assert_eq!(reopened.graph(), &replacement_graph);
    assert_eq!(
        reopened.document().layers,
        session.layer_document().unwrap().layers
    );
    session
        .dispatch(CommandRequest::SetModelBinding {
            binding: Box::new(original.clone()),
        })
        .unwrap();
    assert_eq!(session.snapshot().unwrap().graph, authored_graph);

    session
        .dispatch(CommandRequest::SetMesh {
            mesh: PreviewMesh::Sphere,
        })
        .unwrap();
    let plane_graph = session.snapshot().unwrap().graph;
    assert!(
        !plane_graph
            .material_nodes()
            .iter()
            .any(|n| n.params.has_projected_strokes(original.mesh.content_hash))
    );
    let reopened = validate_project(project(&session)).unwrap();
    assert_eq!(reopened.graph(), &plane_graph);
    assert_eq!(
        reopened.document().layers.layers,
        session.layer_document().unwrap().layers.layers,
    );
}

#[test]
fn model_command_installs_a_rectangular_uv_document_and_round_trips() {
    let mut session = start_model();
    let binding = session.model_binding().unwrap().clone();
    assert_eq!(binding.texture_set, 0);
    assert_eq!(session.view_state().workspace, WorkspaceMode::Mix);
    assert_eq!(session.view_state().mode, ViewMode::ThreeD);
    assert_eq!(session.material_intent(), MaterialIntent::UvTexture);
    assert_eq!(
        session
            .layer_document()
            .unwrap()
            .base_solid()
            .unwrap()
            .1
            .roughness,
        0.6
    );

    session
        .dispatch(CommandRequest::SetTiles {
            tiles: Tiles {
                count: 3,
                ..Default::default()
            },
        })
        .unwrap();
    assert_eq!(session.view_state().tiles, Tiles::default());
    assert!(
        session
            .dispatch(CommandRequest::SetMaterialIntent {
                intent: MaterialIntent::Tileable
            })
            .is_err()
    );
    let snapshot = session.snapshot().unwrap();
    for output in snapshot.graph.material_outputs().unwrap().values() {
        assert_eq!(
            snapshot.graph.material_output_extent(*output).unwrap(),
            binding.extent
        );
    }
    let file = project(&session);
    let json = serde_json::to_vec(&file).unwrap();
    let reopened = validate_project(serde_json::from_slice(&json).unwrap()).unwrap();
    assert!(reopened.document().model.is_some());
    assert_eq!(reopened.document().kind, DocumentKind::Mix);
    assert_eq!(reopened.document().model, Some(binding.clone()));
    assert_eq!(reopened.graph(), &snapshot.graph);

    let token = ProjectOpenToken(10);
    let mut loaded = Session::new();
    loaded.begin_project_open(token).unwrap();
    loaded.complete_project_open(token, reopened).unwrap();
    assert_eq!(loaded.model_binding(), Some(&binding));
    assert_eq!(loaded.view_state().workspace, WorkspaceMode::Mix);
}

#[test]
fn replacing_geometry_keeps_authored_layers_and_undo_history() {
    let mut session = start_model();
    session
        .dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.4; 3],
                roughness: 0.5,
                metallic: 0.,
                height: 0.5,
            },
        })
        .unwrap();
    let mut recipe = session.model_binding().unwrap().clone();
    recipe.mesh_maps.settings.ao_samples = 32;
    recipe.mesh_maps.curvature = MeshMapOrigin::Imported(MeshAssetRef {
        relative_path: "curvature.png".into(),
        content_hash: [2; 32],
    });
    session
        .dispatch(CommandRequest::SetModelBinding {
            binding: Box::new(recipe.clone()),
        })
        .unwrap();
    let layers = session.layer_document().unwrap().layers.clone();
    let undo = session.history().undo_entries;
    let locator = OpaqueLocator("replacement".into());
    session
        .dispatch(CommandRequest::NewModel {
            mesh: locator.clone(),
            extent: recipe.extent,
        })
        .unwrap();
    session
        .complete_model_import(
            locator,
            recipe.extent,
            MeshAssetRef {
                relative_path: "replacement.obj".into(),
                content_hash: [3; 32],
            },
        )
        .unwrap();
    let replacement = session.model_binding().unwrap();
    assert_eq!(replacement.mesh.content_hash, [3; 32]);
    assert_eq!(replacement.mesh_maps.curvature, MeshMapOrigin::Baked);
    assert_eq!(replacement.mesh_maps.settings.ao_samples, 32);
    assert_eq!(session.layer_document().unwrap().layers, layers);
    assert_eq!(session.history().undo_entries, undo + 1);
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(session.model_binding(), Some(&recipe));
    assert_eq!(session.layer_document().unwrap().layers, layers);
    session.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(session.model_binding().unwrap().mesh.content_hash, [3; 32]);
    session
        .dispatch(CommandRequest::SetMesh {
            mesh: PreviewMesh::Plane,
        })
        .unwrap();
    assert!(session.model_binding().is_none());
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(session.model_binding().unwrap().mesh.content_hash, [3; 32]);
    session.dispatch(CommandRequest::Redo).unwrap();
    assert!(session.model_binding().is_none());
}

#[test]
fn mesh_masks_and_box_keys_survive_graph_validation_and_projects() {
    let mut session = start_model();
    session
        .dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        })
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    let projection = Projection::Box {
        scale: 2.,
        rotation: [0., 15., 0.],
        seam_softness: 0.35,
    };
    let address = ParameterAddress {
        node,
        parameter: ParameterId::LayerPlacement,
    };
    session
        .dispatch(CommandRequest::SetParameter {
            address,
            value: ParameterValue::Placement(Placement {
                projection,
                ..Default::default()
            }),
            gesture: None,
        })
        .unwrap();
    let kind = MaskItemKind::Component {
        source: MaskComponent::MeshCurvature {
            mode: CurvatureMode::Edges,
        },
        op: MaskOp::Normal,
        opacity: 1.,
    };
    session
        .dispatch(CommandRequest::EditMaskItem {
            node,
            edit: MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: kind.clone(),
            },
        })
        .unwrap();
    let file = project(&session);
    let mut json = serde_json::to_value(&file).unwrap();
    let model = validate_project(file).unwrap();
    let key = model.document().model.as_ref().unwrap().map_key();
    let nodes = model.graph().material_nodes();
    assert!(nodes.iter().any(|node| matches!(
        node.params, MaterialNodeParams::MaskStage { kernel: MaskKernel::Mesh { maps, .. }, .. } if maps == key
    )));
    assert!(nodes.iter().any(|node| matches!(
        node.params, MaterialNodeParams::MaterialLayer { box_maps: Some(maps), .. } if maps == key
    )));

    json.as_object_mut().unwrap().remove("model");
    json["view"]["workspace"] = serde_json::json!("Mix");
    let mix = validate_project(serde_json::from_value(json).unwrap()).unwrap();
    assert_eq!(mix.document().kind, DocumentKind::Mix);
    assert!(!mix.graph().material_nodes().iter().any(|node| matches!(
        node.params,
        MaterialNodeParams::MaskStage {
            kernel: MaskKernel::Mesh { .. },
            ..
        } | MaterialNodeParams::MaterialLayer {
            box_maps: Some(_),
            ..
        }
    )));
    let token = ProjectOpenToken(11);
    let mut loaded = Session::new();
    loaded.begin_project_open(token).unwrap();
    loaded.complete_project_open(token, mix).unwrap();
    assert_eq!(
        loaded
            .layer_document()
            .unwrap()
            .inactive_mesh_masks()
            .collect::<Vec<_>>(),
        [(LayerId(node.0), 1)]
    );
    assert!(
        loaded
            .dispatch(CommandRequest::EditMaskItem {
                node,
                edit: MaskItemEdit::Add {
                    id: 2,
                    index: 1,
                    kind
                },
            })
            .is_err()
    );
}
