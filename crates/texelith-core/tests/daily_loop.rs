//! The Mix daily loop (A-1): one-click masked layers, generator presets,
//! Adjust layers, the Quick ground template and world-scale calibration.
use texelith_core::*;

#[path = "test_support/mod.rs"]
mod test_support;

fn photo(hash: u8) -> SourceDescriptor {
    test_support::source(hash, 24, 32, InputInterpretation::SrgbPhoto)
}

fn session() -> Session {
    Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: demo_material_from_source(photo(1)).unwrap(),
    })
}

fn model_session() -> Session {
    let mut session = Session::new();
    let mesh = OpaqueLocator("cube".into());
    let extent = Extent::new(64, 64).unwrap();
    session
        .dispatch(CommandRequest::NewModel {
            mesh: mesh.clone(),
            extent,
        })
        .unwrap();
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

fn plane() -> WorldScale {
    WorldScale::new(PLANE_TILE_METRES)
}

fn solid() -> SolidValues {
    SolidValues {
        albedo: [0.3, 0.2, 0.1],
        roughness: 0.7,
        metallic: 0.0,
        height: 0.5,
    }
}

fn layers(s: &Session) -> &LayerDoc {
    &s.layer_document().unwrap().layers
}

fn selected(s: &Session) -> &Layer {
    let node = s.view_state().selected_layer.unwrap();
    layers(s).layer(LayerId(node.0)).unwrap()
}

fn masked(add: CommandRequest, mask: MaskStack) -> CommandRequest {
    CommandRequest::AddMaskedLayer {
        add: Box::new(add),
        mask: Box::new(mask),
        name: None,
    }
}

/// The graph is valid and every node's inputs come before it.
fn assert_compiles(s: &Session) -> Graph {
    let graph = s.snapshot().unwrap().graph;
    let mut seen = std::collections::HashSet::new();
    for node in graph.topological_material_nodes() {
        assert!(node.inputs.iter().all(|e| seen.contains(&e.source.node)));
        assert!(seen.insert(node.id));
    }
    graph
}

#[test]
fn a_masked_solid_arrives_with_its_generator_in_one_undo_step() {
    let mut s = session();
    let before = layers(&s).clone();
    let undo = s.history().undo_entries;
    let preset = GeneratorPreset::EdgeWear;
    let mask = preset.build(GeneratorRecord::new(preset), plane(), false);
    s.dispatch(masked(
        CommandRequest::AddMaterialSolid { values: solid() },
        mask.clone(),
    ))
    .unwrap();
    assert_eq!(s.history().undo_entries, undo + 1, "one undo step");
    let layer = selected(&s).clone();
    let stack = layer.mask.as_ref().expect("the layer owns the mask");
    // Same items, same order, fresh private node IDs above the layer's.
    assert_eq!(
        stack
            .items
            .iter()
            .map(|i| (i.id, &i.kind))
            .collect::<Vec<_>>(),
        mask.items
            .iter()
            .map(|i| (i.id, &i.kind))
            .collect::<Vec<_>>()
    );
    assert_eq!(stack.generator, Some(GeneratorRecord::new(preset)));
    assert_eq!(stack.world, Some(plane()));
    let ids: Vec<_> = stack
        .items
        .iter()
        .flat_map(|i| &i.derived)
        .map(|n| n.id)
        .chain([stack.output.id])
        .collect();
    assert!(ids.iter().all(|id| id.0 > layer.id.0 && id.0 < 1 << 40));
    // The mask alone decides coverage, and a masked solid keeps the relief.
    let LayerKind::Material { height_blend, .. } = &layer.kind else {
        panic!("a material layer")
    };
    assert!(!height_blend.enabled);
    for port in [OutputPort::Height, OutputPort::Normal, OutputPort::Ao] {
        assert!(!layer.channels.contributes(port), "{port:?}");
    }
    assert!(layer.channels.contributes(OutputPort::Albedo));
    assert_eq!(
        AdjustSettings::of_layer(&layer),
        None,
        "not an Adjust layer"
    );
    assert_compiles(&s);

    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(*layers(&s), before, "undo removes the layer and its mask");
    s.dispatch(CommandRequest::Redo).unwrap();
    assert_eq!(layers(&s).layer(layer.id), Some(&layer));
}

#[test]
fn a_masked_set_waits_for_its_import_and_installs_in_one_step() {
    let mut s = session();
    let token = ImportToken(7);
    let undo = s.history().undo_entries;
    let preset = GeneratorPreset::DirtInCavities;
    let files = SurfaceMaps {
        albedo: Some(OpaqueLocator("a.png".into())),
        height: Some(OpaqueLocator("h.png".into())),
        ..Default::default()
    };
    s.dispatch(masked(
        CommandRequest::AddMaterialSet {
            token,
            files: Box::new(files),
        },
        preset.build(GeneratorRecord::new(preset), plane(), false),
    ))
    .unwrap();
    assert!(s.masked_add_pending());
    let maps = SurfaceMaps {
        albedo: Some(photo(3)),
        height: Some(test_support::source(
            4,
            24,
            32,
            InputInterpretation::LinearHeight,
        )),
        ..Default::default()
    };
    s.complete_material_set_import(token, maps).unwrap();
    assert!(!s.masked_add_pending());
    assert_eq!(s.history().undo_entries, undo + 1);
    assert_eq!(
        selected(&s)
            .mask
            .as_ref()
            .unwrap()
            .generator
            .unwrap()
            .preset,
        preset
    );
    assert_compiles(&s);
    // The next plain add takes no mask.
    s.dispatch(CommandRequest::AddMaterialSolid { values: solid() })
        .unwrap();
    assert!(selected(&s).mask.is_none());
}

#[test]
fn a_failed_masked_add_changes_nothing() {
    let mut s = session();
    let before = layers(&s).clone();
    let preset = GeneratorPreset::SnowOnTop;
    let mesh = preset.build(GeneratorRecord::new(preset), plane(), true);
    assert!(
        s.dispatch(masked(
            CommandRequest::AddMaterialSolid { values: solid() },
            mesh
        ))
        .is_err(),
        "mesh components need a Model document"
    );
    let plain = preset.build(GeneratorRecord::new(preset), plane(), false);
    assert!(
        s.dispatch(masked(CommandRequest::AddPaintLayer {}, plain))
            .is_err(),
        "only material layers"
    );
    assert_eq!(*layers(&s), before);
    assert!(!s.masked_add_pending());
}

#[test]
fn every_generator_preset_compiles_on_plane_and_model_documents() {
    for model in [false, true] {
        for preset in GeneratorPreset::ALL {
            let mut s = if model { model_session() } else { session() };
            let world = WorldScale::new(if model { 1.3 } else { PLANE_TILE_METRES });
            let mask = preset.build(GeneratorRecord::new(preset), world, model);
            mask.validate().unwrap();
            assert!(mask.items.len() >= 3, "{preset:?} has a real stack");
            let mesh = mask.items.iter().any(|i| {
                matches!(
                    &i.kind,
                    MaskItemKind::Component { source, .. } if source.is_mesh_component()
                )
            });
            assert!(model || !mesh, "{preset:?}: mesh components only on models");
            if model && preset != GeneratorPreset::WetPuddles {
                assert!(mesh, "{preset:?} uses the baked mesh maps");
            }
            s.dispatch(masked(
                CommandRequest::AddMaterialSolid { values: solid() },
                mask,
            ))
            .unwrap_or_else(|e| panic!("{preset:?} model={model}: {e}"));
            let layer = selected(&s).id.node();
            let graph = assert_compiles(&s);
            let owner = graph.material_node(layer).unwrap();
            assert!(
                owner.inputs.iter().any(|e| e.port == InputPort::Mask),
                "{preset:?} feeds the layer"
            );
            // Saved and reopened, the stack is the same.
            let doc = s.layer_document().unwrap();
            let text = serde_json::to_string(&doc.layers).unwrap();
            let reopened: LayerDoc = serde_json::from_str(&text).unwrap();
            assert_eq!(reopened, doc.layers);
        }
    }
}

#[test]
fn generator_controls_change_only_their_own_items_in_one_undo_step() {
    let mut s = session();
    let preset = GeneratorPreset::RustPatches;
    s.dispatch(masked(
        CommandRequest::AddMaterialSolid { values: solid() },
        preset.build(GeneratorRecord::new(preset), plane(), false),
    ))
    .unwrap();
    let node = s.view_state().selected_layer.unwrap();
    let stack = selected(&s).mask.clone().unwrap();
    // A hand edit underneath survives the preset controls.
    let mut edited = stack.clone();
    edited.items[3].enabled = false;
    s.dispatch(CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Replace {
            stack: Box::new(edited.clone()),
        },
    })
    .unwrap();
    let undo = s.history().undo_entries;
    let mut record = stack.generator.unwrap();
    record.amount = 0.9;
    record.sharpness = 0.1;
    let next = selected(&s)
        .mask
        .as_ref()
        .unwrap()
        .with_generator(record, false)
        .unwrap();
    s.dispatch(CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Replace {
            stack: Box::new(next),
        },
    })
    .unwrap();
    assert_eq!(s.history().undo_entries, undo + 1);
    let after = selected(&s).mask.clone().unwrap();
    assert_eq!(after.generator, Some(record));
    assert!(!after.items[3].enabled, "hand edits are kept");
    // Unchanged branches keep their private node IDs (and so their cache).
    for (a, b) in after.items.iter().zip(&stack.items) {
        assert_eq!(
            a.derived.iter().map(|n| n.id).collect::<Vec<_>>(),
            b.derived.iter().map(|n| n.id).collect::<Vec<_>>()
        );
    }
    let levels = |m: &MaskStack| {
        m.items
            .iter()
            .find_map(|i| match i.kind {
                MaskItemKind::Modifier(MaskModifier::Levels { low, high }) if i.id == 100 => {
                    Some((low, high))
                }
                _ => None,
            })
            .unwrap()
    };
    let (low, high) = levels(&after);
    let (low0, high0) = levels(&stack);
    assert!(low < low0, "more amount lowers the threshold");
    assert!(high - low > high0 - low0, "less sharpness widens the band");
    assert_compiles(&s);
}

