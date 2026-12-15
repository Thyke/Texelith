use crate::gpu_availability;

use super::*;
use crate::command_adapter::UiAction;
use std::{sync::Mutex, time::Duration};

static GPU: Mutex<()> = Mutex::new(());

#[test]
fn eyedropper_reads_final_albedo_from_the_clicked_canvas_location() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    use crate::{inspectors::PaintPhase, workspace::color_picker};
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    let mut c = Controls::new_material();
    let extent = Extent::new(32, 32).unwrap();
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: [255, 0, 255, 255].repeat(1024).into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(extent).unwrap();
    h.decoded(&mut c, TypedSourceUpload { descriptor, pixels });
    h.until(&mut c, |r, _| r.publications > 0);
    c.select_paint_tool_shortcut(crate::inspectors::PaintTool::Brush);
    c.add_paint_layer();
    let expected = [0.125, 0.5, 0.75];
    c.inspectors.paint.color = expected;
    c.inspectors.brush.radius = 0.2;
    c.inspectors.brush.hardness = 1.0;
    c.paint_at([0.75, 0.5], PaintPhase::Begin);
    c.paint_at([0.75, 0.5], PaintPhase::End);
    let undo = c.session.history().undo_entries;
    let ctx = egui::Context::default();
    color_picker::open_armed_for_capture(&ctx);
    let canvas = egui::Rect::from_min_size(egui::pos2(420.0, 80.0), egui::vec2(320.0, 320.0));
    let point = egui::pos2(660.0, 240.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: point,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    let mut sample = [0.0; 3];
    for events in [
        vec![],
        vec![egui::Event::PointerMoved(point)],
        vec![button(true)],
        vec![button(false)],
    ] {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 540.0),
                )),
                ..Default::default()
            },
            |ui| {
                color_picker::swatch(ui, &mut sample);
                c.viewport_gestures(ui, canvas);
            },
        );
        output.textures_delta.clear();
    }
    assert!(c.inspectors.canvas_pick.is_some());
    h.until(&mut c, |_, _| {
        color_picker::sampled_for_test(&ctx).is_some()
    });
    assert_eq!(color_picker::sampled_for_test(&ctx), Some(expected));
    assert_eq!(c.session.history().undo_entries, undo);
}

#[test]
fn white_balance_pick_neutralises_the_clicked_photo_pixel_in_one_undo_step() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    let mut c = Controls::new_material();
    let extent = Extent::new(32, 32).unwrap();
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: [200, 160, 110, 255].repeat(1024).into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(extent).unwrap();
    h.decoded(&mut c, TypedSourceUpload { descriptor, pixels });
    h.until(&mut c, |r, _| r.publications > 0);
    c.action(UiAction::Request(CommandRequest::SelectMap {
        map: MapKind::Albedo,
    }));
    assert_eq!(c.white_balance_source().map(|(_, g)| g), Some([1.0; 3]));
    let undo = c.session.history().undo_entries;
    c.inspectors.white_balance_sampling = true;
    let ctx = egui::Context::default();
    let canvas = egui::Rect::from_min_size(egui::pos2(420.0, 80.0), egui::vec2(320.0, 320.0));
    let point = egui::pos2(560.0, 240.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: point,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    for events in [
        vec![],
        vec![egui::Event::PointerMoved(point)],
        vec![button(true)],
        vec![button(false)],
    ] {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 540.0),
                )),
                ..Default::default()
            },
            |ui| c.viewport_gestures(ui, canvas),
        );
        output.textures_delta.clear();
    }
    assert!(c.inspectors.canvas_pick.is_some());
    assert!(!c.inspectors.white_balance_sampling);
    h.until(&mut c, |_, c| {
        c.white_balance_source().is_some_and(|(_, g)| g != [1.0; 3])
    });
    let (_, gain) = c.white_balance_source().unwrap();
    let linear = |code: f32| ((code / 255. + 0.055) / 1.055).powf(2.4);
    let picked = [linear(200.), linear(160.), linear(110.)];
    let balanced: Vec<f32> = (0..3).map(|i| picked[i] * gain[i]).collect();
    for c in &balanced {
        assert!((c - balanced[1]).abs() < 3e-3, "{balanced:?} from {gain:?}");
    }
    assert_eq!(c.session.history().undo_entries, undo + 1);
    c.action(UiAction::Request(CommandRequest::Undo));
    assert_eq!(c.white_balance_source().map(|(_, g)| g), Some([1.0; 3]));
}

