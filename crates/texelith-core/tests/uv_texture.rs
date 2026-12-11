use texelith_core::*;

#[test]
fn uv_texture_removes_seam_stages_and_preserves_the_authored_project() {
    let extent = Extent::new(37, 19).unwrap();
    let source = SourceDescriptor {
        extent,
        interpretation: InputInterpretation::SrgbPhoto,
        content_hash: [23; 32],
    };
    let graph = demo_material_from_source(source.clone()).unwrap();
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph,
    });
    let token = ImportToken(1);
    session
        .dispatch(CommandRequest::AddMaterialLayer {
            token,
            source: OpaqueLocator("layer".into()),
        })
        .unwrap();
    session
        .complete_layer_material_import(token, source.clone())
        .unwrap();
    let original = session.snapshot().unwrap().graph;
    let stages = |g: &Graph| {
        g.material_nodes()
            .iter()
            .filter(|n| matches!(n.params, MaterialNodeParams::Seamless { .. }))
            .count()
    };
    assert_eq!(stages(&original), 2);
    session
        .dispatch(CommandRequest::SetMaterialIntent {
            intent: MaterialIntent::UvTexture,
        })
        .unwrap();
    let uv = session.snapshot().unwrap().graph;
    assert_eq!(stages(&uv), 0);
    let doc = session.layer_document().unwrap();
    let project = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: texelith_core::DocumentKind::Material,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        view: session.view_state().clone().into(),
        assets: vec![AssetRef {
            id: 1,
            relative_path: "atlas.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
        export: BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&uv, &[])
            .unwrap(),
    };
    let json = serde_json::to_vec(&project).unwrap();
    let reopened = validate_project(serde_json::from_slice(&json).unwrap()).unwrap();
    assert_eq!(reopened.document().layers.intent, MaterialIntent::UvTexture);
    assert_eq!(reopened.graph(), &uv);
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(session.snapshot().unwrap().graph, original);
    assert_eq!(session.material_intent(), MaterialIntent::Tileable);
    session.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(session.snapshot().unwrap().graph, uv);
}

#[test]
fn uv_photo_without_layers_saves_intent_and_restores_tileable_export_on_undo() {
    let source = SourceDescriptor {
        extent: Extent::new(72, 36).unwrap(),
        interpretation: InputInterpretation::SrgbPhoto,
        content_hash: [22; 32],
    };
    let graph = demo_material_from_source(source.clone()).unwrap();
    let mut export = BuiltinExportPresets
        .find("unreal-v1", 1)
        .unwrap()
        .bind(&graph, &[])
        .unwrap();
    export.size = SizePolicy::Resize {
        width: 64,
        height: 64,
    };
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph,
    });
    session
        .dispatch(CommandRequest::SelectMap {
            map: MapKind::Albedo,
        })
        .unwrap();
    session
        .dispatch(CommandRequest::SetExportSettings {
            settings: export.clone(),
        })
        .unwrap();
    let original = session.snapshot().unwrap().graph;
    session
        .dispatch(CommandRequest::SetMaterialIntent {
            intent: MaterialIntent::UvTexture,
        })
        .unwrap();
    let graph = session.snapshot().unwrap().graph;
    assert_eq!(
        graph.selected_output_ref(),
        graph.material_outputs().unwrap()[&MapKind::Albedo]
    );
    assert_eq!(session.export_settings().unwrap().size, SizePolicy::Keep);
    let doc = session.layer_document().unwrap();
    let project = ProjectFile {
        format: "texelith.project".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        kind: texelith_core::DocumentKind::Material,
        graph: doc.base.clone(),
        layers: doc.layers.clone(),
        model: None,
        assets: vec![AssetRef {
            id: 1,
            relative_path: "atlas.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
        export: session.export_settings().unwrap().clone(),
        view: session.view_state().clone().into(),
    };
    let saved = serde_json::to_value(project).unwrap();
    assert_eq!(saved["layers"]["intent"], "UvTexture");
    let opened = validate_project(serde_json::from_value(saved).unwrap()).unwrap();
    assert_eq!(opened.graph(), &graph);
    session.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(session.export_settings().unwrap(), &export);
    assert_eq!(session.snapshot().unwrap().graph, original);
}