#[test]
fn a_generator_appended_to_an_existing_mask_multiplies_it() {
    let mut s = session();
    let edges = GeneratorPreset::EdgeWear;
    s.dispatch(masked(
        CommandRequest::AddMaterialSolid { values: solid() },
        edges.build(GeneratorRecord::new(edges), plane(), false),
    ))
    .unwrap();
    let node = s.view_state().selected_layer.unwrap();
    let stack = selected(&s).mask.clone().unwrap();
    let dirt = GeneratorPreset::DirtInCavities;
    let extra = dirt.build(GeneratorRecord::new(dirt), plane(), false);
    let both = stack.appended(&extra);
    let undo = s.history().undo_entries;
    s.dispatch(CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Replace {
            stack: Box::new(both),
        },
    })
    .unwrap();
    assert_eq!(s.history().undo_entries, undo + 1);
    let after = selected(&s).mask.clone().unwrap();
    assert_eq!(after.items.len(), stack.items.len() + extra.items.len());
    let first_appended = &after.items[stack.items.len()];
    assert!(matches!(
        first_appended.kind,
        MaskItemKind::Component {
            op: MaskOp::Multiply,
            ..
        }
    ));
    assert_eq!(after.generator, None, "a mixed stack has no single preset");
    let mut ids: Vec<_> = after.items.iter().map(|i| i.id).collect();
    ids.dedup();
    assert_eq!(ids.len(), after.items.len());
    assert_compiles(&s);
}