#[test]
fn mesh_picker_load_failure_is_visible_in_status_and_viewport() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    let mut c = Controls::new_material();
    h.decoded(&mut c, height_upload(0.5));
    h.until(&mut c, |r, _| r.publications > 0);
    c.action(UiAction::Request(CommandRequest::SetMode {
        mode: texelith_core::ViewMode::ThreeD,
    }));
    let previous_mesh = c.session().view_state().mesh.clone();
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/verify/mesh-picker");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("missing-uv.fbx");
    std::fs::write(
        &path,
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: { FBXHeaderVersion: 1003 FBXVersion: 7400 }
Objects: {
    Geometry: 1, "Geometry::Triangle", "Mesh" {
        Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
    }
    Model: 2, "Model::Triangle", "Mesh" { Version: 232 }
}
Connections: {
    C: "OO",1,2
    C: "OO",2,0
}"#,
    )
    .unwrap();
    c.workspace.preview_picker_path = Some(path);
    c.browse_preview_asset(true);
    assert!(c.workspace.requested_mesh_picker);
    let deadline = Instant::now() + Duration::from_secs(5);
    while c.preview.mesh_error.is_none() {
        h.runtime
            .with_viewport(&mut c, |viewport, c| viewport.tick_assets(c));
        assert!(Instant::now() < deadline, "timed out loading mesh");
        std::thread::sleep(Duration::from_millis(1));
    }
    let error = "The model has no UV set 0. Export it with UVs.";
    assert_eq!(c.preview.mesh_error.as_deref(), Some(error));
    assert_eq!(c.session().view_state().mesh, previous_mesh);

    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        },
        |ui| {
            c.show(ui);
            crate::workspace::center_slot(ui, |ui| {
                c.viewport_controls(ui);
                ui.allocate_space(ui.available_size());
            });
        },
    );
    output.textures_delta.clear();
    let visible_errors = output.shapes.iter().filter(
        |shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == error),
    );
    assert_eq!(visible_errors.count(), 2);
}

#[test]
fn studio_split_pairs_selected_map_with_lit_material_and_refreshes_selection() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    let mut c = Controls::new_material();
    h.decoded(&mut c, height_upload(0.5));
    h.until(&mut c, |r, _| r.publications > 0);
    c.action(UiAction::Request(CommandRequest::CaptureA {}));
    let capture = c.session().view_state().capture_a;
    let history = c.session().history().undo_entries;
    c.preview.split_view = true;
    c.preview.compare_enabled = true;
    c.action(UiAction::Request(CommandRequest::SetMode {
        mode: texelith_core::ViewMode::ThreeD,
    }));
    h.runtime.viewport_mut(&mut c).set_extent(Extent {
        width: 96,
        height: 128,
    });
    let mut previous = None;
    for map in [MapKind::Height, MapKind::Normal] {
        c.action(UiAction::Request(CommandRequest::SelectMap { map }));
        let baseline = c.gpu_viewport().expect("viewport").publications;
        h.until(&mut c, |_, viewport| {
            viewport.gpu_viewport().expect("viewport").publications > baseline
        });
        assert!(
            c.gpu_viewport().expect("viewport").error.is_none(),
            "{:?}",
            c.gpu_viewport().expect("viewport").error
        );
        let (left, right) = h
            .runtime
            .viewport_mut(&mut c)
            .take_ready()
            .expect("paired frame");
        let right = right.expect("lit pane");
        assert_eq!(left.generation, right.generation);
        assert_eq!(left.extent, right.extent);
        assert_eq!(
            left.extent,
            Extent {
                width: 96,
                height: 128
            }
        );
        let map_pixels = crate::compare::smoke::readback(&h.device, &h.queue, &left).unwrap();
        let lit_pixels = crate::compare::smoke::readback(&h.device, &h.queue, &right).unwrap();
        assert_ne!(
            map_pixels, lit_pixels,
            "Split must show different map/lit content"
        );
        if map == MapKind::Height {
            assert!(
                map_pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[0] == p[1] && p[1] == p[2])
            );
        } else {
            assert_ne!(
                previous.as_ref().unwrap(),
                &map_pixels,
                "map selection refreshes left pane"
            );
        }
        previous = Some(map_pixels);
    }
    assert_eq!(c.session().view_state().capture_a, capture);
    assert_eq!(c.session().history().undo_entries, history);
}

