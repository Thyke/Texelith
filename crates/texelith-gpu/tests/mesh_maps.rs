#[allow(dead_code)]
#[path = "support/abi.rs"]
mod abi;
#[path = "mvp_t057/gpu.rs"]
mod gpu;
#[path = "common/gpu_availability.rs"]
mod gpu_availability;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::*;
use texelith_gpu::{mesh_maps::*, *};

fn new_mesh() -> ModelGeometry {
    ModelGeometry {
        mesh: MeshData {
            vertices: vec![],
            indices: vec![],
        },
        triangle_parts: vec![],
    }
}

fn quad(
    mesh: &mut ModelGeometry,
    center: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    rect: [f32; 4],
    part: u32,
    subdivisions: u32,
) {
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let unit = |vector: [f32; 3]| {
        let length = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        vector.map(|v| v / length)
    };
    let normal = unit(n);
    let tangent = unit(u);
    let base = mesh.mesh.vertices.len() as u32;
    let columns = subdivisions + 1;
    for row in 0..columns {
        for col in 0..columns {
            let x = col as f32 / subdivisions as f32;
            let y = row as f32 / subdivisions as f32;
            mesh.mesh.vertices.push(Vertex {
                position: std::array::from_fn(|i| {
                    center[i] + u[i] * (2. * x - 1.) + v[i] * (2. * y - 1.)
                }),
                uv: [rect[0] + rect[2] * x, rect[1] + rect[3] * y],
                normal,
                tangent: [tangent[0], tangent[1], tangent[2], 1.],
            });
        }
    }
    for row in 0..subdivisions {
        for col in 0..subdivisions {
            let index = base + row * columns + col;
            mesh.mesh.indices.extend([
                index,
                index + 1,
                index + columns,
                index + 1,
                index + columns + 1,
                index + columns,
            ]);
            mesh.triangle_parts.extend([part; 2]);
        }
    }
}

