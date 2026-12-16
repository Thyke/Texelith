#[path = "common/gpu_availability.rs"]
mod gpu_availability;
#[allow(dead_code)]
#[path = "../examples/mvp_support/t067/support.rs"]
mod support;

use std::{sync::Arc, time::Instant};
use texelith_core::*;
use texelith_gpu::{pbr::PbrSettings, viewport_shared::PreviewContent, *};

fn gpu() -> (support::Gpu, wgpu::AdapterInfo) {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::PRIMARY
    };
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: 4096,
            ..Default::default()
        },
        ..Default::default()
    }))
    .unwrap();
    (
        support::Gpu {
            device: Arc::new(device),
            queue: Arc::new(queue),
        },
        adapter.get_info(),
    )
}

fn material(
    worker: &GpuWorker,
    id: u64,
    extent: Extent,
    pixels: Vec<f32>,
) -> Arc<CompletedMaterial> {
    let pixels = TypedSourcePixels::HeightF32(pixels.into());
    let descriptor = pixels.descriptor(extent).unwrap();
    worker
        .install_typed_source(TypedSourceUpload {
            descriptor: descriptor.clone(),
            pixels,
        })
        .unwrap();
    assert!(matches!(
        support::wait(|| Ok(worker.try_event())).unwrap(),
        WorkerEvent::SourceReady { .. }
    ));
    let output = OutputRef {
        node: NodeId(1),
        port: OutputPort::Height,
    };
    let outputs = MaterialOutputs::from([(MapKind::Height, output)]);
    let graph = Graph::try_from(MaterialGraphDto {
        schema_version: 2,
        graph: vec![MaterialNode {
            id: NodeId(1),
            inputs: vec![],
            params: MaterialNodeParams::HeightSource(descriptor),
        }],
        outputs: outputs.clone(),
        selected_output: output,
    })
    .unwrap();
    worker
        .request_material(MaterialRequest {
            job_id: JobId(id),
            request_id: 1,
            snapshot: Arc::new(EvaluationSnapshot {
                generation: 1,
                graph,
            }),
            outputs,
            extent,
            quality: Quality::Full,
        })
        .unwrap();
    support::wait(|| {
        support::no_error(worker)?;
        Ok(worker.try_latest_material().map(Arc::new))
    })
    .unwrap()
}

fn request(
    material: Arc<CompletedMaterial>,
    request_id: u64,
    extent: Extent,
    displacement: Displacement,
) -> PreviewRequest {
    PreviewRequest {
        job_id: material.job_id,
        generation: material.generation,
        request_id,
        material,
        extent,
        view: ViewState {
            mesh: PreviewMesh::Plane,
            camera: Camera {
                yaw: 0.96,
                pitch: 0.28,
                distance: 2.4,
                ..Default::default()
            },
            displacement,
            ..Default::default()
        },
        content: PreviewContent::Pbr(PbrSettings::default()),
    }
}