#[path = "thumbnail_tests.rs"]
mod thumbnails;

#[path = "defaults_tests.rs"]
mod defaults;

#[path = "live_drag_tests.rs"]
mod live_drag;

struct Harness {
    runtime: MaterialIntegration,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

impl Harness {
    fn new() -> Self {
        let backends = if cfg!(windows) {
            wgpu::Backends::DX12
        } else {
            wgpu::Backends::PRIMARY
        };
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = super::super::block_on(instance.enumerate_adapters(backends))
            .into_iter()
            .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
            .min_by_key(|a| a.get_info().device_type != wgpu::DeviceType::DiscreteGpu)
            .expect("T-061 regressions require a native GPU");
        eprintln!("T-061 regression adapter: {:?}", adapter.get_info());
        let (device, queue) =
            super::super::block_on(adapter.request_device(&Default::default())).unwrap();
        let device = Arc::new(device);
        let queue = Arc::new(queue);
        let gpu =
            Arc::new(GpuWorker::spawn(device.clone(), queue.clone(), Default::default()).unwrap());
        let runtime = MaterialIntegration::new(gpu, device.clone(), queue.clone()).unwrap();
        Self {
            runtime,
            device,
            queue,
        }
    }

    fn decoded(&mut self, c: &mut Controls, upload: TypedSourceUpload) -> ImportToken {
        // These publication fixtures poll the 2D presenter without a viewport render loop.
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::TwoD,
        }));
        c.preview.split_view = false;
        c.open_image("injected-decoded-source.exr".into());
        let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
            panic!("import must emit LoadImage")
        };
        self.runtime.latest_import = Some(token);
        // Inject a decoded result at the same boundary as Event::Loaded;
        // GPU admission, asynchronous validation and acknowledgement stay real.
        self.runtime.loaded(c, token, Ok(upload));
        token
    }

    fn until(&mut self, c: &mut Controls, done: impl Fn(&MaterialIntegration, &Controls) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.runtime.tick(c);
            if done(&self.runtime, c) {
                break;
            }
            assert!(Instant::now() < deadline, "{}", self.runtime.status);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.runtime.gpu.close();
        self.runtime.gpu.join().unwrap();
    }
}

fn height_upload(offset: f32) -> TypedSourceUpload {
    let extent = Extent {
        width: 32,
        height: 32,
    };
    let values: Vec<_> = (0..1024)
        .map(|i| offset + 0.125 * (std::f32::consts::TAU * (i % 32) as f32 / 32.0).sin())
        .collect();
    let pixels = TypedSourcePixels::HeightF32(values.into());
    let descriptor = pixels.descriptor(extent).unwrap();
    TypedSourceUpload { descriptor, pixels }
}

#[test]
fn atlas_library_detection_prefers_separate_opacity_and_reuses_albedo_alpha() {
    use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/verify/atlas-fixture/alpha-case");
    std::fs::create_dir_all(&folder).unwrap();
    let albedo = folder.join("test_albedo.png");
    let mask = folder.join("test_cutout.png");
    let write = |alpha| {
        let rgba = [80, 120, 40, alpha].repeat(16 * 16);
        std::fs::write(
            &albedo,
            encode_png8(16, 16, PngChannels::Rgba, PngColorIntent::Srgb, &rgba).unwrap(),
        )
        .unwrap();
    };
    write(255);
    assert!(crate::controls::detect_material_set(vec![albedo.clone()], 2048).is_none());
    write(110);
    let files = crate::controls::detect_material_set(vec![albedo.clone()], 2048).unwrap();
    let SurfaceImport::Set(maps) = decode_surface(
        &SurfaceImport::Set(Box::new(files)),
        source_quota(256 << 20),
        None,
    )
    .unwrap()
    .0
    else {
        panic!("imported set");
    };
    assert_eq!(
        maps.opacity.unwrap().1.descriptor,
        maps.albedo.unwrap().1.descriptor
    );
    let files = crate::controls::detect_material_set(vec![albedo, mask.clone()], 2048).unwrap();
    assert_eq!(files.opacity, Some(mask));
}

