use super::*;
use std::{fs, sync::Arc, time::Instant};
use texelith_core::{
    AssetRef, BuiltinExportPresets, Effect, ExportPresetTable, Extent, InputInterpretation,
    ProjectFile, SourceDescriptor, ViewState, material_from_source,
};
use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};

fn png(path: &Path, rgb: [u8; 3]) {
    let bytes = encode_png8(
        8,
        8,
        PngChannels::Rgb,
        PngColorIntent::Srgb,
        &rgb.repeat(64),
    )
    .unwrap();
    fs::write(path, bytes).unwrap();
}

/// A project file the scan can read: only its asset list matters there.
fn project(path: &Path, asset: &str) {
    fs::write(
        path,
        format!(r#"{{"assets":[{{"id":1,"relative_path":"{asset}"}}]}}"#),
    )
    .unwrap();
}

#[test]
fn scan_lists_default_added_and_recent_projects_once_with_sets() {
    let root_fixture = crate::test_support::unique_temp_dir("scan");
    let root = normal_path(root_fixture.path());
    let (default, added, elsewhere) = (root.join("Library"), root.join("Added"), root.join("Work"));
    for folder in [&default, &added, &elsewhere, &added.join("Rock")] {
        fs::create_dir_all(folder).unwrap();
    }
    project(&default.join("Brick.texelith.json"), "brick.png");
    png(&default.join("brick.png"), [120, 60, 40]);
    png(&default.join("Brick.texelith.thumb.png"), [200, 100, 50]);
    project(&added.join("Moss.texelith"), "moss.png");
    project(&elsewhere.join("Tiles.texelith"), "tiles.png");
    png(&added.join("Rock/rock_albedo.png"), [90, 90, 90]);
    png(&added.join("Rock/rock_normal.png"), [128, 128, 255]);

    let mut c = Controls::new_material();
    c.library.default_folder = Some(default.clone());
    let settings = root.join("settings/library-v1.json");
    c.load_library_settings(Some(settings.clone()));
    c.add_library_folder(added.clone());
    c.remember_recent_project(&elsewhere.join("Tiles.texelith"));
    // The recent list repeats a library project; it is listed once.
    c.remember_recent_project(&default.join("Brick.texelith.json"));
    let result = scan::scan(scan::ScanRequest {
        folders: c.library.folders(),
        recent: c.library.settings.recent.clone(),
        recursive: false,
        cache: c.library.cache_root(),
        hashes: Default::default(),
    });
    c.apply_library_scan(result);
    let names: Vec<_> = c.library.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["Brick", "Moss", "Tiles", "Rock"]);
    assert!(c.library.items[..3].iter().all(Item::is_project));
    assert!(
        matches!(&c.library.items[3].kind, ItemKind::Set(set) if set.selected(2048).1.iter().count() == 2)
    );
    assert!(
        c.library.items[0].thumb.is_some(),
        "the saved thumbnail is shown"
    );
    assert!(
        c.library.items[1].thumb.is_none(),
        "no thumbnail yet: a placeholder"
    );
    assert_eq!(c.library.digests.len(), 3);
    // Projects without a thumbnail get a background bake, once.
    let queued: Vec<_> = c.library.queue.iter().map(|j| j.purpose).collect();
    assert_eq!(queued, [BakePurpose::Thumbnail, BakePurpose::Thumbnail]);

    // Folders and recents are app settings and survive a restart.
    let mut reopened = Controls::new_material();
    reopened.load_library_settings(Some(settings));
    assert_eq!(reopened.library.settings.folders, [added]);
    assert_eq!(reopened.library.settings.recent.len(), 2);
}