const FACES: [[[f32; 3]; 3]; 6] = [
    [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
    [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
    [[0., 1., 0.], [1., 0., 0.], [0., 0., -1.]],
    [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
    [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
    [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
];

fn cube(subdivisions: u32) -> ModelGeometry {
    let mut mesh = new_mesh();
    for (i, [normal, u, v]) in FACES.into_iter().enumerate() {
        let rect = [
            0.04 + (i % 3) as f32 / 3.,
            0.06 + (i / 3) as f32 * 0.5,
            0.24,
            0.33,
        ];
        quad(&mut mesh, normal, u, v, rect, (i % 2) as u32, subdivisions);
    }
    mesh
}

fn stepped_mesh() -> ModelGeometry {
    let cells = [[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [-0.5, 0.5, 0.]];
    let half = [0.5, 0.5, 0.75];
    let mut mesh = new_mesh();
    let mut face = 0;
    for center in cells {
        for [normal, u, v] in FACES {
            let adjacent =
                std::array::from_fn(|axis| center[axis] + 2. * half[axis] * normal[axis]);
            if cells.contains(&adjacent) {
                continue;
            }
            let position = std::array::from_fn(|axis| center[axis] + half[axis] * normal[axis]);
            let u = std::array::from_fn(|axis| u[axis] * half[axis]);
            let v = std::array::from_fn(|axis| v[axis] * half[axis]);
            let rect = [
                0.045 + (face % 4) as f32 * 0.25,
                0.045 + (face / 4) as f32 * 0.25,
                0.16,
                0.16,
            ];
            quad(&mut mesh, position, u, v, rect, (face % 3) as u32, 4);
            face += 1;
        }
    }
    mesh
}

fn binding(mesh: &ModelGeometry, extent: Extent) -> ModelBinding {
    ModelBinding {
        mesh: MeshAssetRef {
            relative_path: "test.obj".into(),
            content_hash: mesh.content_hash(),
        },
        texture_set: 0,
        extent,
        mesh_maps: MeshMapSet::default(),
    }
}

fn bake(
    gpu: &gpu::Gpu,
    cache: &mut MeshBakeCache,
    key: MeshMapKey,
    mesh: &ModelGeometry,
) -> Arc<BakedMeshMaps> {
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = cache.bake(
        &gpu.device,
        &gpu.queue,
        key,
        mesh,
        &Default::default(),
        |_| true,
    );
    gpu.wait();
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "mesh bake validation failed: {error:?}");
    result.unwrap()
}

fn read_map(gpu: &gpu::Gpu, maps: &BakedMeshMaps, map: MeshMap) -> Vec<[f64; 4]> {
    let source = maps.texture();
    let size = wgpu::Extent3d {
        depth_or_array_layers: 1,
        ..source.size()
    };
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: source.format(),
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let mut source = source.as_image_copy();
    source.origin.z = map as u32;
    encoder.copy_texture_to_texture(source, target.as_image_copy(), size);
    gpu.queue.submit([encoder.finish()]);
    gpu.read(&target)
}

fn at(values: &[[f64; 4]], extent: Extent, u: f32, v: f32) -> [f64; 4] {
    let x = (u * extent.width as f32) as usize;
    let y = (v * extent.height as f32) as usize;
    values[y * extent.width as usize + x]
}

fn wait<T>(mut read: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(result) = read() {
            return result;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "GPU worker did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn model_session(binding: &ModelBinding) -> Session {
    let mut session = Session::new();
    let mesh = OpaqueLocator("test".into());
    session
        .dispatch(CommandRequest::NewModel {
            mesh: mesh.clone(),
            extent: binding.extent,
        })
        .unwrap();
    session
        .complete_model_import(mesh, binding.extent, binding.mesh.clone())
        .unwrap();
    session
}

fn model_worker(gpu: &gpu::Gpu, binding: &ModelBinding, mesh: &Arc<ModelGeometry>) -> GpuWorker {
    let worker =
        GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default()).unwrap();
    worker
        .bake_model_maps(binding.map_key(), mesh.clone(), Arc::default())
        .unwrap();
    wait(|| match worker.model_bake_status() {
        Some(ModelBakeStatus::Ready { .. }) => Some(()),
        Some(ModelBakeStatus::Failed(error)) => panic!("mesh bake worker: {error}"),
        _ => None,
    });
    worker
}

fn set(session: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    session
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress { node, parameter },
            value,
            gesture: None,
        })
        .unwrap();
}

fn add_box_surface(
    worker: &GpuWorker,
    session: &mut Session,
    extent: Extent,
    normal: Option<SourceDescriptor>,
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> NodeId {
    let rgba8: Vec<_> = (0..extent.height)
        .flat_map(|y| {
            (0..extent.width)
                .flat_map(|x| pixel(x, y))
                .collect::<Vec<_>>()
        })
        .collect();
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: rgba8.into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = upload(worker, extent, pixels);
    let token = ImportToken(1);
    session
        .dispatch(CommandRequest::AddMaterialSet {
            token,
            files: Box::new(SurfaceMaps {
                albedo: Some(OpaqueLocator("surface".into())),
                normal: normal
                    .as_ref()
                    .map(|_| (OpaqueLocator("normal".into()), NormalConvention::OpenGl)),
                ..Default::default()
            }),
        })
        .unwrap();
    session
        .complete_material_set_import(
            token,
            SurfaceMaps {
                albedo: Some(descriptor),
                normal: normal.map(|source| (source, NormalConvention::OpenGl)),
                ..Default::default()
            },
        )
        .unwrap();
    let layer = session.view_state().selected_layer.unwrap();
    set(
        session,
        layer,
        ParameterId::HeightBlend,
        ParameterValue::Bool(false),
    );
    box_placement(session, layer, 1., 0.);
    layer
}

fn upload(worker: &GpuWorker, extent: Extent, pixels: TypedSourcePixels) -> SourceDescriptor {
    let descriptor = pixels.descriptor(extent).unwrap();
    worker
        .install_typed_source(TypedSourceUpload {
            descriptor: descriptor.clone(),
            pixels,
        })
        .unwrap();
    assert!(
        matches!(wait(|| worker.try_event()), WorkerEvent::SourceReady { content_hash } if descriptor.content_hash == content_hash)
    );
    descriptor
}

fn box_placement(session: &mut Session, layer: NodeId, scale: f32, seam_softness: f32) {
    set(
        session,
        layer,
        ParameterId::LayerPlacement,
        ParameterValue::Placement(Placement {
            projection: Projection::Box {
                scale,
                rotation: [0.; 3],
                seam_softness,
            },
            ..Default::default()
        }),
    );
}

fn evaluate(
    worker: &GpuWorker,
    session: &Session,
    id: u64,
    maps: &[MapKind],
) -> Arc<CompletedMaterial> {
    let snapshot = session.snapshot().unwrap();
    let named = snapshot.graph.material_outputs().unwrap();
    let outputs = maps.iter().map(|&kind| (kind, named[&kind])).collect();
    worker
        .request_material(MaterialRequest {
            job_id: JobId(id),
            request_id: id,
            snapshot: Arc::new(snapshot),
            outputs,
            extent: session.model_binding().unwrap().extent,
            quality: Quality::Full,
        })
        .unwrap();
    Arc::new(wait(|| {
        if let Some(event) = worker.try_event() {
            panic!("material worker: {event:?}");
        }
        worker.try_latest_material()
    }))
}

fn face_uv(face: usize) -> (f32, f32) {
    (
        0.16 + (face % 3) as f32 / 3.,
        0.225 + (face / 3) as f32 * 0.5,
    )
}

#[test]
fn box_projection_matches_each_cube_face_and_blends_between_axes() {
    gpu::with_gpu(|gpu| {
        let mut mesh = cube(1);
        // The positive Z island's mesh tangent points up. The projected
        // normal's +X slope must appear along -bitangent in that island.
        for vertex in &mut mesh.mesh.vertices[16..20] {
            vertex.tangent = [0., 1., 0., 1.];
        }
        // One patch with a 45-degree normal assigns equal weight to X and Z.
        quad(
            &mut mesh,
            [0.48, 0., 0.48],
            [0.08, 0., 0.],
            [0., 0.08, 0.],
            [0.09, 0.43, 0.2, 0.075],
            2,
            1,
        );
        for v in mesh.mesh.vertices.iter_mut().rev().take(4) {
            let d = std::f32::consts::FRAC_1_SQRT_2;
            v.normal = [d, 0., d];
            v.tangent = [d, 0., -d, 1.];
        }
        let mesh = Arc::new(mesh);
        let extent = Extent::new(128, 128).unwrap();
        let binding = binding(&mesh, extent);
        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        let normal = upload(
            &worker,
            extent,
            TypedSourcePixels::NormalRgb8 {
                pixels: [218, 128, 218].repeat(128 * 128).into(),
                convention: NormalConvention::OpenGl,
            },
        );
        let layer = add_box_surface(
            &worker,
            &mut session,
            extent,
            Some(normal),
            |x, _| match x {
                0..=53 => [255, 0, 0, 255],
                54..=73 => [0, 255, 0, 255],
                _ => [0, 0, 255, 255],
            },
        );
        let image = |id| {
            let material = evaluate(&worker, &session, id, &[MapKind::Albedo]);
            gpu.read(material.outputs[&MapKind::Albedo].texture())
        };
        let hard = image(1);
        for face in 0..6 {
            let (u, v) = face_uv(face);
            assert_eq!(at(&hard, extent, u, v), [0., 1., 0., 1.], "face {face}");
        }
        assert_eq!(at(&hard, extent, 0.19, 0.47), [1., 0., 0., 1.]);
        box_placement(&mut session, layer, 1., 0.6);
        let material = evaluate(&worker, &session, 2, &[MapKind::Albedo, MapKind::Normal]);
        let blended = gpu.read(material.outputs[&MapKind::Albedo].texture());
        assert_eq!(at(&blended, extent, 0.19, 0.47), [0.5, 0., 0.5, 1.]);
        let normals = gpu.read(material.outputs[&MapKind::Normal].texture());
        let (u, v) = face_uv(4);
        let normal = at(&normals, extent, u, v);
        assert!(
            normal[0].abs() < 0.02 && normal[1] < -0.65 && normal[2] > 0.65,
            "{normal:?}"
        );
    });
}

#[test]
fn mesh_normal_mask_selects_only_the_top_cube_face() {
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(cube(1));
        let extent = Extent::new(128, 128).unwrap();
        let binding = binding(&mesh, extent);
        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        session
            .dispatch(CommandRequest::AddMaterialSolid {
                values: SolidValues {
                    albedo: [1., 0., 0.],
                    ..Default::default()
                },
            })
            .unwrap();
        let node = session.view_state().selected_layer.unwrap();
        set(
            &mut session,
            node,
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        );
        session
            .dispatch(CommandRequest::EditMaskItem {
                node,
                edit: MaskItemEdit::Add {
                    id: 1,
                    index: 0,
                    kind: MaskItemKind::Component {
                        source: MaskComponent::MeshNormalDirection {
                            direction: [0., 1., 0.],
                            threshold: 0.75,
                            softness: 0.1,
                        },
                        op: MaskOp::Normal,
                        opacity: 1.,
                    },
                },
            })
            .unwrap();
        let material = evaluate(&worker, &session, 1, &[MapKind::Albedo]);
        let albedo = gpu.read(material.outputs[&MapKind::Albedo].texture());
        for face in 0..6 {
            let (u, v) = face_uv(face);
            let sample = at(&albedo, extent, u, v);
            if face == 2 {
                assert_eq!(sample, [1., 0., 0., 1.]);
            } else {
                assert!(
                    (sample[0] - 0.8).abs() < 0.001 && (sample[1] - 0.8).abs() < 0.001,
                    "face {face}: {sample:?}"
                );
            }
        }
    });
}

fn write_png(folder: &Path, name: &str, extent: Extent, rgb: &[u8]) {
    use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
    let png = encode_png8(
        extent.width,
        extent.height,
        PngChannels::Rgb,
        PngColorIntent::Srgb,
        rgb,
    )
    .unwrap();
    std::fs::write(folder.join(name), png).unwrap();
}

fn read_preview(gpu: &gpu::Gpu, texture: &wgpu::Texture) -> Vec<u8> {
    let pitch = (texture.width() * 4).div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Model evidence readback"),
        size: u64::from(pitch) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    gpu.wait();
    receive
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    buffer
        .slice(..)
        .get_mapped_range()
        .unwrap()
        .chunks_exact(pitch as usize)
        .flat_map(|row| {
            row[..texture.width() as usize * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| &p[..3])
        })
        .copied()
        .collect()
}

#[test]
#[ignore = "writes requested Model evidence when TEXELITH_MODEL_EVIDENCE is set"]
fn model_evidence_snapshots() {
    let folder = std::path::PathBuf::from(
        std::env::var_os("TEXELITH_MODEL_EVIDENCE").expect("set evidence directory"),
    );
    std::fs::create_dir_all(&folder).unwrap();
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(stepped_mesh());
        let extent = Extent::new(512, 512).unwrap();
        let binding = binding(&mesh, extent);
        let maps = bake(gpu, &mut MeshBakeCache::default(), binding.map_key(), &mesh);
        let kinds = [
            MeshMap::Position,
            MeshMap::Normal,
            MeshMap::Curvature,
            MeshMap::Ao,
            MeshMap::Id,
        ];
        let planes = kinds.map(|kind| read_map(gpu, &maps, kind));
        let byte = |value: f64| (value.clamp(0., 1.) * 255.).round() as u8;
        let mut strip = Vec::new();
        for y in 0..extent.height as usize {
            for (kind, values) in kinds.iter().zip(&planes) {
                for &p in &values[y * extent.width as usize..(y + 1) * extent.width as usize] {
                    let rgb = if p[3] == 0. {
                        [20, 22, 27]
                    } else {
                        match kind {
                            MeshMap::Normal => [p[0], p[1], p[2]].map(|v| byte(v * 0.5 + 0.5)),
                            MeshMap::Curvature => [p[0], p[1] * 0.25, p[1]].map(byte),
                            _ => [p[0], p[1], p[2]].map(byte),
                        }
                    };
                    strip.extend(rgb);
                }
            }
        }
        write_png(
            &folder,
            "mesh-maps.png",
            Extent::new(extent.width * kinds.len() as u32, extent.height).unwrap(),
            &strip,
        );

        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        let layer = add_box_surface(&worker, &mut session, extent, None, |x, y| {
            let row = y / 128;
            let offset = x + (row % 2) * 128;
            let column = offset / 256;
            let brick_x = offset % 256;
            let brick_y = y % 128;
            let grain = x.wrapping_mul(2843).wrapping_add(y.wrapping_mul(14503)) % 23;
            let tint = (column * 19 + row * 11) % 18;
            let [r, g, b] = if !(8..248).contains(&brick_x) || !(7..121).contains(&brick_y) {
                [77, 69, 61]
            } else if !(12..244).contains(&brick_x) || !(11..117).contains(&brick_y) {
                [131, 63, 40]
            } else {
                [153 + tint, 68 + tint / 2, 40 + tint / 3]
            };
            [(r + grain) as u8, (g + grain) as u8, (b + grain) as u8, 255]
        });
        box_placement(&mut session, layer, 3., 0.25);
        let material = evaluate(
            &worker,
            &session,
            1,
            viewport_shared::MATERIAL_MAPS.as_slice(),
        );
        let extent = Extent::new(960, 720).unwrap();
        let mut view = session.view_state().clone();
        view.camera = Camera {
            yaw: 0.55,
            pitch: 0.35,
            distance: 5.4,
            target: [0.; 3],
        };
        worker
            .request_preview(PreviewRequest {
                job_id: material.job_id,
                generation: material.generation,
                request_id: 1,
                material,
                extent,
                view,
                content: viewport_shared::PreviewContent::Mesh {
                    settings: pbr::PbrSettings::default(),
                    mesh: Arc::new(mesh.mesh.clone()),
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
        write_png(
            &folder,
            "box-bricks.png",
            extent,
            &read_preview(gpu, preview.lease.texture()),
        );
    });
}

#[test]
fn imported_normal_uses_island_padding_and_preserves_the_geometry_frame() {
    gpu::with_gpu(|gpu| {
        let mesh = cube(1);
        let extent = Extent::new(128, 128).unwrap();
        let mut binding = binding(&mesh, extent);
        let image = MeshMapImage::new(extent, [128, 128, 255, 255].repeat(128 * 128)).unwrap();
        binding.mesh_maps.normal = MeshMapOrigin::Imported(MeshAssetRef {
            relative_path: "object-normal.png".into(),
            content_hash: image.content_hash,
        });
        let imports = ImportedMeshMaps {
            normal: Some(image),
            ..Default::default()
        };
        let maps = MeshBakeCache::default()
            .bake(
                &gpu.device,
                &gpu.queue,
                binding.map_key(),
                &mesh,
                &imports,
                |_| true,
            )
            .unwrap();
        let normals = read_map(gpu, &maps, MeshMap::Normal);
        let geometric = read_map(gpu, &maps, MeshMap::GeometricNormal);
        let (u, v) = face_uv(0);
        assert_eq!(&at(&geometric, extent, u, v)[..3], &[1., 0., 0.]);
        assert!(at(&normals, extent, u, v)[2] > 0.999);
        assert!(at(&normals, extent, 0.025, v)[2] > 0.999);
        assert_eq!(at(&normals, extent, 0.95, 0.99)[3], 0.);
    });
}

#[test]
fn cube_fields_padding_cache_and_cancellation() {
    gpu::with_gpu(|gpu| {
        let mut mesh = cube(1);
        // This sliver crosses the pixel at x=120 without covering its center.
        quad(
            &mut mesh,
            [0., 0., 0.],
            [0.1, 0., 0.],
            [0., 0.1, 0.],
            [0.938, 0.45, 0.001, 0.035],
            2,
            1,
        );
        let extent = Extent::new(128, 128).unwrap();
        let binding = binding(&mesh, extent);
        let key = binding.map_key();
        let imports = ImportedMeshMaps::default();
        let mut cache = MeshBakeCache::default();
        let cancelled = cache.bake(&gpu.device, &gpu.queue, key, &mesh, &imports, |_| false);
        assert!(cancelled.is_err());
        assert!(cache.get(key).is_none());
        let maps = bake(gpu, &mut cache, key, &mesh);
        let cached = cache
            .bake(&gpu.device, &gpu.queue, key, &mesh, &imports, |p| {
                p.cache_hit
            })
            .unwrap();
        assert!(Arc::ptr_eq(&maps, &cached));

        let normals = read_map(gpu, &maps, MeshMap::Normal);
        let positions = read_map(gpu, &maps, MeshMap::Position);
        let coverage = read_map(gpu, &maps, MeshMap::Coverage);
        let ids = read_map(gpu, &maps, MeshMap::Id);
        assert_ne!(
            at(&ids, extent, 0.16, 0.225),
            at(&ids, extent, 0.493, 0.225)
        );
        for (i, [normal, ..]) in FACES.into_iter().enumerate() {
            let u = 0.16 + (i % 3) as f32 / 3.;
            let v = 0.225 + (i / 3) as f32 * 0.5;
            assert_eq!(&at(&normals, extent, u, v)[..3], &normal.map(f64::from));
            for (actual, expected) in at(&positions, extent, u, v)[..3].iter().zip(normal) {
                assert!((actual - f64::from(0.5 * expected + 0.5)).abs() < 0.025);
            }
            assert_eq!(at(&coverage, extent, u, v)[0], 1.);
        }
        assert_eq!(at(&coverage, extent, 0.025, 0.225)[0], 0.);
        assert_eq!(at(&coverage, extent, 0.94, 0.46)[0], 1.);
        assert_eq!(at(&positions, extent, 0.025, 0.225)[3], 1.);
        assert_eq!(at(&positions, extent, 0.95, 0.99)[3], 0.);
    });
}

#[test]
fn ao_darkens_the_inside_of_an_l_joint() {
    gpu::with_gpu(|gpu| {
        let mut mesh = new_mesh();
        // Floor y=0 and wall x=-1 meet along the z axis. Both face the joint.
        quad(
            &mut mesh,
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 0., -1.],
            [0.03, 0.05, 0.43, 0.8],
            0,
            1,
        );
        quad(
            &mut mesh,
            [-1., 0.5, 0.],
            [0., 0.5, 0.],
            [0., 0., 1.],
            [0.52, 0.05, 0.43, 0.8],
            1,
            1,
        );
        let extent = Extent::new(128, 128).unwrap();
        let maps = bake(
            gpu,
            &mut MeshBakeCache::default(),
            binding(&mesh, extent).map_key(),
            &mesh,
        );
        let ao = read_map(gpu, &maps, MeshMap::Ao);
        let near = at(&ao, extent, 0.08, 0.45)[0];
        let far = at(&ao, extent, 0.41, 0.45)[0];
        assert!(near < far - 0.12, "joint {near}, flat floor {far}");
    });
}

#[test]
#[ignore = "manual cold hardware timing"]
fn cold_bake_2k_50k_triangles() {
    gpu::with_gpu(|gpu| {
        let mesh = cube(65);
        let extent = Extent::new(2048, 2048).unwrap();
        let now = Instant::now();
        MeshBakeCache::default()
            .bake(
                &gpu.device,
                &gpu.queue,
                binding(&mesh, extent).map_key(),
                &mesh,
                &Default::default(),
                |_| true,
            )
            .unwrap();
        eprintln!(
            "2K, {} triangles, 64 samples: {:?}",
            mesh.triangle_parts.len(),
            now.elapsed()
        );
    });
}