fn write_set_albedo(path: &Path) {
    use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
    let rgb: Vec<u8> = (0..64 * 64)
        .flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 90])
        .collect();
    let png = encode_png8(64, 64, PngChannels::Rgb, PngColorIntent::Srgb, &rgb).unwrap();
    std::fs::write(path, png).unwrap();
}

fn decode_set(
    albedo: &Path,
    height: &Path,
    cache: &Path,
) -> (SurfaceMaps<(PathBuf, TypedSourceUpload)>, Vec<String>) {
    let files = SurfaceMaps {
        albedo: Some(albedo.to_owned()),
        height: Some(height.to_owned()),
        ..Default::default()
    };
    let (SurfaceImport::Set(maps), warnings) = decode_surface(
        &SurfaceImport::Set(Box::new(files)),
        source_quota(256 << 20),
        Some(cache),
    )
    .unwrap() else {
        panic!("imported set");
    };
    (*maps, warnings)
}

#[test]
fn megascans_piz_float_displacement_imports_as_the_set_height() {
    use exr::prelude::{
        Blocks, Compression, Encoding, Image, Layer, LayerAttributes, LineOrder, SpecificChannels,
        WritableImage,
    };
    let dir = crate::test_support::unique_temp_dir("piz-displacement");
    let albedo = dir.join("smspdebp_2K_Albedo.png");
    let height = dir.join("smspdebp_2K_Displacement.exr");
    write_set_albedo(&albedo);
    let value = |x: usize, y: usize| (x as f32 - 20.0) * 0.03125 + (y * y) as f32 / 512.0;
    // Megascans layout: one R channel, float32 samples, PIZ scanline blocks.
    let layer = Layer::new(
        (64, 64),
        LayerAttributes::default(),
        Encoding {
            compression: Compression::PIZ,
            blocks: Blocks::ScanLines,
            line_order: LineOrder::Increasing,
        },
        SpecificChannels::build()
            .with_channel("R")
            .with_pixel_fn(|p| (value(p.x(), p.y()),)),
    );
    Image::from_layer(layer)
        .write()
        .non_parallel()
        .to_file(&height)
        .unwrap();
    let cache = dir.join("cache");
    let (maps, warnings) = decode_set(&albedo, &height, &cache);
    assert!(warnings.is_empty(), "{warnings:?}");
    let (path, upload) = maps.height.unwrap();
    assert!(
        path.starts_with(cache.join("set-maps")),
        "{}",
        path.display()
    );
    assert_eq!(upload.descriptor.extent, Extent::new(64, 64).unwrap());
    assert_eq!(
        upload.descriptor.interpretation,
        InputInterpretation::LinearHeight
    );
    let TypedSourcePixels::HeightF32(values) = &upload.pixels else {
        panic!("expected float height");
    };
    for (i, actual) in values.iter().enumerate() {
        assert_eq!(*actual, value(i % 64, i / 64), "pixel {i}");
    }
    // A reopened document decodes the recorded cache file to the same source.
    let reopened = decode_source(&path, ImportKind::Height, NormalConvention::OpenGl, true);
    assert_eq!(reopened.unwrap().descriptor, upload.descriptor);
}

/// Imports a real downloaded set in place, read-only. Run with
/// `TEXELITH_REAL_SET=<set folder> cargo test -- --ignored real_material_set`.
#[test]
#[ignore = "needs TEXELITH_REAL_SET pointing at a local material set folder"]
fn real_material_set_imports_its_displacement_as_height() {
    let folder = PathBuf::from(std::env::var_os("TEXELITH_REAL_SET").unwrap());
    let files = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let files = crate::controls::detect_material_set(files, 2048).unwrap();
    let height = files.height.clone().unwrap();
    let cache = crate::test_support::unique_temp_dir("real-set-cache");
    let (SurfaceImport::Set(maps), warnings) = decode_surface(
        &SurfaceImport::Set(Box::new(files)),
        source_quota(4 << 30),
        Some(&cache),
    )
    .unwrap() else {
        panic!("imported set");
    };
    assert!(warnings.is_empty(), "{warnings:?}");
    let (path, upload) = maps.height.unwrap();
    let TypedSourcePixels::HeightF32(values) = &upload.pixels else {
        panic!("expected float height from {}", height.display());
    };
    let (min, max) = values
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    eprintln!(
        "{} -> {} {:?} range {min}..{max}",
        height.display(),
        path.display(),
        upload.descriptor.extent
    );
    assert!(max > min, "displacement must vary");
}