#[test]
fn megascans_style_scan_selects_variants_and_defers_preview_decoding() {
    let fixture = crate::test_support::unique_temp_dir("megascans-style");
    let set = fixture.join("Rock");
    fs::create_dir_all(&set).unwrap();
    for size in ["1K", "2K", "4K", "8K"] {
        for map in [
            "Albedo",
            "AO",
            "Cavity",
            "Gloss",
            "Normal",
            "Specular",
            "Translucency",
            "Bump",
            "Metalness",
            "Opacity",
        ] {
            // The scan uses filenames for JPEG maps. A companion test in texelith-io
            // exercises the actual gloss and EXR decoders.
            fs::write(set.join(format!("smspdebp_{size}_{map}.jpg")), []).unwrap();
        }
    }
    for map in [
        "smspdebp_2K_Roughness.jpg",
        "smspdebp_2K_Displacement.exr",
        "smspdebp.json",
    ] {
        fs::write(set.join(map), b"deliberately invalid vendor metadata").unwrap();
    }
    let preview = set.join("smspdebp_Preview.png");
    png(&preview, [10, 20, 30]);
    let mut c = Controls::new_material();
    c.apply_library_scan(scan::scan(scan::ScanRequest {
        folders: vec![fixture.path().to_path_buf()],
        recent: vec![],
        recursive: false,
        cache: None,
        hashes: Default::default(),
    }));
    let item = &c.library.items[0];
    let ItemKind::Set(set) = &item.kind else {
        panic!("expected a PBR set")
    };
    assert!(item.thumb.is_none());
    assert_eq!(set.thumbnail_sources()[0], Some(preview.as_path()));
    let (size, maps) = set.selected(3072);
    assert_eq!(size, 2048);
    assert_eq!(maps.iter().count(), 7);
    assert!(
        maps.roughness
            .as_ref()
            .unwrap()
            .ends_with("smspdebp_2K_Roughness.jpg")
    );
    assert!(
        maps.height
            .as_ref()
            .unwrap()
            .ends_with("smspdebp_2K_Displacement.exr")
    );
    assert!(maps.ao.as_ref().unwrap().ends_with("smspdebp_2K_AO.jpg"));
    assert_eq!(
        maps.normal.as_ref().unwrap().1,
        texelith_core::NormalConvention::OpenGl
    );
    let (smallest, small) = set.selected(512);
    assert_eq!(smallest, 1024);
    assert!(
        small
            .roughness
            .as_ref()
            .unwrap()
            .ends_with("smspdebp_1K_Gloss.jpg")
    );
    assert!(
        small
            .height
            .as_ref()
            .unwrap()
            .ends_with("smspdebp_1K_Bump.jpg")
    );
    assert_eq!(set.selected(4096).0, 4096);

    c.request_set_thumbnail(&egui::Context::default(), 0);
    let start = Instant::now();
    while c.library.items[0].thumb.is_none() {
        c.poll_set_thumbnail();
        assert!(start.elapsed().as_secs() < 5, "thumbnail timed out");
        std::thread::yield_now();
    }
    assert_eq!(
        c.library.items[0].thumb.as_ref().unwrap().pixels[0],
        egui::Color32::from_rgb(10, 20, 30)
    );
}

#[test]
fn digest_follows_the_project_file_and_its_assets() {
    let root_fixture = crate::test_support::unique_temp_dir("digest");
    let root = normal_path(root_fixture.path());
    let path = root.join("Brick.texelith.json");
    project(&path, "brick.png");
    png(&root.join("brick.png"), [1, 2, 3]);
    let mut hashes = Default::default();
    let first = project_digest(&path, &mut hashes).unwrap();
    assert_eq!(project_digest(&path, &mut hashes).unwrap(), first);
    png(&root.join("brick.png"), [9, 9, 9]);
    let changed = project_digest(&path, &mut Default::default()).unwrap();
    assert_ne!(changed, first, "an edited asset changes the digest");
}

