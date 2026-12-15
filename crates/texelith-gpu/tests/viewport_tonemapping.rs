//! Viewport tone mapping and display exposure on the real PBR viewport path.
#[path = "common/gpu_availability.rs"]
mod gpu_availability;

#[allow(dead_code)]
#[path = "../examples/mvp_support/t067/png.rs"]
mod png;
#[allow(dead_code)]
#[path = "../examples/mvp_support/t067/support.rs"]
mod support;

use std::sync::Arc;
use texelith_core::{Camera, Extent, PreviewMesh};
use texelith_gpu::{
    ibl::Environment,
    pbr::{PbrSettings, ToneMapping},
    viewport_shared::PreviewContent,
};

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn with_viewport(run: impl FnOnce(&mut dyn FnMut(PbrSettings, bool) -> Vec<u8>)) {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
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
    .expect("real GPU required");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: 4096,
            ..Default::default()
        },
        ..Default::default()
    }))
    .unwrap();
    let g = support::Gpu {
        device: Arc::new(device),
        queue: Arc::new(queue),
    };
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = g.worker(support::BUDGET).unwrap();
    let material = support::material(&worker).unwrap();
    let extent = Extent::new(256, 192).unwrap();
    let sky = Arc::new(Environment::procedural());
    let mut id = 2;
    let mut render = |settings: PbrSettings, environment: bool| {
        let mut request = support::request(material.clone(), id, extent, sky.clone(), 0.35, 0.0);
        id += 1;
        request.view.camera = Camera {
            yaw: 0.45,
            pitch: 0.3,
            distance: 3.6,
            ..Default::default()
        };
        request.view.mesh = PreviewMesh::Sphere;
        request.view.light.intensity = 3.0;
        request.content = if environment {
            PreviewContent::Ibl {
                settings,
                environment: sky.clone(),
                exposure: 0.,
            }
        } else {
            PreviewContent::Pbr(settings)
        };
        let frame = support::render(&worker, request).unwrap();
        g.read(frame.lease.texture(), 4).unwrap()
    };
    run(&mut render);
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "viewport validation failed: {error:?}");
}

fn lit() -> PbrSettings {
    PbrSettings {
        background_visible: true,
        roughness: Some(0.35),
        metallic: Some(0.0),
        ..Default::default()
    }
}

#[test]
#[ignore = "prints the Standard frame hash for a before/after comparison"]
fn print_standard_frame_hash() {
    with_viewport(|render| {
        let frame = render(lit(), true);
        eprintln!("standard frame fnv1a {:016x}", fnv1a(&frame));
    });
}

fn luma_sum(pixels: &[u8]) -> u64 {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
        .sum()
}

#[test]
fn standard_tonemapping_and_display_exposure_on_the_viewport() {
    with_viewport(|render| {
        // Standard at 0 EV is the default frame, sky included.
        let default = render(lit(), true);
        let explicit = render(
            PbrSettings {
                tone_mapping: ToneMapping::Standard,
                display_exposure: 0.0,
                ..lit()
            },
            true,
        );
        assert_eq!(fnv1a(&default), fnv1a(&explicit));

        // +1 EV of display exposure doubles linear radiance before the curve:
        // the frame equals one whose material radiance was doubled upstream.
        // Without an environment, nothing else in the frame is radiance.
        for tone_mapping in ToneMapping::ALL {
            let display = render(
                PbrSettings {
                    tone_mapping,
                    display_exposure: 1.0,
                    ..lit()
                },
                false,
            );
            let doubled = render(
                PbrSettings {
                    tone_mapping,
                    exposure: 1.0,
                    ..lit()
                },
                false,
            );
            assert_eq!(display, doubled, "{tone_mapping:?}");
        }

        // The curves differ from each other on the lit material.
        let frames = ToneMapping::ALL.map(|tone_mapping| {
            render(
                PbrSettings {
                    tone_mapping,
                    ..lit()
                },
                false,
            )
        });
        assert_ne!(frames[0], frames[1]);
        assert_ne!(frames[0], frames[2]);
        assert_ne!(frames[1], frames[2]);

        // Display exposure also scales the sky; the material exposure does not.
        let corner = |pixels: &[u8]| luma_sum(&pixels[..4 * 16]);
        let dim_display = render(
            PbrSettings {
                display_exposure: -2.0,
                ..lit()
            },
            true,
        );
        let dim_material = render(
            PbrSettings {
                exposure: -2.0,
                ..lit()
            },
            true,
        );
        assert!(corner(&dim_display) < corner(&default));
        assert_eq!(corner(&dim_material), corner(&default));
        assert!(luma_sum(&dim_display) < luma_sum(&default));
    });
}

#[test]
fn validation_overlay_marks_out_of_range_albedo_only_when_enabled() {
    with_viewport(|render| {
        let off = render(lit(), false);
        let on = render(
            PbrSettings {
                validate: true,
                ..lit()
            },
            false,
        );
        // The support material's albedo is mid grey, inside the range.
        assert_eq!(off, on);
        // Forcing a black base colour drives the albedo below 30/255: blue.
        let black = PbrSettings {
            base_color: [0.0; 3],
            validate: true,
            ..lit()
        };
        let marked = render(black, false);
        let center = &marked[(96 * 256 + 128) * 4..(96 * 256 + 128) * 4 + 3];
        assert!(
            center[2] > 150 && center[0] < 90,
            "dark albedo is not marked blue: {center:?}"
        );
        // A metal with dark albedo is marked orange.
        let metal = render(
            PbrSettings {
                metallic: Some(1.0),
                ..black
            },
            false,
        );
        let center = &metal[(96 * 256 + 128) * 4..(96 * 256 + 128) * 4 + 3];
        assert!(
            center[0] > 150 && center[2] < 90,
            "dark metal is not marked orange: {center:?}"
        );
    });
}