#[test]
fn unreadable_set_height_derives_height_from_the_albedo_and_warns() {
    let dir = crate::test_support::unique_temp_dir("height-fallback");
    let albedo = dir.join("smspdebp_2K_Albedo.png");
    let height = dir.join("smspdebp_2K_Displacement.exr");
    write_set_albedo(&albedo);
    std::fs::write(&height, b"not an exr file").unwrap();
    let (maps, warnings) = decode_set(&albedo, &height, &dir.join("cache"));
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].contains("smspdebp_2K_Displacement.exr"),
        "{warnings:?}"
    );
    let (path, upload) = maps.height.unwrap();
    assert_eq!(path, albedo);
    let derived = decode_source(&albedo, ImportKind::Height, NormalConvention::OpenGl, true);
    assert_eq!(upload.descriptor, derived.unwrap().descriptor);
    assert_eq!(
        upload.descriptor.interpretation,
        InputInterpretation::LinearHeight
    );
    assert_eq!(
        maps.albedo.unwrap().1.descriptor.interpretation,
        InputInterpretation::SrgbPhoto
    );

    // Without an albedo to derive from, the set still fails with the file named.
    let files = SurfaceMaps {
        height: Some(height.clone()),
        roughness: Some(albedo),
        ..Default::default()
    };
    let error = decode_surface(
        &SurfaceImport::Set(Box::new(files)),
        source_quota(256 << 20),
        Some(&dir.join("cache")),
    )
    .err()
    .unwrap();
    assert!(error.contains("smspdebp_2K_Displacement.exr"), "{error}");
}

#[test]
fn material_set_with_a_failed_decode_leaves_the_document_untouched() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    let mut c = Controls::new_material();
    h.decoded(&mut c, height_upload(0.5));
    h.until(&mut c, |r, _| r.publications > 0);
    let revision = c.session().document_revision();
    let history = c.session().history().undo_entries;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence/F-4c");
    std::fs::create_dir_all(&root).unwrap();
    let good = root.join("valid_diff.png");
    let bad = root.join("bad_rough.png");
    let bytes = texelith_io::encoders::encode_png8(
        16,
        16,
        texelith_io::encoders::PngChannels::Rgb,
        texelith_io::encoders::PngColorIntent::Srgb,
        &[128; 16 * 16 * 3],
    )
    .unwrap();
    std::fs::write(&good, bytes).unwrap();
    std::fs::write(&bad, b"broken image").unwrap();
    c.request_material_set(SurfaceMaps {
        albedo: Some(good),
        roughness: Some(bad),
        ..Default::default()
    });
    h.until(&mut c, |r, _| !r.loading_surface);
    assert!(
        c.messages.command.contains("bad_rough.png"),
        "{}",
        c.messages.command
    );
    assert_eq!(c.session().document_revision(), revision);
    assert_eq!(c.session().history().undo_entries, history);
    assert!(c.session().layer_document().unwrap().layers.is_empty());
}

