//! B-7 evidence, captured on request:
//!
//! `TEXELITH_B7_EVIDENCE=<folder> cargo test -p texelith-ui-egui --lib
//! --features harness -- --ignored capture_b7_evidence --nocapture`
//!
//! The built-in Sphere is baked by Texelith's own GPU mesh-map baker, and the
//! bake is written out with baker-style file names (one of them at half size).
//! A model document of the same sphere imports that folder through the confirm
//! list, picks two Color ID colours from the imported ID map, and the material
//! worker renders the masked result. The confirm list and the Export panel with
//! auto-export are rendered by egui's own wgpu renderer in English and Turkish.
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    watch::{AutoJob, LastExport},
    workspace::model::IdPick,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::*;
use texelith_gpu::{mesh_maps::*, *};
use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};

const SECTORS: u32 = 6;

fn wait<T>(mut read: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(result) = read() {
            return result;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1. } else { -1. };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    match exponent {
        0 => sign * mantissa * 2f32.powi(-24),
        31 => f32::NAN,
        _ => sign * (1. + mantissa / 1024.) * 2f32.powi(exponent - 15),
    }
}

/// Tight rows of one array layer of `texture`, `bpp` bytes per texel.
fn read_layer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    layer: u32,
    bpp: u32,
) -> Vec<u8> {
    let tight = texture.width() * bpp;
    let pitch = tight.div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("B-7 evidence readback"),
        size: u64::from(pitch) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(texture.height()),
            },
        },
        wgpu::Extent3d {
            width: texture.width(),
            height: texture.height(),
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .unwrap();
    receive
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    mapped
        .chunks_exact(pitch as usize)
        .flat_map(|row| row[..tight as usize].to_vec())
        .collect()
}

/// An `Rgba16Float` layer as linear RGBA.
fn read_float(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    layer: u32,
) -> Vec<[f32; 4]> {
    read_layer(device, queue, texture, layer, 8)
        .as_chunks::<8>()
        .0
        .iter()
        .map(|p| std::array::from_fn(|c| half(u16::from_le_bytes([p[2 * c], p[2 * c + 1]]))))
        .collect()
}

fn write_rgba(path: &Path, width: u32, height: u32, rgba: &[u8], srgb: bool) {
    let intent = if srgb {
        PngColorIntent::Srgb
    } else {
        PngColorIntent::Linear
    };
    let png = encode_png8(width, height, PngChannels::Rgba, intent, rgba).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, png).unwrap();
}

fn unit(value: f32) -> u8 {
    (value.clamp(0., 1.) * 255.).round() as u8
}

/// Box-filter `rgba` down by two.
fn halve(rgba: &[u8], size: u32) -> Vec<u8> {
    let (s, h) = (size as usize, size as usize / 2);
    let mut out = Vec::with_capacity(h * h * 4);
    for y in 0..h {
        for x in 0..h {
            for c in 0..4 {
                let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(dx, dy)| u32::from(rgba[((2 * y + dy) * s + 2 * x + dx) * 4 + c]))
                    .sum();
                out.push((sum / 4) as u8);
            }
        }
    }
    out
}

/// The built-in Sphere, split into longitude sectors as geometry parts.
fn sphere() -> ModelGeometry {
    let mesh = pbr::primitive(&PreviewMesh::Sphere).unwrap();
    let triangle_parts = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [x, z] = [0, 2].map(|axis| {
                triangle
                    .iter()
                    .map(|&i| mesh.vertices[i as usize].position[axis])
                    .sum::<f32>()
            });
            let turn = (x.atan2(z) / std::f32::consts::TAU).rem_euclid(1.);
            ((turn * SECTORS as f32) as u32).min(SECTORS - 1)
        })
        .collect();
    ModelGeometry {
        mesh,
        triangle_parts,
    }
}

fn obj(geometry: &ModelGeometry) -> String {
    let mut text = String::from("# Texelith built-in Sphere\n");
    for v in &geometry.mesh.vertices {
        let [x, y, z] = v.position;
        let [nx, ny, nz] = v.normal;
        let [u, w] = v.uv;
        text += &format!("v {x} {y} {z}\nvn {nx} {ny} {nz}\nvt {u} {}\n", 1. - w);
    }
    for t in geometry.mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| i + 1);
        text += &format!("f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}\n");
    }
    text
}

