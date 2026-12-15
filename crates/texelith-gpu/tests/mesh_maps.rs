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

fn project_point(camera: ProjectionCamera, point: [f32; 3]) -> [f32; 2] {
    let p = [point[0], point[1], point[2], 1.];
    let clip = camera
        .clip_rows
        .map(|row| row.into_iter().zip(p).map(|(a, b)| a * b).sum::<f32>());
    [0.5 + clip[0] / clip[3] * 0.5, 0.5 - clip[1] / clip[3] * 0.5]
}

fn projected_stamps(
    camera: ProjectionCamera,
    points: &[[f32; 2]],
    facing: bool,
) -> ProjectedFootprint {
    ProjectedFootprint::Stamps {
        camera,
        stamps: points
            .iter()
            .map(|&uv| BrushSample { uv, pressure: 1. })
            .collect(),
        facing,
    }
}

fn begin_projected(
    session: &mut Session,
    item: Option<u64>,
    footprint: ProjectedFootprint,
    radius: f32,
    color: [f32; 3],
    erase: bool,
) {
    let node = session.view_state().selected_layer.unwrap();
    let stroke_id = StrokeId(1);
    session
        .dispatch(CommandRequest::BeginProjectedStroke {
            node,
            item,
            stroke_id,
            footprint: Box::new(footprint),
            erase,
            paint: if item.is_none() && !erase {
                PaintValues {
                    color: Some(color),
                    ..Default::default()
                }
            } else {
                PaintValues::default()
            },
            brush: Brush {
                radius,
                hardness: 0.65,
                opacity: 1.,
                mode: MaskMode::Replace,
                dynamics: Default::default(),
            },
        })
        .unwrap();
    session
        .dispatch(CommandRequest::CommitStroke { stroke_id })
        .unwrap();
}

#[test]
fn projected_raise_changes_height_on_the_visible_model_surface() {
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(cube(1));
        let extent = Extent::new(256, 256).unwrap();
        let mut binding = binding(&mesh, extent);
        binding.mesh_maps.settings.ao_samples = 1;
        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        let base = evaluate(&worker, &session, 1, &[MapKind::Height]);
        let base = gpu.read(base.outputs[&MapKind::Height].texture());
        session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
        let node = session.view_state().selected_layer.unwrap();
        let camera = projection_camera(
            Camera {
                yaw: 0.0,
                pitch: 0.0,
                distance: 5.0,
                target: [0.; 3],
            },
            Extent::new(800, 600).unwrap(),
        );
        let stroke_id = StrokeId(1);
        session
            .dispatch(CommandRequest::BeginProjectedStroke {
                node,
                item: None,
                stroke_id,
                erase: false,
                footprint: Box::new(projected_stamps(camera, &[[0.5; 2]], false)),
                brush: Brush {
                    radius: 0.052,
                    hardness: 1.0,
                    opacity: 1.0,
                    mode: MaskMode::Replace,
                    dynamics: BrushDynamics {
                        shape: BrushShape::Hexagon,
                        ..Default::default()
                    },
                },
                paint: PaintValues {
                    height: Some(0.125),
                    height_mode: HeightPaintMode::Raise,
                    ..Default::default()
                },
            })
            .unwrap();
        session
            .dispatch(CommandRequest::CommitStroke { stroke_id })
            .unwrap();
        let raised = evaluate(&worker, &session, 2, &[MapKind::Height]);
        let raised = gpu.read(raised.outputs[&MapKind::Height].texture());
        let (u, v) = face_uv(4);
        assert!(
            (at(&raised, extent, u, v)[0] - at(&base, extent, u, v)[0] - 0.125).abs() < 0.00001
        );
        let (u, v) = face_uv(5);
        assert_eq!(at(&raised, extent, u, v)[0], at(&base, extent, u, v)[0]);
        worker.join().unwrap();
    });
}