#[test]
fn an_adjust_layer_writes_only_its_channels() {
    let mut s = session();
    let undo = s.history().undo_entries;
    let settings = AdjustSettings {
        colour: Some(AlbedoAdjustment {
            hue: 30.0,
            saturation: 0.5,
            ..Default::default()
        }),
        roughness: Some((RoughnessOp::Offset, -0.25)),
        height: Some((HeightOp::Scale, 1.5)),
    };
    s.dispatch(CommandRequest::AddAdjustLayer { settings })
        .unwrap();
    assert_eq!(s.history().undo_entries, undo + 1);
    let layer = selected(&s).clone();
    assert_eq!(AdjustSettings::of_layer(&layer), Some(settings));
    let c = layer.channels;
    for port in [OutputPort::Metallic, OutputPort::Normal, OutputPort::Ao] {
        assert!(!c.contributes(port), "{port:?} passes through");
    }
    assert!(c.reads_below(OutputPort::Albedo) && c.reads_below(OutputPort::Height));
    assert_eq!(c.surface_mode, SurfaceBlendMode::Subtract);
    let LayerKind::Material {
        source: SurfaceSource::Solid(values),
        height_blend,
    } = &layer.kind
    else {
        panic!("an adjust layer is a solid")
    };
    assert!(!height_blend.enabled, "full coverage");
    assert_eq!(values.roughness, 0.25);
    // Bit-identical pass-through of the other channels is checked on the GPU
    // (texelith-gpu tests/daily_loop.rs).
    assert_compiles(&s);
    let plain = AdjustSettings {
        colour: None,
        roughness: Some((RoughnessOp::Set, 0.4)),
        height: Some((HeightOp::Offset, -0.1)),
    };
    let (values, channels) = plain.layer_values();
    assert!(!channels.albedo_from_below && !channels.height_from_below);
    assert_eq!(channels.height_mode, HeightBlendMode::Subtract);
    assert!((values.height - 0.6).abs() < 1e-6);
    // A plain solid layer is not an adjust layer.
    s.dispatch(CommandRequest::AddMaterialSolid { values: solid() })
        .unwrap();
    assert_eq!(AdjustSettings::of_layer(selected(&s)), None);
}

