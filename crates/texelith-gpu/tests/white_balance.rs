//! White balance on the photo colour source, evaluated by the real worker.
#[path = "common/gpu_availability.rs"]
mod gpu_availability;

#[allow(dead_code)]
#[path = "../examples/mvp_support/t067/png.rs"]
mod png;
#[allow(dead_code)]
#[path = "../examples/mvp_support/t067/support.rs"]
mod support;

use std::sync::Arc;
use texelith_core::*;
use texelith_gpu::*;

fn with_worker(run: impl FnOnce(&support::Gpu, &GpuWorker)) {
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
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let g = support::Gpu {
        device: Arc::new(device),
        queue: Arc::new(queue),
    };
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let worker = g.worker(support::BUDGET).unwrap();
    run(&g, &worker);
    let error = pollster::block_on(scope.pop());
    assert!(
        error.is_none(),
        "white balance validation failed: {error:?}"
    );
}

/// A 4x4 photo: one warm-tinted pixel that should be grey, the rest a ramp.
fn photo(worker: &GpuWorker) -> SourceDescriptor {
    let extent = Extent::new(4, 4).unwrap();
    let mut rgba = Vec::new();
    for i in 0..16u8 {
        rgba.extend(if i == 5 {
            [200, 160, 110, 255]
        } else {
            [i * 15, 100, 255 - i * 15, 255]
        });
    }
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: Arc::from(rgba),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(extent).unwrap();
    worker
        .install_typed_source(TypedSourceUpload {
            descriptor: descriptor.clone(),
            pixels,
        })
        .unwrap();
    let event = support::wait(|| Ok(worker.try_event())).unwrap();
    assert!(matches!(event, WorkerEvent::SourceReady { .. }));
    descriptor
}

fn albedo(g: &support::Gpu, worker: &GpuWorker, params: MaterialNodeParams, id: u64) -> Vec<f32> {
    let output = OutputRef {
        node: NodeId(1),
        port: OutputPort::Albedo,
    };
    let outputs = MaterialOutputs::from([(MapKind::Albedo, output)]);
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
            request_id: id,
            snapshot: Arc::new(EvaluationSnapshot {
                generation: id,
                graph,
            }),
            outputs,
            extent: Extent::new(4, 4).unwrap(),
            quality: Quality::Full,
        })
        .unwrap();
    let material = support::wait(|| {
        support::no_error(worker)?;
        Ok(worker.try_latest_material())
    })
    .unwrap();
    let bytes = g
        .read(material.outputs[&MapKind::Albedo].texture(), 8)
        .unwrap();
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| support::half(u16::from_le_bytes(*b)))
        .collect()
}

fn pixel(values: &[f32], index: usize) -> [f32; 3] {
    [
        values[index * 4],
        values[index * 4 + 1],
        values[index * 4 + 2],
    ]
}

#[test]
fn picking_a_tinted_pixel_makes_it_neutral_and_identity_changes_nothing() {
    with_worker(|g, worker| {
        let source = photo(worker);
        let plain = albedo(
            g,
            worker,
            MaterialNodeParams::ColorSource(source.clone()),
            1,
        );
        // Identity gain is stored as the plain source: the same output, bit for bit.
        let identity = MaterialNodeParams::balanced_color_source(source.clone(), [1.0; 3]);
        assert!(matches!(identity, MaterialNodeParams::ColorSource(_)));
        assert_eq!(albedo(g, worker, identity, 2), plain);

        let tinted = pixel(&plain, 5);
        assert!(tinted[0] > tinted[2] * 1.5, "{tinted:?}");
        let gain = white_balance_gain(tinted, [1.0; 3]).unwrap();
        let balanced = albedo(
            g,
            worker,
            MaterialNodeParams::balanced_color_source(source, gain),
            3,
        );
        let grey = pixel(&balanced, 5);
        let luminance = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        for c in grey {
            // Rgba16Float storage: about three significant digits.
            assert!((c - grey[1]).abs() < 2e-3, "not neutral: {grey:?}");
        }
        assert!((luminance(grey) - luminance(tinted)).abs() < 2e-3);
        // Every other pixel carries the same per-channel gain.
        let (before, after) = (pixel(&plain, 2), pixel(&balanced, 2));
        for c in 0..3 {
            assert!((after[c] - before[c] * gain[c]).abs() < 2e-3 * (1.0 + before[c]));
        }
    });
}