#[test]
fn projected_brush_visibility_radius_and_grazing_replay_at_1k_and_2k() {
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(cube(1));
        let extent = Extent::new(2048, 2048).unwrap();
        let mut binding = binding(&mesh, extent);
        binding.mesh_maps.settings.ao_samples = 1;
        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
        let viewport = Extent::new(800, 600).unwrap();
        let view = Camera {
            yaw: 0.,
            pitch: 0.,
            distance: 5.,
            target: [0.; 3],
        };
        let front = projection_camera(view, viewport);
        begin_projected(
            &mut session,
            None,
            projected_stamps(front, &[[0.5; 2]], true),
            0.052,
            [1., 0., 0.],
            false,
        );
        let material = evaluate(&worker, &session, 1, &[MapKind::Albedo]);
        let full = gpu.read(material.outputs[&MapKind::Albedo].texture());
        let snapshot = session.snapshot().unwrap();
        let small = proxy_extent(extent).unwrap();
        worker
            .request_material(MaterialRequest {
                job_id: JobId(2),
                request_id: 2,
                outputs: [(
                    MapKind::Albedo,
                    snapshot.graph.material_outputs().unwrap()[&MapKind::Albedo],
                )]
                .into(),
                snapshot: Arc::new(snapshot),
                extent: small,
                quality: Quality::Proxy,
            })
            .unwrap();
        let proxy = wait(|| {
            if let Some(event) = worker.try_event() {
                panic!("material worker: {event:?}");
            }
            worker.try_latest_material()
        });
        let low = gpu.read(proxy.outputs[&MapKind::Albedo].texture());
        let (u, v) = face_uv(4);
        assert!(at(&full, extent, u, v)[1] < 0.02);
        for face in [0, 1, 2, 3, 5] {
            let (u, v) = face_uv(face);
            assert!(at(&full, extent, u, v)[1] > 0.79, "hidden face {face}");
        }
        assert!(at(&full, extent, u + 0.09, v)[1] > 0.79);
        for offset in [-0.075, -0.044, -0.026, 0., 0.026, 0.044, 0.075] {
            let a = at(&full, extent, u + offset, v)[1];
            let b = at(&low, small, u + offset, v)[1];
            assert!((a - b).abs() < 0.03, "at {offset}: {a} vs {b}");
        }
        drop((material, proxy, full, low));

        session.dispatch(CommandRequest::Undo).unwrap();
        let side = projection_camera(Camera { yaw: 0.55, ..view }, viewport);
        let uv = project_point(side, [1., 0., 0.]);
        let (u, v) = face_uv(0);
        let mut values = Vec::new();
        for (i, facing) in [false, true].into_iter().enumerate() {
            begin_projected(
                &mut session,
                None,
                projected_stamps(side, &[uv], facing),
                0.052,
                [1., 0., 0.],
                false,
            );
            let material = evaluate(&worker, &session, i as u64 + 3, &[MapKind::Albedo]);
            values.push(
                at(
                    &gpu.read(material.outputs[&MapKind::Albedo].texture()),
                    extent,
                    u,
                    v,
                )[1],
            );
            session.dispatch(CommandRequest::Undo).unwrap();
        }
        assert!(
            values[0] < 0.02 && values[1] > 0.4 && values[1] < 0.78,
            "{values:?}"
        );
        let mut timings = Vec::new();
        for i in 0..6 {
            let uv = [0.512 + i as f32 * 0.012, 0.5];
            begin_projected(
                &mut session,
                None,
                projected_stamps(front, &[uv], true),
                0.052,
                [1., 0., 0.],
                false,
            );
            let start = Instant::now();
            drop(evaluate(&worker, &session, i + 5, &[MapKind::Albedo]));
            timings.push(start.elapsed().as_secs_f64() * 1000.);
            session.dispatch(CommandRequest::Undo).unwrap();
        }
        timings.sort_by(f64::total_cmp);
        eprintln!(
            "Warm 2K projected albedo stamp: median {:.1} ms, max {:.1} ms",
            timings[3], timings[5]
        );
    });
}

#[test]
fn uv_island_ids_join_duplicate_vertices_only_across_uv_continuous_edges() {
    let mut mesh = new_mesh();
    for (x, u) in [(-0.5, 0.1), (0., 0.3), (0.5, 0.7)] {
        quad(
            &mut mesh,
            [x, 0., 0.],
            [0.25, 0., 0.],
            [0., 0.5, 0.],
            [u, 0.1, 0.2, 0.6],
            0,
            1,
        );
    }
    // Use the same UV value at the shared edge, without sharing vertex indices.
    let edge = mesh.mesh.vertices[1].uv[0];
    mesh.mesh.vertices[4].uv[0] = edge;
    mesh.mesh.vertices[6].uv[0] = edge;
    assert_eq!(island_ids(&mesh.mesh), [1, 1, 1, 1, 5, 5]);
}

fn add_black_paint_mask(session: &mut Session) {
    let node = session.view_state().selected_layer.unwrap();
    set(
        session,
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
                    source: MaskComponent::Paint { white: false },
                    op: MaskOp::Normal,
                    opacity: 1.,
                },
            },
        })
        .unwrap();
}