/// One egui frame set rendered offscreen by egui-wgpu, as sRGB RGBA8.
fn render_ui(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
    c: &mut Controls,
    mut draw: impl FnMut(&mut Controls, &mut egui::Ui),
) -> Vec<u8> {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    // No time passes between these frames: show dialogs fully faded in.
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    let mut textures = egui::TexturesDelta::default();
    let mut last = None;
    for _ in 0..4 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0] as f32, size[1] as f32),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| draw(c, ui),
        );
        textures.append(std::mem::take(&mut output.textures_delta));
        last = Some(output);
    }
    let output = last.unwrap();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = egui_wgpu::Renderer::new(device, format, Default::default());
    for (id, deltas) in &textures.set {
        for delta in deltas {
            renderer.update_texture(device, queue, *id, delta);
        }
    }
    // Every delta is now on the GPU.
    textures.clear();
    let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point: output.pixels_per_point,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("B-7 evidence UI"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.02,
                        g: 0.02,
                        b: 0.025,
                        a: 1.,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        let mut pass = pass.forget_lifetime();
        renderer.render(&mut pass, &jobs, &screen);
    }
    queue.submit([encoder.finish()]);
    read_layer(device, queue, &target, 0, 4)
}

#[test]
#[ignore = "writes B-7 evidence; set TEXELITH_B7_EVIDENCE to a folder"]
fn capture_b7_evidence() {
    let Some(out) = std::env::var_os("TEXELITH_B7_EVIDENCE").map(PathBuf::from) else {
        eprintln!("TEXELITH_B7_EVIDENCE is not set");
        return;
    };
    let (device, queue) = crate::watch::tests::device().expect("a native GPU adapter");
    let bakes = out.join("baker-files");
    let _ = std::fs::remove_dir_all(&bakes);
    std::fs::create_dir_all(&bakes).unwrap();

    // 1. The app's own bake of the built-in Sphere, saved with baker names.
    let geometry = Arc::new(sphere());
    let size = 512u32;
    let extent = Extent::new(size, size).unwrap();
    let mut binding = ModelBinding {
        mesh: MeshAssetRef {
            relative_path: "sphere.obj".into(),
            content_hash: geometry.content_hash(),
        },
        texture_set: 0,
        extent,
        mesh_maps: MeshMapSet::default(),
    };
    let maps = MeshBakeCache::default()
        .bake(
            &device,
            &queue,
            binding.map_key(),
            &geometry,
            &ImportedMeshMaps::default(),
            |_| true,
        )
        .unwrap();
    let layer = |map: MeshMap| read_float(&device, &queue, maps.texture(), map as u32);
    let encode = |values: &[[f32; 4]], f: &dyn Fn([f32; 4]) -> [f32; 3]| -> Vec<u8> {
        values
            .iter()
            .flat_map(|&v| {
                let [r, g, b] = f(v);
                [unit(r), unit(g), unit(b), 255]
            })
            .collect()
    };
    let normal = encode(&layer(MeshMap::Normal), &|v| {
        [v[0] * 0.5 + 0.5, v[1] * 0.5 + 0.5, v[2] * 0.5 + 0.5]
    });
    let ao = encode(&layer(MeshMap::Ao), &|v| [v[0]; 3]);
    let curvature = encode(&layer(MeshMap::Curvature), &|v| [v[0], v[1], 0.]);
    let id = encode(&layer(MeshMap::Id), &|v| [v[0], v[1], v[2]]);
    let position = encode(&layer(MeshMap::Position), &|v| [v[0], v[1], v[2]]);
    write_rgba(
        &bakes.join("Sphere_normal_obj.png"),
        size,
        size,
        &normal,
        false,
    );
    // Exported at half size: the confirm list warns and resamples it.
    let small = halve(&ao, size);
    write_rgba(
        &bakes.join("Sphere_ambient_occlusion.png"),
        size / 2,
        size / 2,
        &small,
        false,
    );
    write_rgba(
        &bakes.join("Sphere_curvature.png"),
        size,
        size,
        &curvature,
        false,
    );
    write_rgba(&bakes.join("Sphere_materialID.png"), size, size, &id, false);
    write_rgba(
        &bakes.join("Sphere_position.png"),
        size,
        size,
        &position,
        false,
    );

    // 2. A model document of the same sphere imports the folder.
    let root = out.join("work");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mesh_path = root.join("sphere.obj");
    std::fs::write(&mesh_path, obj(&geometry)).unwrap();
    let mut c = Controls::new_material();
    c.library.default_folder = Some(root.join("library"));
    c.action(UiAction::Request(CommandRequest::SetWorkspace {
        mode: WorkspaceMode::Mix,
    }));
    let mesh = c.locator(mesh_path);
    c.action(UiAction::Request(CommandRequest::NewModel { mesh, extent }));
    wait(|| {
        c.poll_project_io();
        c.projects.model.is_some().then_some(())
    });
    let scan = |c: &mut Controls| {
        c.start_bake_import(vec![bakes.clone()]);
        wait(|| {
            c.poll_bake_import();
            let import = c.workspace.mix.model.bake_import.as_ref()?;
            (!import.rows.is_empty()).then_some(())
        });
    };
    for (turkish, locale) in [(false, "en-US"), (true, "tr-TR")] {
        crate::material_ui::labels::set_turkish(turkish);
        scan(&mut c);
        let rgba = render_ui(&device, &queue, [1000, 620], &mut c, |c, ui| {
            c.model_dialogs(ui);
        });
        write_rgba(
            &out.join(locale).join("b7-import-confirm-list.png"),
            1000,
            620,
            &rgba,
            true,
        );
    }
    crate::material_ui::labels::set_turkish(false);
    c.confirm_bake_import();
    wait(|| {
        c.poll_project_io();
        c.poll_bake_import();
        c.workspace.mix.model.bake_import.is_none().then_some(())
    });
    eprintln!("bake import: {}", c.projects.feedback);
    binding = c.session.model_binding().unwrap().clone();
    assert!(
        binding
            .mesh_maps
            .origins()
            .iter()
            .all(|origin| matches!(origin, MeshMapOrigin::Imported(_))),
        "{}",
        c.projects.feedback
    );

    // 3. Color ID: pick two sectors from the imported ID map.
    c.action(UiAction::Request(CommandRequest::AddMaterialSolid {
        values: SolidValues {
            albedo: [0.75, 0.08, 0.05],
            roughness: 0.65,
            metallic: 0.,
            height: 0.5,
        },
    }));
    let node = c.session.view_state().selected_layer.unwrap();
    // A hard mask edge, as in the GPU test: no height blending.
    c.action(UiAction::Change {
        address: ParameterAddress {
            node,
            parameter: ParameterId::HeightBlend,
        },
        value: ParameterValue::Bool(false),
    });
    c.action(UiAction::Request(CommandRequest::EditMaskItem {
        node,
        edit: MaskItemEdit::Add {
            id: 1,
            index: 0,
            kind: MaskItemKind::Component {
                source: MaskComponent::MeshId {
                    colour: [0.; 3],
                    tolerance: 0.02,
                },
                op: MaskOp::Normal,
                opacity: 1.,
            },
        },
    }));
    let sector_uv = |sector: u32| {
        let model = c.projects.model.as_ref().unwrap();
        (0..64)
            .flat_map(|y| (0..64).map(move |x| [(x as f32 + 0.5) / 64., (y as f32 + 0.5) / 64.]))
            .find(|&uv| {
                model.geometry.part_at_uv(uv).is_some() && {
                    let part = geometry.part_at_uv(uv);
                    part == Some(sector)
                }
            })
            .unwrap()
    };
    // Sectors 0 and 2, either side of sector 1 (+X), which the camera faces.
    let (first, second) = (sector_uv(0), sector_uv(2));
    for (uv, add) in [(first, false), (second, true)] {
        c.workspace.mix.model.id_pick = Some(IdPick { node, item: 1, add });
        c.model_id_pick_at(uv);
    }
    let model = c.projects.model.as_ref().unwrap().clone();
    let worker = GpuWorker::spawn(device.clone(), queue.clone(), GpuConfig::default()).unwrap();
    worker
        .bake_model_maps(
            binding.map_key(),
            model.geometry.clone(),
            model.imports.clone(),
        )
        .unwrap();
    wait(|| match worker.model_bake_status() {
        Some(ModelBakeStatus::Ready { .. }) => Some(()),
        Some(ModelBakeStatus::Failed(error)) => panic!("mesh bake: {error}"),
        _ => None,
    });
    let snapshot = c.session.snapshot().unwrap();
    let named = snapshot.graph.material_outputs().unwrap().clone();
    worker
        .request_material(MaterialRequest {
            job_id: JobId(1),
            request_id: 1,
            outputs: viewport_shared::MATERIAL_MAPS
                .iter()
                .map(|&kind| (kind, named[&kind]))
                .collect(),
            snapshot: Arc::new(snapshot.clone()),
            extent,
            quality: Quality::Full,
        })
        .unwrap();
    let material = Arc::new(wait(|| {
        if let Some(event) = worker.try_event() {
            panic!("material worker: {event:?}");
        }
        worker.try_latest_material()
    }));
    let albedo = read_float(
        &device,
        &queue,
        material.outputs[&MapKind::Albedo].texture(),
        0,
    );
    let uv_map: Vec<u8> = albedo
        .iter()
        .flat_map(|v| {
            let srgb = |c: f32| {
                let c = c.clamp(0., 1.);
                if c <= 0.003_130_8 {
                    12.92 * c
                } else {
                    1.055 * c.powf(1. / 2.4) - 0.055
                }
            };
            [unit(srgb(v[0])), unit(srgb(v[1])), unit(srgb(v[2])), 255]
        })
        .collect();
    write_rgba(
        &out.join("b7-color-id-uv-albedo.png"),
        size,
        size,
        &uv_map,
        true,
    );
    let view_extent = Extent::new(960, 720).unwrap();
    let mut view = c.session.view_state().clone();
    view.camera = Camera {
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: 0.3,
        distance: 3.4,
        target: [0.; 3],
    };
    worker
        .request_preview(PreviewRequest {
            job_id: material.job_id,
            generation: material.generation,
            request_id: 1,
            material: material.clone(),
            extent: view_extent,
            view,
            content: viewport_shared::PreviewContent::Mesh {
                settings: pbr::PbrSettings::default(),
                mesh: Arc::new(model.geometry.mesh.clone()),
                environment: Some(Arc::new(ibl::Environment::procedural())),
                exposure: 0.,
            },
        })
        .unwrap();
    let preview = wait(|| {
        if let Some(event) = worker.try_event() {
            panic!("preview worker: {event:?}");
        }
        worker.try_latest_preview()
    });
    let texture = preview.lease.texture();
    let pixels = read_layer(&device, &queue, texture, 0, 4);
    write_rgba(
        &out.join("b7-color-id-model.png"),
        texture.width(),
        texture.height(),
        &pixels,
        true,
    );
    let items = c
        .session
        .layer_document()
        .unwrap()
        .layers
        .layer(LayerId(node.0))
        .unwrap()
        .mask
        .clone();
    std::fs::write(
        out.join("b7-color-id-mask.json"),
        serde_json::to_vec_pretty(&items).unwrap(),
    )
    .unwrap();
    drop(preview);
    worker.close();
    let _ = worker.join();

    // 4. Auto-export in the Export panel, after a finished auto-export.
    c.watch.auto_export = true;
    c.watch.idle = true;
    c.watch.last = Some(LastExport {
        options: crate::export_jobs::ExportOptions {
            destination: root.join("Exports").join("Sphere"),
            ..c.export_options().clone()
        },
        revision: c.session.document_revision(),
    });
    c.watch.job = AutoJob::Idle;
    c.watch.finished = Some(Instant::now());
    for (turkish, locale) in [(false, "en-US"), (true, "tr-TR")] {
        crate::material_ui::labels::set_turkish(turkish);
        let status = c.auto_export_status().unwrap();
        let rgba = render_ui(&device, &queue, [480, 700], &mut c, |c, ui| {
            egui::Frame::new().inner_margin(12.).show(ui, |ui| {
                c.show_material_export(ui);
            });
        });
        write_rgba(
            &out.join(locale).join("b7-auto-export-panel.png"),
            480,
            700,
            &rgba,
            true,
        );
        eprintln!("{locale} status bar: {status}");
        std::fs::write(out.join(locale).join("b7-status-bar.txt"), status).unwrap();
    }
    crate::material_ui::labels::set_turkish(false);
}
