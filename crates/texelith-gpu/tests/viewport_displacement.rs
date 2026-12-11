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

    // The two texel centers lie at U=.25 and .75. Sampled height is
    // linear between them and clamped outside. Build that geometry directly.
    let columns = [(0., -0.12), (0.25, -0.12), (0.75, 0.28), (1., 0.28)];
    let mut mesh = MeshData {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let radius = 1.0 / 2.0f32.sqrt();
    for (u, z) in columns {
        for y in [-radius, radius] {
            mesh.vertices.push(Vertex {
                position: [radius * (2. * u - 1.), y, z],
                normal: [0., 0., 1.],
                uv: [u, if y > 0. { 0. } else { 1. }],
                tangent: [1., 0., 0., 1.],
            });
        }
    }
    for a in [0, 2, 4] {
        mesh.indices.extend([a, a + 2, a + 3, a, a + 3, a + 1]);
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
    let coverage_mismatch = displaced
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
        .filter(|(a, b)| (*a == background) != (*b == background))
        .count();
    assert!(
        coverage_mismatch <= 4,
        "silhouette disagreed with expected offsets at {coverage_mismatch} pixels"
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
    let step = material(&worker, 3, Extent::new(2, 1).unwrap(), vec![1., 0.]);
    let mut welded = request(step, 2, extent, displacement);
    welded.view.camera.yaw = 0.38;
    welded.view.camera.pitch = 0.;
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