#[test]
fn projected_mask_fill_matches_baked_island_coverage_and_alt_clears() {
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(cube(2));
        let extent = Extent::new(128, 128).unwrap();
        let binding = binding(&mesh, extent);
        let maps = bake(gpu, &mut MeshBakeCache::default(), binding.map_key(), &mesh);
        let ids = read_map(gpu, &maps, MeshMap::Island);
        let labels = island_ids(&mesh.mesh);
        let camera = projection_camera(
            Camera {
                distance: 5.,
                ..Default::default()
            },
            extent,
        );
        let front = pick_island(&mesh.mesh, &labels, camera, [0.5; 2]).unwrap();
        assert_eq!(front, labels[4 * 8]);
        assert_eq!(labels[4 * 8], labels[4 * 8 + 7]);
        assert_ne!(front, labels[5 * 8]);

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
        add_black_paint_mask(&mut session);
        begin_projected(
            &mut session,
            Some(1),
            ProjectedFootprint::Fill { island: front },
            0.1,
            [0.; 3],
            false,
        );
        let material = evaluate(&worker, &session, 1, &[MapKind::Albedo]);
        let data = gpu.read(material.outputs[&MapKind::Albedo].texture());
        let mut filled = 0;
        for (label, pixel) in ids.into_iter().zip(data) {
            let expected =
                label[0] > 0. && label[0] as u32 - 1 + ((label[1] as u32) << 10) == front;
            assert_eq!(pixel[1] == 0., expected);
            filled += usize::from(expected);
        }
        assert!(filled > 1000);
        let node = session.view_state().selected_layer.unwrap();
        let stroke_id = StrokeId(2);
        session
            .dispatch(CommandRequest::BeginProjectedStroke {
                node,
                item: Some(1),
                stroke_id,
                brush: Brush {
                    radius: 0.1,
                    hardness: 0.,
                    opacity: 0.2,
                    mode: MaskMode::Replace,
                    dynamics: Default::default(),
                },
                paint: PaintValues::default(),
                erase: true,
                footprint: Box::new(ProjectedFootprint::Fill { island: front }),
            })
            .unwrap();
        session
            .dispatch(CommandRequest::CommitStroke { stroke_id })
            .unwrap();
        let final_material = evaluate(&worker, &session, 2, &[MapKind::Albedo]);
        assert!(
            gpu.read(final_material.outputs[&MapKind::Albedo].texture())
                .iter()
                .all(|p| p[1] > 0.79)
        );
    });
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

/// UV sphere of radius 1 between latitudes ±80°. Its single island spans
/// `0.05..0.95` in both UV axes; the longitude seam sits at u = 0.05 / 0.95.
fn uv_sphere(segments: u32, rings: u32) -> ModelGeometry {
    let mut mesh = new_mesh();
    let limit = 80f32.to_radians();
    for ring in 0..=rings {
        for segment in 0..=segments {
            let (u, v) = (segment as f32 / segments as f32, ring as f32 / rings as f32);
            let lon = u * std::f32::consts::TAU;
            let lat = -limit + v * 2. * limit;
            let normal = [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()];
            mesh.mesh.vertices.push(Vertex {
                position: normal,
                normal,
                uv: [0.05 + 0.9 * u, 0.05 + 0.9 * v],
                tangent: [-lon.sin(), 0., lon.cos(), 1.],
            });
        }
    }
    let columns = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let i = ring * columns + segment;
            mesh.mesh
                .indices
                .extend([i, i + 1, i + columns, i + 1, i + columns + 1, i + columns]);
            mesh.triangle_parts.extend([0; 2]);
        }
    }
    mesh
}

/// The analytic sphere normal under UV `(u, v)` of [`uv_sphere`].
fn sphere_normal(u: f32, v: f32) -> [f32; 3] {
    let limit = 80f32.to_radians();
    let lon = (u - 0.05) / 0.9 * std::f32::consts::TAU;
    let lat = -limit + (v - 0.05) / 0.9 * 2. * limit;
    [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()]
}

fn uv_placement(session: &mut Session, layer: NodeId) {
    set(
        session,
        layer,
        ParameterId::LayerPlacement,
        ParameterValue::Placement(Placement::default()),
    );
}

