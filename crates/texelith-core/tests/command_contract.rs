use std::collections::HashSet;
use texelith_core::{
    Brush, BrushSample, CommandId, CommandRequest, Effect, GestureId, ImportToken,
    MATERIAL_PARAMETER_DESCRIPTORS, MapKind, MaskMode, MaskSource, NodeId, OpaqueLocator,
    ParameterAddress, ParameterId, ParameterValue, PayloadSchema, StrokeId, command_descriptors,
};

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
        graph: graph.into(),
        layers: LayerDoc::default(),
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
            CommandRequest::InsertGroup {
                token: ImportToken(1),
                group: Box::new(texelith_core::Layer {
                    id: texelith_core::LayerId(1),
                    ordinal: 1,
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