#[test]
fn smart_package_deduplicates_images_verifies_both_normal_conventions_and_marks_tampering() {
    use crate::material_ui::{ImportKind, decode_source};
    use texelith_core::{
        EvaluationSnapshot, ImportToken, NormalConvention, OpaqueLocator, Session, SmartMaterial,
    };
    let root_fixture = crate::test_support::unique_temp_dir("smart-assets");
    let root = normal_path(root_fixture.path());
    let cutout = root.join("leaves-opacity.png");
    png(&cutout, [160; 3]);
    let opacity = decode_source(&cutout, ImportKind::Height, NormalConvention::OpenGl, true)
        .unwrap()
        .descriptor;
    let path = root.join("normal.png");
    png(&path, [128, 128, 255]);
    let mut c = Controls::new_material();
    c.library.default_folder = Some(root.clone());
    c.session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: material_from_source(SourceDescriptor {
            content_hash: [1; 32],
            extent: Extent::new(128, 128).unwrap(),
            interpretation: InputInterpretation::SrgbPhoto,
        })
        .unwrap(),
    });
    let mut nodes = Vec::new();
    for (index, convention) in [
        NormalConvention::OpenGl,
        NormalConvention::DirectX,
        NormalConvention::OpenGl,
    ]
    .into_iter()
    .enumerate()
    {
        let token = ImportToken(index as u64);
        let source = decode_source(&path, ImportKind::Normal, convention, true)
            .unwrap()
            .descriptor;
        c.session
            .dispatch(CommandRequest::AddMaterialSet {
                token,
                files: Box::new(SurfaceMaps {
                    normal: Some((OpaqueLocator("normal".into()), convention)),
                    opacity: Some(OpaqueLocator("opacity".into())),
                    ..Default::default()
                }),
            })
            .unwrap();
        c.session
            .complete_material_set_import(
                token,
                SurfaceMaps {
                    normal: Some((source.clone(), convention)),
                    opacity: Some(opacity.clone()),
                    region: Some([0.2, 0., 0.9, 1.]),
                    ..Default::default()
                },
            )
            .unwrap();
        c.record_project_source(&source, path.clone());
        nodes.push(c.session.view_state().selected_layer.unwrap());
    }
    c.session
        .dispatch(CommandRequest::GroupLayers { nodes })
        .unwrap();
    let group = c.session.layer_document().unwrap().layers.layers[0]
        .id
        .node();
    let generation = c.session.snapshot().unwrap().generation;
    for map in [MapKind::Albedo, MapKind::Height] {
        c.cache_map_thumbnail(
            map,
            generation,
            &egui::ColorImage::filled([8, 8], egui::Color32::GRAY),
        );
    }
    c.record_project_source(&opacity, cutout.clone());
    c.save_smart(group, "Normal detail").unwrap();
    let io = crate::io_worker::IoWorker::spawn().unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    while c.library.smart.busy() {
        c.pump_smart_io(&io);
        assert!(Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let folder = root.join("Smart materials/Normal detail.texelith-smart");
    let p: SmartMaterial =
        serde_json::from_slice(&fs::read(folder.join("smart.json")).unwrap()).unwrap();
    assert_eq!(p.assets.len(), 3);
    assert!(
        p.assets
            .iter()
            .any(|asset| asset.decoded_hash == opacity.content_hash)
    );
    assert_ne!(p.assets[0].decoded_hash, p.assets[1].decoded_hash);
    assert_eq!(fs::read_dir(folder.join("assets")).unwrap().count(), 3);
    fs::remove_file(cutout).unwrap();
    fs::remove_file(path).unwrap();
    assert!(smart::load(&folder).is_ok());
    smart::rename_manifest(&folder, "Renamed detail").unwrap();
    assert_eq!(smart::scan_item(folder.clone()).name, "Renamed detail");
    let asset = folder.join(&p.assets[0].relative_path);
    png(&asset, [255, 128, 128]);
    assert!(matches!(
        smart::scan_item(folder.clone()).kind,
        ItemKind::Smart { warning: Some(_) }
    ));
    fs::remove_file(asset).unwrap();
    assert!(smart::load(&folder).is_err());
}

#[test]
fn saving_writes_a_thumbnail_next_to_the_project() {
    let root_fixture = crate::test_support::unique_temp_dir("thumbnail");
    let root = normal_path(root_fixture.path());
    let mut c = Controls::new_material();
    let albedo = egui::ColorImage::new(
        [512, 512],
        vec![egui::Color32::from_rgb(180, 90, 40); 512 * 512],
    );
    let height = egui::ColorImage::new(
        [512, 512],
        (0..512 * 512)
            .map(|i| egui::Color32::from_gray(((i % 512) / 2) as u8))
            .collect(),
    );
    c.cache_map_thumbnail(MapKind::Albedo, 1, &albedo);
    c.cache_map_thumbnail(MapKind::Height, 1, &height);
    let path = root.join("Brick.texelith.json");
    c.library_project_saved(&path);
    let thumb = read_image(
        &root.join("Brick.texelith.thumb.png"),
        texelith_io::ColorIntent::PhotoSrgb,
    )
    .expect("thumbnail written");
    assert_eq!(thumb.size, [THUMB_SIZE, THUMB_SIZE]);
    assert!(same_path(&c.library.settings.recent[0], &path));
}

#[test]
fn provenance_resolves_relative_first_and_reports_a_missing_source() {
    let root_fixture = crate::test_support::unique_temp_dir("resolve");
    let root = normal_path(root_fixture.path());
    fs::create_dir_all(root.join("Library")).unwrap();
    let source = root.join("Library/Brick.texelith.json");
    project(&source, "brick.png");
    let mut c = Controls::new_material();
    c.projects.path = Some(root.join("Scene.texelith.json"));
    let linked = SurfaceProvenance {
        flattened_from: None,
        path: root
            .join("moved/Brick.texelith.json")
            .to_string_lossy()
            .into(),
        relative_path: Some("Library/Brick.texelith.json".into()),
        digest: [1; 32],
    };
    assert_eq!(c.resolve_provenance(&linked), Some(source));
    let gone = SurfaceProvenance {
        relative_path: None,
        ..linked
    };
    assert_eq!(c.resolve_provenance(&gone), None);
}

#[test]
fn bake_worker_takes_half_the_adapter_budget_but_at_least_the_minimum() {
    use texelith_gpu::{GpuConfig, MIN_BUDGET_BYTES};
    const GIB: u64 = 1 << 30;
    let config = |budget_bytes| GpuConfig {
        budget_bytes,
        max_cache_entries: 77,
    };
    let bake = |budget| bake::bake_gpu_config(&config(budget));
    // An 8 GiB adapter budget leaves the main worker its half.
    assert_eq!(bake(8 * GIB).budget_bytes, 4 * GIB);
    assert_eq!(bake(3 * GIB).budget_bytes, 3 * GIB / 2);
    // Small or default budgets never drop below the 1 GiB floor.
    assert_eq!(bake(GIB + GIB / 2).budget_bytes, MIN_BUDGET_BYTES);
    assert_eq!(bake(MIN_BUDGET_BYTES).budget_bytes, MIN_BUDGET_BYTES);
    assert_eq!(
        bake::bake_gpu_config(&GpuConfig::default()).budget_bytes,
        MIN_BUDGET_BYTES
    );
    // Everything else follows the adapter configuration.
    assert_eq!(bake(8 * GIB).max_cache_entries, 77);
}

/// A real saved project: one photo asset and the default photo material.
fn source_project(folder: &Path, name: &str, rgb: [u8; 3]) -> PathBuf {
    let pixels: Vec<u8> = [rgb[0], rgb[1], rgb[2], 255].repeat(32 * 32);
    let png = encode_png8(32, 32, PngChannels::Rgba, PngColorIntent::Srgb, &pixels).unwrap();
    fs::write(folder.join(format!("{name}.png")), png).unwrap();
    let source = SourceDescriptor::from_rgba8(
        &pixels,
        Extent::new(32, 32).unwrap(),
        InputInterpretation::SrgbPhoto,
    )
    .unwrap();
    let graph = material_from_source(source.clone()).unwrap();
    let document = ProjectFile {
        format: "texelith.project".into(),
        schema_version: 1,
        kind: texelith_core::DocumentKind::Material,
        graph: graph.clone().into(),
        layers: Default::default(),
        model: None,
        assets: vec![AssetRef {
            id: 1,
            relative_path: format!("{name}.png"),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        }],
        export: BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&graph, &[])
            .unwrap(),
        view: ViewState::default().into(),
    };
    let path = folder.join(format!("{name}{PROJECT_SUFFIX}"));
    texelith_io::project_io::save_project(&path, &document).unwrap();
    path
}