#[test]
fn triplanar_sphere_hides_the_uv_seam_and_meets_the_hard_box_at_zero_softness() {
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(uv_sphere(96, 48));
        let extent = Extent::new(512, 512).unwrap();
        let binding = binding(&mesh, extent);
        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        // A smooth gradient: any jump between neighbouring surface points is a seam.
        let layer = add_box_surface(&worker, &mut session, extent, None, |x, y| {
            [(x / 2) as u8, (y / 2) as u8, 96, 255]
        });
        let albedo = |session: &Session, id| {
            let material = evaluate(&worker, session, id, &[MapKind::Albedo]);
            gpu.read(material.outputs[&MapKind::Albedo].texture())
        };
        let width = extent.width as usize;
        // Pixel columns 26 and 485 sit just inside both sides of the longitude
        // seam: the same surface points, 0.025 rad apart.
        let seam_jump = |values: &[[f64; 4]]| {
            (60..452)
                .step_by(8)
                .map(|y| {
                    let (a, b) = (values[y * width + 26], values[y * width + 485]);
                    (0..3).map(|c| (a[c] - b[c]).abs()).fold(0., f64::max)
                })
                .fold(0., f64::max)
        };

        box_placement(&mut session, layer, 1., 0.5);
        let soft = albedo(&session, 1);
        let jump = seam_jump(&soft);
        assert!(jump < 0.03, "triplanar seam jump {jump}");

        uv_placement(&mut session, layer);
        let uv = albedo(&session, 2);
        let jump = seam_jump(&uv);
        assert!(jump > 0.3, "the UV projection must show the seam: {jump}");

        // Softness 0 is the unchanged hard box. A tiny softness (k = 100) must
        // land on it wherever one axis clearly dominates the normal.
        box_placement(&mut session, layer, 1., 0.);
        let hard = albedo(&session, 3);
        box_placement(&mut session, layer, 1., 0.01);
        let near = albedo(&session, 4);
        let mut compared = 0;
        for y in 40..472 {
            for x in 40..472 {
                let (u, v) = ((x as f32 + 0.5) / 512., (y as f32 + 0.5) / 512.);
                let mut a = sphere_normal(u, v).map(f32::abs);
                a.sort_by(f32::total_cmp);
                if a[1] / a[2] > 0.85 {
                    continue;
                }
                compared += 1;
                let (h, n) = (hard[y * width + x], near[y * width + x]);
                for c in 0..3 {
                    assert!((h[c] - n[c]).abs() < 1e-3, "({x}, {y}) {h:?} vs {n:?}");
                }
            }
        }
        assert!(compared > 50_000, "{compared}");
    });
}