#[test]
fn the_adjust_channels_change_cache_keys_only_where_they_read_below() {
    let base = LayerChannels::default();
    let mut below = base;
    below.albedo_from_below = true;
    assert!(below.reads_below(OutputPort::Albedo));
    assert!(!below.reads_below(OutputPort::Roughness));
    // Saved channels without the switches stay byte-identical.
    let text = serde_json::to_string(&base).unwrap();
    assert!(!text.contains("from_below"));
    let read: LayerChannels = serde_json::from_str(&text).unwrap();
    assert_eq!(read, base);
}

#[test]
fn quick_ground_builds_one_named_group_in_one_undo_step() {
    let mut s = session();
    let undo = s.history().undo_entries;
    let stone = SurfaceSource::Solid(SolidValues {
        albedo: [0.4, 0.38, 0.35],
        roughness: 0.8,
        metallic: 0.0,
        height: 0.55,
    });
    let soil = SurfaceSource::Solid(solid());
    let template = QuickGround {
        materials: vec![soil.clone(), stone.clone()],
        puddles: true,
        dirt: true,
        name: Some("Quick ground".into()),
        material_names: vec![Some("Soil".into()), Some("Stone".into())],
        dirt_name: Some("Dirt".into()),
        puddles_name: Some("Puddles".into()),
    };
    let extent = Extent::new(24, 32).unwrap();
    let group = template.group(extent, plane(), false).unwrap();
    s.dispatch(CommandRequest::InsertGroup {
        token: ImportToken(0),
        group: Box::new(group),
        assets: vec![],
        files: Default::default(),
        above: None,
    })
    .unwrap();
    assert_eq!(s.history().undo_entries, undo + 1);
    let group = layers(&s).layers.last().unwrap().clone();
    assert_eq!(group.name.as_deref(), Some("Quick ground"));
    let LayerKind::Group { children } = &group.kind else {
        panic!("a group")
    };
    assert_eq!(children.len(), 4, "base, second, dirt, puddles");
    // Named by role and source, not "Material N".
    assert_eq!(
        children
            .iter()
            .map(|l| l.name.as_deref())
            .collect::<Vec<_>>(),
        [Some("Soil"), Some("Stone"), Some("Dirt"), Some("Puddles")]
    );
    let blend = |layer: &Layer| match &layer.kind {
        LayerKind::Material { height_blend, .. } => *height_blend,
        _ => panic!("material"),
    };
    assert!(!blend(&children[0]).enabled, "the base covers");
    assert!(children[0].mask.is_none());
    let second = blend(&children[1]);
    assert!(second.enabled);
    assert_eq!(second.softness, QuickGround::BLEND_SOFTNESS);
    assert!(children[1].mask.is_some(), "patches");
    assert_eq!(
        children[2].mask.as_ref().unwrap().generator.unwrap().preset,
        GeneratorPreset::DirtInCavities
    );
    assert_eq!(
        children[3].mask.as_ref().unwrap().generator.unwrap().preset,
        GeneratorPreset::WetPuddles
    );
    assert_compiles(&s);
    s.dispatch(CommandRequest::Undo).unwrap();
    assert_eq!(layers(&s).layers.len(), 0);

    let three = QuickGround {
        materials: vec![soil, stone.clone(), stone],
        puddles: false,
        dirt: false,
        name: None,
        material_names: vec![],
        dirt_name: None,
        puddles_name: None,
    };
    let group = three.group(extent, plane(), false).unwrap();
    let LayerKind::Group { children } = &group.kind else {
        panic!("a group")
    };
    assert_eq!(children.len(), 3);
    assert!(
        QuickGround {
            materials: vec![SurfaceSource::Solid(solid())],
            puddles: false,
            dirt: false,
            name: None,
            material_names: vec![],
            dirt_name: None,
            puddles_name: None,
        }
        .group(extent, plane(), false)
        .is_err()
    );
}

