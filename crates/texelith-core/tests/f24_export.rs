use texelith_core::*;

fn graph() -> Graph {
    demo_material_from_source(SourceDescriptor {
        extent: Extent::new(37, 19).unwrap(),
        interpretation: InputInterpretation::SrgbPhoto,
        content_hash: [24; 32],
    })
    .unwrap()
}

#[test]
fn file_template_is_independent_of_map_identifier() {
    let mut recipe = BuiltinExportPresets.find("blender-v1", 1).unwrap().clone();
    recipe.outputs[0].name = "albedo|{name}_{preset}_{map}_{index}".into();
    let saved = serde_json::to_string(&recipe).unwrap();
    let decoded: ExportPreset = serde_json::from_str(&saved).unwrap();
    assert_eq!(decoded, recipe);
    let graph = graph();
    let bound = decoded.bind(&graph, &[]).unwrap();
    assert_eq!(
        export_output_naming(&bound.outputs[0].name, &bound.naming),
        ("albedo", "{name}_{preset}_{map}_{index}")
    );
    for bad in ["albedo|../out", "albedo|{udim}", "albedo|", "albedo|A|B"] {
        recipe.outputs[0].name = bad.into();
        assert!(recipe.bind(&graph, &[]).is_err(), "{bad}");
    }
}

#[test]
fn uv_export_captures_exact_aspect_without_seamless_processing() {
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: graph(),
    });
    session
        .dispatch(CommandRequest::SetMaterialIntent {
            intent: MaterialIntent::UvTexture,
        })
        .unwrap();
    let snapshot = session.snapshot().unwrap();
    let mut plan = BuiltinExportPresets
        .find("blender-v1", 1)
        .unwrap()
        .bind(&snapshot.graph, &[])
        .unwrap();
    assert_eq!(
        uv_export_long_edge(plan.source_extent, 75).unwrap(),
        SizePolicy::Resize {
            width: 75,
            height: 39
        }
    );
    plan.size = uv_export_long_edge(plan.source_extent, 74).unwrap();
    assert_eq!(
        plan.size,
        SizePolicy::Resize {
            width: 74,
            height: 38
        }
    );
    session
        .dispatch(CommandRequest::SetExportSettings {
            settings: plan.clone(),
        })
        .unwrap();
    assert_eq!(session.export_settings(), Some(&plan));
    let update = session.dispatch(CommandRequest::RequestExport {}).unwrap();
    let [Effect::Export { plan, capture }] = update.effects.as_slice() else {
        panic!("expected export effect")
    };
    assert_eq!(
        plan.size,
        SizePolicy::Resize {
            width: 74,
            height: 38
        }
    );
    assert!(
        !capture
            .graph
            .material_nodes()
            .iter()
            .any(|node| { matches!(node.params, MaterialNodeParams::Seamless { .. }) })
    );
}