#[test]
fn failed_async_upload_preserves_session_and_allows_the_next_import() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    let mut c = Controls::new_material();
    h.decoded(&mut c, height_upload(0.5));
    h.until(&mut c, |r, _| r.publications > 0);
    let normal = c
        .session()
        .snapshot()
        .unwrap()
        .graph
        .material_nodes()
        .iter()
        .find(|n| matches!(n.params, MaterialNodeParams::NormalFromHeight { .. }))
        .unwrap()
        .id;
    let publications = h.runtime.publications;
    c.action(UiAction::Change {
        address: ParameterAddress {
            node: normal,
            parameter: ParameterId::Strength,
        },
        value: ParameterValue::Float(0.25),
    });
    h.until(&mut c, |r, _| r.publications > publications);
    let before = c.session().snapshot().unwrap();
    let history = c.session().history();
    let preview = h.runtime.image.clone();
    assert_eq!(history.undo_entries, 1);

    // Length validation succeeds synchronously; content validation fails on the GPU worker.
    let mut bad = height_upload(2.0);
    bad.descriptor.content_hash = [99; 32];
    h.decoded(&mut c, bad);
    assert_eq!(
        c.session().snapshot(),
        Some(before.clone()),
        "queued upload must not commit"
    );
    assert_eq!(c.session().history(), history);
    h.until(&mut c, |r, _| r.status.contains("failed"));
    assert_eq!(c.session().snapshot(), Some(before.clone()));
    assert_eq!(c.session().history(), history);
    assert_eq!(h.runtime.image, preview);
    assert!(h.runtime.ready);
    assert!(h.runtime.pending_upload.is_none());

    let publications = h.runtime.publications;
    h.decoded(&mut c, height_upload(-2.0));
    h.until(&mut c, |r, _| r.publications > publications);
    assert_ne!(c.session().snapshot(), Some(before));
    assert_eq!(c.session().history().undo_entries, 0);
}

#[test]
fn signed_and_hdr_exr_heights_reach_height_normal_and_ao_without_clipping() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let _serial = GPU.lock().unwrap_or_else(|e| e.into_inner());
    let h = Harness::new();
    let dir = crate::test_support::unique_temp_dir("signed-hdr");
    let mut c = Controls::new_material();
    for (id, offset) in [(1, -3.0), (2, 2.0)] {
        let upload = height_upload(offset);
        let TypedSourcePixels::HeightF32(values) = &upload.pixels else {
            unreachable!()
        };
        let path = dir.join(format!("signed-hdr-{offset}.exr"));
        std::fs::write(
            &path,
            texelith_io::encoders::encode_exr32(32, 32, values).unwrap(),
        )
        .unwrap();
        let upload =
            presenter::decode(&path, ImportKind::Height, NormalConvention::OpenGl).unwrap();
        h.runtime.gpu.install_typed_source(upload.clone()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(event) = h.runtime.gpu.try_event() {
                assert!(
                    matches!(event, WorkerEvent::SourceReady { content_hash } if content_hash == upload.descriptor.content_hash)
                );
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        c.open_image(path.clone());
        let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
            panic!()
        };
        c.complete_import(token, upload.descriptor).unwrap();
        c.action(UiAction::Request(CommandRequest::ConfigureMaterial {
            seamless: false,
            painted_mask: false,
        }));
        let snapshot = c.session().snapshot().unwrap();
        let mut request =
            super::super::request(snapshot.clone(), MapKind::Height, id, Quality::Full).unwrap();
        request.outputs = [MapKind::Height, MapKind::Normal, MapKind::Ao]
            .into_iter()
            .map(|map| (map, snapshot.graph.material_outputs().unwrap()[&map]))
            .collect();
        h.runtime.gpu.request_material(request).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let bundle = loop {
            if let Some(event) = h.runtime.gpu.try_event() {
                panic!("{event:?}");
            }
            if let Some(bundle) = h.runtime.gpu.try_latest_material() {
                break bundle;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        let height = presenter::read_texture(
            &h.device,
            &h.queue,
            bundle.outputs[&MapKind::Height].texture(),
        )
        .unwrap();
        for (actual, expected) in height.iter().zip(values.iter()) {
            assert!(
                (actual[0] - expected).abs() < 1e-6,
                "offset {offset}: {} != {expected}",
                actual[0]
            );
        }
        let normal = presenter::read_texture(
            &h.device,
            &h.queue,
            bundle.outputs[&MapKind::Normal].texture(),
        )
        .unwrap();
        assert!(
            normal.iter().any(|p| p[0].abs() > 0.1),
            "height variation must produce slopes"
        );
        assert!(
            normal
                .iter()
                .all(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2] - 1.0).abs() < 0.002)
        );
        let ao =
            presenter::read_texture(&h.device, &h.queue, bundle.outputs[&MapKind::Ao].texture())
                .unwrap();
        assert!(
            ao.iter().any(|p| p[0] < 0.99),
            "varying height must occlude"
        );
        std::fs::remove_file(path).unwrap();
    }
}