#[test]
fn displacement_matches_midlevel_identity_and_scene_unit_step() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let (gpu, _) = gpu();
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = gpu.worker(support::BUDGET).unwrap();
    let extent = Extent::new(256, 192).unwrap();
    let displacement = Displacement {
        enabled: true,
        quality: DisplacementQuality::Low,
        strength: 0.4,
        midlevel: 0.3,
    };
    let read = |request| {
        let frame = support::render(&worker, request).unwrap();
        gpu.read(frame.lease.texture(), 4).unwrap()
    };
    let level = material(&worker, 1, Extent::new(2, 1).unwrap(), vec![0.3; 2]);
    let flat = read(request(level.clone(), 2, extent, Displacement::default()));
    let neutral = read(request(level, 3, extent, displacement));
    assert_eq!(
        flat, neutral,
        "a non-half-float midlevel must leave geometry untouched"
    );

    let step = material(&worker, 2, Extent::new(2, 1).unwrap(), vec![0., 1.]);
    let displaced = read(request(step.clone(), 2, extent, displacement));
    assert_ne!(displaced, flat);

    // Construct the expected geometry on the Low preview grid. The two texel
    // centers lie at U=.25 and .75. The height is linear between them, clamps
    // beyond them, and returns to midlevel at the single plane's rim. The
    // 2:1 height map makes the plane half as deep as it is wide.
    const STEPS: u32 = 64;
    let mut mesh = MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let radius = 1.0 / 2.0f32.sqrt();
    let [width, depth] = PreviewSetup::aspect_axes(Extent::new(2, 1).unwrap());
    assert_eq!([width, depth], [1.0, 0.5]);
    for y in 0..=STEPS {
        for x in 0..=STEPS {
            let u = x as f32 / STEPS as f32;
            let v = y as f32 / STEPS as f32;
            let border = u.min(1.0 - u).min(v).min(1.0 - v);
            let t = (border / 0.02).min(1.0);
            let height = (2.0 * u - 0.5).clamp(0.0, 1.0);
            let offset =
                (height - displacement.midlevel) * displacement.strength * t * t * (3.0 - 2.0 * t);
            mesh.vertices.push(Vertex {
                position: [
                    width * radius * (2. * u - 1.),
                    offset,
                    depth * radius * (1. - 2. * v),
                ],
                normal: [0., 1., 0.],
                uv: [u, 1. - v],
                tangent: [1., 0., 0., 1.],
            });
        }
    }
    for y in 0..STEPS {
        for x in 0..STEPS {
            let a = y * (STEPS + 1) + x;
            let d = a + STEPS + 1;
            mesh.indices.extend([a, a + 1, d + 1, a, d + 1, d]);
        }
    }
    let mut reference = request(step, 3, extent, Displacement::default());
    reference.content = PreviewContent::Mesh {
        settings: PbrSettings::default(),
        mesh: Arc::new(mesh),
        environment: None,
        exposure: 0.,
    };
    let reference = read(reference);
    let background: &[u8; 4] = flat[..4].try_into().unwrap();
    let mismatch = |frame: &[u8], reference: &[u8]| {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .zip(reference.as_chunks::<4>().0)
            .filter(|(a, b)| (*a == background) != (*b == background))
            .count()
    };
    let coverage_mismatch = mismatch(&displaced, &reference);
    assert!(
        coverage_mismatch <= 4,
        "silhouette disagreed with expected offsets at {coverage_mismatch} pixels"
    );

    // Tiling extends across the plane boundaries, so a constant height
    // offsets every vertex, including the border, by the same amount.
    let high = material(&worker, 3, Extent::new(2, 1).unwrap(), vec![1.; 2]);
    let mut tiled = request(high.clone(), 2, extent, displacement);
    tiled.view.tiles.count = 2;
    let settings = PbrSettings {
        surface: pom::SurfaceSettings {
            boundary: Boundary::Repeat,
            ..Default::default()
        },
        ..Default::default()
    };
    tiled.content = PreviewContent::Pbr(settings);
    let tiled = read(tiled);
    let mut raised_plane = texelith_gpu::pbr::primitive(&PreviewMesh::Plane).unwrap();
    for vertex in &mut raised_plane.vertices {
        vertex.position[1] = (1.0 - displacement.midlevel) * displacement.strength;
        vertex.position[2] *= depth;
    }
    let mut raised = request(high, 3, extent, Displacement::default());
    raised.content = PreviewContent::Mesh {
        settings,
        mesh: Arc::new(raised_plane),
        environment: None,
        exposure: 0.0,
    };
    let coverage_mismatch = mismatch(&tiled, &read(raised));
    assert!(
        coverage_mismatch <= 4,
        "tiled plane silhouette disagreed with the uniform offset at {coverage_mismatch} pixels"
    );

    // Exercise the real GPU seam pass with different U samples on the two
    // coincident edges. The shared edge must have no exposed background.
    let mut seam = texelith_gpu::pbr::primitive(&PreviewMesh::Plane).unwrap();
    let original = seam.vertices.clone();
    seam.vertices = [
        (original[0], -radius, 0.),
        (original[1], 0., 0.),
        (original[2], 0., 0.),
        (original[3], -radius, 0.),
        (original[0], 0., 1.),
        (original[1], radius, 1.),
        (original[2], radius, 1.),
        (original[3], 0., 1.),
    ]
    .into_iter()
    .map(|(mut vertex, x, u)| {
        vertex.position[0] = x;
        vertex.uv[0] = u;
        vertex
    })
    .collect();
    seam.indices = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
    let step = material(&worker, 4, Extent::new(2, 1).unwrap(), vec![1., 0.]);
    let mut welded = request(step, 2, extent, displacement);
    welded.view.camera.yaw = 0.38;
    welded.view.camera.pitch = 0.45;
    welded.content = PreviewContent::Mesh {
        settings: PbrSettings::default(),
        mesh: Arc::new(seam),
        environment: None,
        exposure: 0.,
    };
    let image = read(welded);
    let middle = (extent.width * (extent.height / 2) * 4) as usize;
    let center = &image[middle + 100 * 4..middle + 150 * 4];
    assert!(
        center
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel != background)
    );

    // Stripes phased to put every interior Low-grid vertex on a raised band.
    // At this frequency the filtered geometry and its shading must stay flat.
    let noise_extent = Extent::new(512, 512).unwrap();
    let pixels = (0..noise_extent.width * noise_extent.height)
        .map(|i| if (i + 2) % 8 < 4 { 0.875 } else { 0.125 })
        .collect();
    let striped = material(&worker, 5, noise_extent, pixels);
    let flat = read(request(striped.clone(), 2, extent, Displacement::default()));
    let filtered = read(request(
        striped,
        3,
        extent,
        Displacement {
            midlevel: 0.5,
            ..displacement
        },
    ));
    assert_eq!(
        filtered, flat,
        "sub-grid stripes must not alias into relief"
    );
    assert!(pollster::block_on(validation.pop()).is_none());
}