fn periods(stack: &MaskStack) -> Vec<u32> {
    stack
        .items
        .iter()
        .filter_map(|i| match i.kind {
            MaskItemKind::Component {
                source: MaskComponent::Noise { scale, .. },
                ..
            } => Some(scale),
            MaskItemKind::Modifier(MaskModifier::Distort { scale, .. }) => Some(scale),
            _ => None,
        })
        .collect()
}

#[test]
fn world_scale_noise_keeps_its_size_in_metres() {
    // Any plane size shows the same 2 m tile repeated (V-4), so a preset
    // resolves the same periods on a 2 m and a 6 m plane.
    for size in [2.0, 6.0] {
        let setup = PreviewSetup {
            plane_size: size,
            double_sided: false,
        };
        assert_eq!(setup.plane_size / setup.plane_scale(), PLANE_TILE_METRES);
    }
    let preset = GeneratorPreset::RustPatches;
    let record = GeneratorRecord::new(preset);
    let small = preset.build(record, WorldScale::new(2.0), false);
    let large = preset.build(record, WorldScale::new(6.0), false);
    // Three times the tile holds three times the features: the same number
    // of features per metre, to within rounding to whole periods.
    for (a, b) in periods(&small).into_iter().zip(periods(&large)) {
        if a * 3 <= 64 {
            assert!(b.abs_diff(a * 3) <= 1, "{a} per 2 m, {b} per 6 m");
        } else {
            assert_eq!(b, 64, "clamped to the finest period");
        }
    }
    // Recalibration lands on the same stack as a fresh build.
    let moved = small.recalibrated(6.0, 1.0, false);
    assert_eq!(periods(&moved), periods(&large));
    assert_eq!(moved.world, large.world);
    // The per-layer Scale override doubles feature size: about half the periods.
    let coarse = small.recalibrated(2.0, 2.0, false);
    let doubled = WorldScale {
        tile_metres: 2.0,
        scale: 2.0,
    };
    assert_eq!(
        periods(&coarse),
        periods(&preset.build(record, doubled, false))
    );
    for (a, b) in periods(&small).into_iter().zip(periods(&coarse)) {
        assert!(b.abs_diff(a / 2) <= 1);
    }
    // A UV-relative stack (every older project) never changes.
    let mut legacy = small.clone();
    legacy.world = None;
    assert_eq!(legacy.recalibrated(6.0, 1.0, false), legacy);
}