#[test]
fn triplanar_blend_keeps_a_flat_normal_map_flat() {
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(uv_sphere(96, 48));
        let extent = Extent::new(256, 256).unwrap();
        let binding = binding(&mesh, extent);
        let worker = model_worker(gpu, &binding, &mesh);
        let mut session = model_session(&binding);
        let normal = upload(
            &worker,
            extent,
            TypedSourcePixels::NormalRgb8 {
                pixels: [128, 128, 255].repeat(256 * 256).into(),
                convention: NormalConvention::OpenGl,
            },
        );
        let layer = add_box_surface(&worker, &mut session, extent, Some(normal), |_, _| {
            [128, 128, 128, 255]
        });
        for (id, softness) in [(1, 0.), (2, 0.5), (3, 1.)] {
            box_placement(&mut session, layer, 1.5, softness);
            let material = evaluate(&worker, &session, id, &[MapKind::Normal]);
            let normals = gpu.read(material.outputs[&MapKind::Normal].texture());
            for y in (20..236).step_by(3) {
                for x in (20..236).step_by(3) {
                    let n = normals[y * 256 + x];
                    assert!(
                        n[0].abs() < 0.01 && n[1].abs() < 0.01 && n[2] > 0.999,
                        "softness {softness} ({x}, {y}): {n:?}"
                    );
                }
            }
        }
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
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let mut crc = u32::MAX;
        for &byte in &out[start..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        out.extend((!crc).to_be_bytes());
    }
    let row = extent.width as usize * 3;
    assert_eq!(rgb.len(), row * extent.height as usize);
    let mut raw = Vec::with_capacity(rgb.len() + extent.height as usize);
    for line in rgb.chunks(row) {
        raw.push(0);
        raw.extend(line);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend((block.len() as u16).to_le_bytes());
        zlib.extend((!(block.len() as u16)).to_le_bytes());
        zlib.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend(extent.width.to_be_bytes());
    header.extend(extent.height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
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
#[ignore = "writes projected painting evidence when TEXELITH_MODEL_EVIDENCE is set"]
fn projected_evidence_snapshots() {
    let folder = std::path::PathBuf::from(
        std::env::var_os("TEXELITH_MODEL_EVIDENCE").expect("set evidence directory"),
    );
    std::fs::create_dir_all(&folder).unwrap();
    gpu::with_gpu(|gpu| {
        let mesh = Arc::new(stepped_mesh());
        let uv_extent = Extent::new(512, 512).unwrap();
        let binding = binding(&mesh, uv_extent);
        let worker = model_worker(gpu, &binding, &mesh);
        let extent = Extent::new(960, 720).unwrap();
        let view = Camera {
            yaw: 0.57,
            pitch: 0.32,
            distance: 5.0,
            target: [0.; 3],
        };
        let camera = projection_camera(view, extent);
        let render = |id, material: Arc<CompletedMaterial>, session: &Session, name| {
            let mut render_view = session.view_state().clone();
            render_view.camera = view;
            worker
                .request_preview(PreviewRequest {
                    job_id: material.job_id,
                    generation: material.generation,
                    request_id: id,
                    material,
                    extent,
                    view: render_view,
                    content: viewport_shared::PreviewContent::Mesh {
                        settings: pbr::PbrSettings::default(),
                        mesh: Arc::new(mesh.mesh.clone()),
                        environment: Some(Arc::new(ibl::Environment::procedural())),
                        exposure: 0.,
                    },
                })
                .unwrap();
            let frame = wait(|| {
                if let Some(event) = worker.try_event() {
                    panic!("preview worker: {event:?}");
                }
                worker.try_latest_preview()
            });
            write_png(
                &folder,
                name,
                extent,
                &read_preview(gpu, frame.lease.texture()),
            );
        };
        let mut session = model_session(&binding);
        session
            .dispatch(CommandRequest::SetBaseSolid {
                values: SolidValues {
                    albedo: [0.25, 0.30, 0.35],
                    roughness: 0.42,
                    metallic: 0.45,
                    height: 0.5,
                },
                gesture: None,
            })
            .unwrap();
        session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
        let path = [[0.15, -0.49, 0.75], [1., -0.46, 0.75], [1., -0.55, -0.17]]
            .map(|p| project_point(camera, p));
        begin_projected(
            &mut session,
            None,
            projected_stamps(camera, &path, true),
            0.029,
            [0.008, 0.54, 0.38],
            false,
        );
        let material = evaluate(
            &worker,
            &session,
            1,
            viewport_shared::MATERIAL_MAPS.as_slice(),
        );
        let texels = gpu.read(material.outputs[&MapKind::Albedo].texture());
        let maps = bake(gpu, &mut MeshBakeCache::default(), binding.map_key(), &mesh);
        let coverage = read_map(gpu, &maps, MeshMap::Coverage);
        let rgb = texels
            .into_iter()
            .zip(coverage)
            .flat_map(|(texel, hit)| {
                if hit[0] == 0. {
                    return [24, 27, 32];
                }
                [texel[0], texel[1], texel[2]]
                    .map(|value| (255. * pbr::linear_to_srgb(value as f32)).round() as u8)
            })
            .collect::<Vec<_>>();
        write_png(&folder, "uv-painted.png", uv_extent, &rgb);
        render(1, material, &session, "model-painted.png");

        session.dispatch(CommandRequest::Undo).unwrap();
        let rust = |x: u32, y: u32| {
            let grain = |x: u32, y: u32| {
                ((x.wrapping_mul(181_081) ^ y.wrapping_mul(69_697)).wrapping_mul(42_493) >> 23) % 65
            };
            let p = grain(x / 8, y / 8) + grain(x, y) / 3;
            [(94 + p) as u8, (34 + p / 2) as u8, (18 + p / 5) as u8, 255]
        };
        add_box_surface(&worker, &mut session, uv_extent, None, rust);
        add_black_paint_mask(&mut session);
        let points = [
            [-0.83, 0.57, 0.75],
            [-0.53, 0.31, 0.75],
            [-0.27, 0.12, 0.75],
            [0.07, -0.12, 0.75],
        ]
        .map(|p| project_point(camera, p));
        begin_projected(
            &mut session,
            Some(1),
            projected_stamps(camera, &points, true),
            0.105,
            [0.; 3],
            false,
        );
        let material = evaluate(
            &worker,
            &session,
            2,
            viewport_shared::MATERIAL_MAPS.as_slice(),
        );
        render(2, material, &session, "model-mask.png");
    });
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
