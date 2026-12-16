//! The Plane preview takes a non-square document's aspect: the long side is
//! the plane size, UVs 0–1 span the rectangle, and displacement, shadows and
//! depth picks follow the same per-axis geometry (`ViewState::preview_scale`).
#[path = "common/gpu_availability.rs"]
mod gpu_availability;
#[allow(dead_code)]
#[path = "../examples/mvp_support/t067/support.rs"]
mod support;

use std::sync::Arc;
use texelith_core::*;
use texelith_gpu::{
    pbr::{PbrSettings, ShadowResolution},
    viewport_shared::PreviewContent,
    *,
};

const FRAME: Extent = Extent {
    width: 512,
    height: 256,
};
const RED: [u8; 4] = [230, 30, 30, 255];
const GREEN: [u8; 4] = [30, 230, 30, 255];
const BLUE: [u8; 4] = [30, 30, 230, 255];
const WHITE: [u8; 4] = [230, 230, 230, 255];

fn gpu() -> support::Gpu {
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
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    support::Gpu {
        device: Arc::new(device),
        queue: Arc::new(queue),
    }
}

/// A material with one source map of `extent`.
fn material(
    worker: &GpuWorker,
    id: u64,
    extent: Extent,
    pixels: TypedSourcePixels,
) -> Arc<CompletedMaterial> {
    let height = matches!(pixels, TypedSourcePixels::HeightF32(_));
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
    let (kind, port, params) = if height {
        (
            MapKind::Height,
            OutputPort::Height,
            MaterialNodeParams::HeightSource(descriptor),
        )
    } else {
        (
            MapKind::Albedo,
            OutputPort::Albedo,
            MaterialNodeParams::ColorSource(descriptor),
        )
    };
    let output = OutputRef {
        node: NodeId(1),
        port,
    };
    let outputs = MaterialOutputs::from([(kind, output)]);
    let graph = Graph::try_from(MaterialGraphDto {
        schema_version: 2,
        graph: vec![MaterialNode {
            id: NodeId(1),
            inputs: vec![],
            params,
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

/// Red, green / blue, white quadrants; the top row is v < 0.5.
fn quadrants(worker: &GpuWorker, id: u64, extent: Extent) -> Arc<CompletedMaterial> {
    let pixels = (0..extent.height)
        .flat_map(|y| {
            (0..extent.width).flat_map(move |x| {
                let right = x * 2 >= extent.width;
                match (y * 2 >= extent.height, right) {
                    (false, false) => RED,
                    (false, true) => GREEN,
                    (true, false) => BLUE,
                    (true, true) => WHITE,
                }
            })
        })
        .collect::<Vec<u8>>();
    material(
        worker,
        id,
        extent,
        TypedSourcePixels::Rgba8 {
            pixels: pixels.into(),
            interpretation: InputInterpretation::SrgbPhoto,
        },
    )
}

fn top_down() -> Camera {
    Camera {
        pitch: 1.56,
        distance: 2.4,
        ..Camera::default()
    }
}

fn request(material: Arc<CompletedMaterial>, id: u64, plane_size: f32) -> PreviewRequest {
    PreviewRequest {
        job_id: material.job_id,
        generation: material.generation,
        request_id: id,
        material,
        extent: FRAME,
        view: ViewState {
            mode: ViewMode::ThreeD,
            mesh: PreviewMesh::Plane,
            camera: top_down(),
            setup: PreviewSetup {
                plane_size,
                ..PreviewSetup::default()
            },
            ..Default::default()
        },
        content: PreviewContent::Pbr(PbrSettings::default()),
    }
}

/// World position of a plane UV on the Plane the request draws.
fn world(request: &PreviewRequest, [u, v]: [f32; 2]) -> [f32; 3] {
    let [x, _, z] = request.view.preview_scale(request.material.extent);
    let half = PreviewMesh::PLANE_HALF_EXTENT;
    [x * half * (2. * u - 1.), 0., z * half * (2. * v - 1.)]
}

/// The frame pixel a world point lands on, in the renderer's projection.
fn pixel(request: &PreviewRequest, point: [f32; 3]) -> [usize; 2] {
    let camera = mesh_maps::projection_camera(request.view.camera, request.extent);
    let [x, y, _, w] = camera
        .clip_rows
        .map(|[a, b, c, d]| a * point[0] + b * point[1] + c * point[2] + d);
    [
        ((0.5 + 0.5 * x / w) * request.extent.width as f32) as usize,
        ((0.5 - 0.5 * y / w) * request.extent.height as f32) as usize,
    ]
}

fn rgb(image: &[u8], [x, y]: [usize; 2]) -> [u8; 3] {
    let offset = (y * FRAME.width as usize + x) * 4;
    image[offset..offset + 3].try_into().unwrap()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn a_4_to_1_document_draws_a_4_to_1_plane_with_uvs_spanning_it() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let gpu = gpu();
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = gpu.worker(support::BUDGET).unwrap();
    let strip = quadrants(&worker, 1, Extent::new(8, 2).unwrap());
    let request = request(strip, 2, 2.0);
    assert_eq!(
        request.view.setup.plane_dimensions(request.material.extent),
        [2.0, 0.5]
    );
    let image = gpu
        .read(
            support::render(&worker, request.clone())
                .unwrap()
                .lease
                .texture(),
            4,
        )
        .unwrap();
    let background = rgb(&image, [0, 0]);
    let at = |uv| rgb(&image, pixel(&request, world(&request, uv)));
    // Each quadrant of the document lands on its quarter of the rectangle.
    let dominant = |[r, g, b]: [u8; 3]| {
        let [r, g, b] = [r, g, b].map(i32::from);
        match () {
            _ if r > g + 60 && r > b + 60 => "red",
            _ if g > r + 60 && g > b + 60 => "green",
            _ if b > r + 60 && b > g + 60 => "blue",
            _ if r.min(g).min(b) > 90 => "white",
            _ => "other",
        }
    };
    for (uv, expected) in [
        ([0.25, 0.25], "red"),
        ([0.75, 0.25], "green"),
        ([0.25, 0.75], "blue"),
        ([0.75, 0.75], "white"),
    ] {
        assert_eq!(dominant(at(uv)), expected, "{uv:?}: {:?}", at(uv));
    }
    // The rectangle reaches its four corners and no further.
    for uv in [[0.02, 0.06], [0.98, 0.06], [0.02, 0.94], [0.98, 0.94]] {
        assert_ne!(at(uv), background, "{uv:?}");
    }
    let half = PreviewMesh::PLANE_HALF_EXTENT;
    for point in [
        [0.0, 0.0, 0.25 * half + 0.04],
        [0.0, 0.0, -0.25 * half - 0.04],
        [0.5 * half, 0.0, 0.6 * half],
        [half + 0.04, 0.0, 0.0],
    ] {
        assert_eq!(rgb(&image, pixel(&request, point)), background, "{point:?}");
    }
    // Rendered extent on screen: about four times as wide as deep.
    let covered = |x: usize, y: usize| rgb(&image, [x, y]) != background;
    let row = FRAME.height as usize / 2;
    let column = FRAME.width as usize / 2;
    let width = (0..FRAME.width as usize)
        .filter(|&x| covered(x, row))
        .count();
    let depth = (0..FRAME.height as usize)
        .filter(|&y| covered(column, y))
        .count();
    let ratio = width as f32 / depth as f32;
    assert!((3.7..4.3).contains(&ratio), "{width} × {depth}");
    assert!(pollster::block_on(validation.pop()).is_none());
}

#[test]
fn depth_picks_and_tall_documents_follow_the_same_per_axis_geometry() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let gpu = gpu();
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = gpu.worker(support::BUDGET).unwrap();
    let picker = viewport_resources::DepthPicker::new(&gpu.device);
    // A tall 1:4 document at plane size 3 m: 0.75 m wide, 3 m deep.
    let tall = quadrants(&worker, 1, Extent::new(4, 16).unwrap());
    let mut request = request(tall, 2, 3.0);
    request.view.camera = Camera {
        yaw: 0.35,
        pitch: 0.9,
        distance: 4.5,
        ..Camera::default()
    };
    request.content = PreviewContent::Pbr(PbrSettings {
        pick_depth: true,
        ..Default::default()
    });
    assert_eq!(
        request.view.preview_scale(request.material.extent),
        [0.375, 1.0, 1.5]
    );
    let frame = support::render(&worker, request.clone()).unwrap();
    let depth = frame.depth.as_ref().unwrap();
    for uv in [[0.8, 0.3], [0.2, 0.9], [0.5, 0.5]] {
        let expected = world(&request, uv);
        let [x, y] = pixel(&request, expected);
        let screen = [
            (x as f32 + 0.5) / FRAME.width as f32,
            (y as f32 + 0.5) / FRAME.height as f32,
        ];
        let reply = picker.sample(&gpu.device, &gpu.queue, depth, screen);
        let point = support::wait(|| {
            gpu.device.poll(wgpu::PollType::Poll).unwrap();
            Ok(reply.try_recv().ok())
        })
        .unwrap()
        .expect("the rendered plane under its own UV");
        // Within the pixel's footprint (about 1 cm here).
        let error = (0..3)
            .map(|i| (point[i] - expected[i]).abs())
            .fold(0.0, f32::max);
        assert!(error < 0.03, "{uv:?}: {point:?} vs {expected:?}");
    }
    // Beside the narrow plane, inside the old square: nothing to pick.
    let half = PreviewMesh::PLANE_HALF_EXTENT;
    let [x, y] = pixel(&request, [0.375 * half + 0.15, 0., 0.]);
    let reply = picker.sample(
        &gpu.device,
        &gpu.queue,
        depth,
        [
            (x as f32 + 0.5) / FRAME.width as f32,
            (y as f32 + 0.5) / FRAME.height as f32,
        ],
    );
    let miss = support::wait(|| {
        gpu.device.poll(wgpu::PollType::Poll).unwrap();
        Ok(reply.try_recv().ok())
    })
    .unwrap();
    assert_eq!(miss, None);
    assert!(pollster::block_on(validation.pop()).is_none());
}

#[test]
fn a_displaced_strip_casts_its_shadow_across_the_long_side() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let gpu = gpu();
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = gpu.worker(support::BUDGET).unwrap();
    // A 4:1 height map: midlevel everywhere except a raised wall at u ≈ 0.5.
    let extent = Extent::new(64, 16).unwrap();
    let heights = (0..extent.width * extent.height)
        .map(|i| {
            if (30..34).contains(&(i % extent.width)) {
                1.0
            } else {
                0.5
            }
        })
        .collect::<Vec<f32>>();
    let wall = material(
        &worker,
        1,
        extent,
        TypedSourcePixels::HeightF32(heights.into()),
    );
    let mut request = request(wall, 2, 2.0);
    request.view.camera.distance = 2.0;
    request.view.displacement = Displacement {
        enabled: true,
        strength: 0.3,
        midlevel: 0.5,
        quality: DisplacementQuality::Medium,
    };
    // Low light from +x: the wall's 0.15 m relief throws about 0.43 m of
    // shadow toward -x.
    request.view.light = Light {
        direction: [1.0, 0.35, 0.0],
        ..Light::default()
    };
    let render = |shadows: bool, id: u64| {
        let mut request = request.clone();
        request.request_id = id;
        request.content = PreviewContent::Pbr(PbrSettings {
            shadow_resolution: if shadows {
                ShadowResolution::K2
            } else {
                ShadowResolution::Off
            },
            shadow_strength: 1.0,
            ..Default::default()
        });
        gpu.read(
            support::render(&worker, request).unwrap().lease.texture(),
            4,
        )
        .unwrap()
    };
    let off = render(false, 3);
    let on = render(true, 4);
    let luma = |image: &[u8], u: f32| {
        rgb(image, pixel(&request, world(&request, [u, 0.5])))
            .into_iter()
            .map(u32::from)
            .sum::<u32>()
    };
    // The wall's shadow falls toward -x, from its foot at u ≈ 0.47 to about
    // u ≈ 0.18 (0.43 m away).
    for u in [0.22, 0.3, 0.4, 0.45] {
        assert!(luma(&on, u) + 100 < luma(&off, u), "u={u}");
    }
    // The lit side, out to the strip's end, keeps exactly the unshadowed light.
    for u in [0.55, 0.7, 0.85, 0.975] {
        assert_eq!(luma(&on, u), luma(&off, u), "u={u}");
    }
    // Past the shadow's end the far side is lit again (within filtering
    // noise): the light's frustum spans the strip's whole 2 m.
    for u in [0.025, 0.075, 0.125] {
        assert!(
            luma(&on, u).abs_diff(luma(&off, u)) * 50 <= luma(&off, u),
            "u={u}"
        );
    }
    assert!(pollster::block_on(validation.pop()).is_none());
}

/// Run before and after a change to the Plane to confirm square documents
/// render bit-identically.
#[test]
#[ignore = "prints square Plane frame hashes for a before/after comparison"]
fn print_square_plane_frame_hashes() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let gpu = gpu();
    let worker = gpu.worker(support::BUDGET).unwrap();
    let mut id = 10;
    for name in ["albedo", "height"] {
        // The worker previews only its latest material.
        let material = if name == "albedo" {
            quadrants(&worker, 1, Extent::new(4, 4).unwrap())
        } else {
            let heights = (0..256)
                .map(|i| if (6..9).contains(&(i % 16)) { 0.9 } else { 0.5 })
                .collect::<Vec<f32>>();
            material(
                &worker,
                2,
                Extent::new(16, 16).unwrap(),
                TypedSourcePixels::HeightF32(heights.into()),
            )
        };
        for plane_size in [2.0, 4.0] {
            for shadows in [false, true] {
                let mut request = request(material.clone(), id, plane_size);
                id += 1;
                request.view.camera = Camera {
                    yaw: 0.4,
                    pitch: 0.6,
                    distance: 3.0 * plane_size / 2.0,
                    ..Camera::default()
                };
                request.view.displacement = Displacement::for_new_document();
                request.view.light.direction = [1.0, 0.5, 0.3];
                request.content = PreviewContent::Pbr(PbrSettings {
                    shadow_resolution: if shadows {
                        ShadowResolution::K2
                    } else {
                        ShadowResolution::Off
                    },
                    ..Default::default()
                });
                let frame = support::render(&worker, request).unwrap();
                let image = gpu.read(frame.lease.texture(), 4).unwrap();
                eprintln!(
                    "square {name} plane {plane_size} m shadows {shadows}: fnv1a {:016x}",
                    fnv1a(&image)
                );
            }
        }
    }
}