#[test]
fn a_model_tile_size_comes_from_its_texel_density() {
    let quad = |size: f32| MeshData {
        vertices: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
            .into_iter()
            .map(|[u, v]| Vertex {
                position: [u * size, 0.0, v * size],
                normal: [0.0, 1.0, 0.0],
                uv: [u, v],
                tangent: [1.0, 0.0, 0.0, 1.0],
            })
            .collect(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    assert!((uv_tile_metres(&quad(1.0)).unwrap() - 1.0).abs() < 1e-5);
    assert!((uv_tile_metres(&quad(3.0)).unwrap() - 3.0).abs() < 1e-5);
    // Smart materials authored for the 2 m plane recalibrate onto the model.
    let mut group = QuickGround {
        materials: vec![SurfaceSource::Solid(solid()), SurfaceSource::Solid(solid())],
        puddles: false,
        dirt: true,
        name: None,
        material_names: vec![],
        dirt_name: None,
        puddles_name: None,
    }
    .group(Extent::new(8, 8).unwrap(), plane(), false)
    .unwrap();
    group.calibrate_world_scale(1.0, false);
    // The dirt layer's generator takes exactly the periods of a fresh build
    // on a 1 m tile; the plain patches mask is scaled by the tile ratio.
    let dirt = GeneratorPreset::DirtInCavities;
    let fresh = dirt.build(GeneratorRecord::new(dirt), WorldScale::new(1.0), false);
    assert_eq!(periods(group.children_masks()[1]), periods(&fresh));
    assert_eq!(group.children_masks()[0].world, Some(WorldScale::new(1.0)));
    // Built-in smart materials without a record get one, then calibrate.
    let mut legacy = group.clone();
    legacy.visit_all_masks(&mut |m| m.world = None);
    legacy.assume_world_scale(PLANE_TILE_METRES);
    let mut found = 0;
    legacy.visit_all_masks(&mut |m| {
        assert_eq!(m.world, Some(plane()));
        found += 1;
    });
    assert_eq!(found, 2);
}

trait Masks {
    fn children_masks(&self) -> Vec<&MaskStack>;
    fn visit_all_masks(&mut self, visit: &mut dyn FnMut(&mut MaskStack));
}

impl Masks for Layer {
    fn children_masks(&self) -> Vec<&MaskStack> {
        match &self.kind {
            LayerKind::Group { children } => {
                children.iter().filter_map(|c| c.mask.as_ref()).collect()
            }
            _ => vec![],
        }
    }

    fn visit_all_masks(&mut self, visit: &mut dyn FnMut(&mut MaskStack)) {
        if let Some(mask) = &mut self.mask {
            visit(mask);
        }
        if let LayerKind::Group { children } = &mut self.kind {
            for child in children {
                child.visit_all_masks(visit);
            }
        }
    }
}

#[test]
fn older_saved_stacks_and_channels_load_and_save_unchanged() {
    // Every fixture project from before A-1 reads back to identical JSON: no
    // world-scale record, generator or adjust switch appears, so the compiled
    // graph and its cache keys are those of the existing golden tests.
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/f3");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".texelith.json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let project: ProjectFile = serde_json::from_str(&text).unwrap();
        let saved = serde_json::to_string(&project.layers).unwrap();
        for key in [
            "tile_metres",
            "\"preset\"",
            "albedo_from_below",
            "height_from_below",
        ] {
            assert!(!saved.contains(key), "{name}: {key}");
        }
        let reread: LayerDoc = serde_json::from_str(&saved).unwrap();
        assert_eq!(reread, project.layers, "{name}");
        let before = compile(&project.graph, &project.layers);
        let after = compile(&project.graph, &reread);
        assert_eq!(
            before.as_ref().map(graph_text).ok(),
            after.as_ref().map(graph_text).ok(),
            "{name}"
        );
        checked += 1;
    }
    assert!(checked >= 4);
}

fn graph_text(graph: &MaterialGraphDto) -> String {
    serde_json::to_string(graph).unwrap()
}