fn device() -> (Arc<wgpu::Device>, Arc<wgpu::Queue>) {
    let backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::PRIMARY
    };
    let mut instance = wgpu::InstanceDescriptor::new_without_display_handle();
    instance.backends = backends;
    let instance = wgpu::Instance::new(instance);
    let adapter = crate::material_ui::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .find(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
        .unwrap();
    let (device, queue) =
        crate::material_ui::block_on(adapter.request_device(&Default::default())).unwrap();
    (Arc::new(device), Arc::new(queue))
}

fn run_bakes(baker: &mut Baker, c: &mut Controls, device: &wgpu::Device) {
    let deadline = Instant::now() + std::time::Duration::from_secs(90);
    while baker.busy() || !c.library.queue.is_empty() {
        baker.tick(c);
        device.poll(wgpu::PollType::Poll).unwrap();
        assert!(
            Instant::now() < deadline,
            "bake timed out: {}",
            c.library.feedback
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn baking_a_saved_project_writes_its_maps_and_adds_a_linked_set() {
    if crate::gpu_availability::skip_if_no_gpu() {
        return;
    }
    let root_fixture = crate::test_support::unique_temp_dir("bake");
    let root = normal_path(root_fixture.path());
    let library = root.join("Library");
    fs::create_dir_all(&library).unwrap();
    let source = source_project(&library, "Brick", [150, 70, 40]);
    let (device, queue) = device();
    let mut baker = Baker::new(device.clone(), queue, &texelith_gpu::GpuConfig::default());
    let mut c = Controls::new_material();
    c.library.default_folder = Some(library.clone());
    c.queue_bake(BakeJob {
        source: source.clone(),
        purpose: BakePurpose::Add { above: None },
    });
    run_bakes(&mut baker, &mut c, &device);
    assert!(c.library.feedback.is_empty(), "{}", c.library.feedback);
    let digest = project_digest(&source, &mut Default::default()).unwrap();
    let folder = library.join(".cache").join(hex(&digest));
    for name in ["albedo", "normal", "height", "roughness", "metallic", "ao"] {
        assert!(folder.join(format!("{name}.png")).is_file(), "{name} baked");
    }
    assert!(folder.join(BAKE_MARKER).is_file());
    assert!(
        folder.join("thumb.png").is_file(),
        "a library thumbnail comes with it"
    );
    // Nothing is left in staging.
    let leftovers = fs::read_dir(library.join(".cache"))
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".partial")
        })
        .count();
    assert_eq!(leftovers, 0);
    // Every baked file decodes in the slot a set import puts it in.
    let baked = bake::baked_maps(&folder, &source, digest);
    assert_eq!(baked.iter().count(), 6);
    assert_eq!(baked.provenance.as_ref().unwrap().digest, digest);
    for (port, path) in baked.iter() {
        let kind = match port {
            texelith_core::OutputPort::Albedo => crate::material_ui::ImportKind::Photo,
            texelith_core::OutputPort::Normal => crate::material_ui::ImportKind::Normal,
            _ => crate::material_ui::ImportKind::Height,
        };
        crate::material_ui::decode_source(
            path,
            kind,
            texelith_core::NormalConvention::OpenGl,
            true,
        )
        .unwrap_or_else(|e| panic!("{port:?}: {e}"));
    }

    // A second add of the unchanged project reuses the cache: no GPU work,
    // the add request follows at once (refused here: no document is open).
    let _ = c.take_effects();
    c.queue_bake(BakeJob {
        source: source.clone(),
        purpose: BakePurpose::Add { above: None },
    });
    baker.tick(&mut c);
    assert!(!baker.busy() && c.library.running.is_none());
    assert!(c.library.queue.is_empty());
    assert!(
        !c.take_effects()
            .iter()
            .any(|e| matches!(e, Effect::Export { .. }))
    );
}