#[test]
fn viewport_depth_pick_hits_the_rendered_displaced_plane() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let (gpu, _) = gpu();
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = gpu.worker(support::BUDGET).unwrap();
    let height = material(&worker, 1, Extent::new(2, 2).unwrap(), vec![0.85; 4]);
    let mut request = request(
        height,
        2,
        Extent::new(321, 241).unwrap(),
        Displacement {
            enabled: true,
            strength: 0.4,
            midlevel: 0.5,
            quality: DisplacementQuality::Low,
        },
    );
    request.view.camera = Camera {
        yaw: 0.35,
        pitch: 0.38,
        distance: 2.7,
        ..Default::default()
    };
    request.content = PreviewContent::Pbr(PbrSettings {
        pick_depth: true,
        vertical_fov: 58.,
        ..Default::default()
    });
    let camera = request.view.camera;
    let picker = viewport_resources::DepthPicker::new(&gpu.device);
    let sample = |depth, uv| {
        let reply = picker.sample(&gpu.device, &gpu.queue, depth, uv);
        support::wait(|| {
            gpu.device.poll(wgpu::PollType::Poll).unwrap();
            Ok(reply.try_recv().ok())
        })
        .unwrap()
    };
    let mut flat_request = request.clone();
    flat_request.request_id = 3;
    flat_request.view.displacement.enabled = false;
    let flat = support::render(&worker, flat_request).unwrap();
    let point = sample(flat.depth.as_ref().unwrap(), [0.5, 0.5]).expect("ground at center");
    assert!(point.into_iter().all(|axis| axis.abs() <= 0.0001));

    request.request_id = 4;
    let frame = support::render(&worker, request).unwrap();
    let depth = frame.depth.as_ref().unwrap();
    let point = sample(depth, [0.5, 0.5]).expect("displaced ground at center");
    let expected_height = (0.85 - 0.5) * 0.4;
    let back = camera.orbit_axes()[2];
    let expected = back.map(|axis| expected_height * axis / back[1]);
    for (value, expected) in point.into_iter().zip(expected) {
        assert!((value - expected).abs() <= 0.0001, "{point:?}");
    }
    assert_eq!(sample(depth, [0.01, 0.01]), None);
    assert!(pollster::block_on(validation.pop()).is_none());
}

#[test]
#[ignore = "1080p viewport benchmark with a 2K source, run alone"]
fn displacement_frame_times() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let (gpu, info) = gpu();
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = gpu.worker(support::BUDGET).unwrap();
    let texture = Extent::new(2048, 2048).unwrap();
    let pixels = (0..2048 * 2048)
        .map(|i| if i % 128 < 112 { 0.75 } else { 0.25 })
        .collect();
    let material = material(&worker, 1, texture, pixels);
    let extent = Extent::new(1920, 1080).unwrap();
    let mut id = 2;
    let environment = Arc::new(ibl::Environment::procedural());
    println!(
        "{} ({:?}), {}x{}, {}x{} height, procedural IBL",
        info.name, info.backend, extent.width, extent.height, texture.width, texture.height
    );
    use DisplacementQuality::*;
    let imported = Arc::new(texelith_gpu::pbr::primitive(&PreviewMesh::Cube).unwrap());
    for (label, mesh) in [
        ("Plane", PreviewMesh::Plane),
        ("PreviewBall", PreviewMesh::PreviewBall),
        (
            "Imported cube",
            PreviewMesh::Custom(OpaqueLocator("benchmark".into())),
        ),
    ] {
        for quality in [Low, Medium, High, Ultra] {
            let mut times = Vec::new();
            for i in 0..26 {
                let mut request = request(
                    material.clone(),
                    id,
                    extent,
                    Displacement {
                        enabled: true,
                        strength: 0.2,
                        quality,
                        ..Default::default()
                    },
                );
                request.view.mesh = mesh.clone();
                if mesh == PreviewMesh::PreviewBall {
                    request.view.camera.distance = 2.9;
                }
                request.view.camera.yaw += i as f32 * 0.003;
                request.content = if matches!(mesh, PreviewMesh::Custom(_)) {
                    PreviewContent::Mesh {
                        settings: PbrSettings::default(),
                        mesh: imported.clone(),
                        environment: Some(environment.clone()),
                        exposure: 0.,
                    }
                } else {
                    PreviewContent::Ibl {
                        settings: PbrSettings::default(),
                        environment: environment.clone(),
                        exposure: 0.,
                    }
                };
                let start = Instant::now();
                support::render(&worker, request).unwrap();
                if i >= 2 {
                    times.push(start.elapsed().as_secs_f64() * 1000.);
                }
                id += 1;
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{label} {quality:?}: median {:.2} ms, p95 {:.2} ms",
                (times[11] + times[12]) / 2.,
                times[22]
            );
        }
    }
    assert!(pollster::block_on(validation.pop()).is_none());
}
