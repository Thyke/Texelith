#[allow(dead_code)]
#[path = "support/abi.rs"]
mod abi;
#[allow(dead_code)]
#[path = "mvp_t057/gpu.rs"]
mod gpu;
#[path = "common/gpu_availability.rs"]
mod gpu_availability;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::{
    EvaluationSnapshot, Extent, Graph, ImportToken, InputInterpretation, Node, NodeId, NodeParams,
    SourceDescriptor,
};
use texelith_gpu::{
    GpuConfig, GpuWorker, Quality, RenderRequest, TypedSourcePixels, TypedSourceUpload, WorkerEvent,
};

fn wait<T>(mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(Instant::now() < deadline, "GPU worker timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn image(extent: Extent, value: u8) -> TypedSourceUpload {
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: vec![value; (extent.width * extent.height * 4) as usize].into(),
        interpretation: InputInterpretation::LinearHeight,
    };
    TypedSourceUpload {
        descriptor: pixels.descriptor(extent).unwrap(),
        pixels,
    }
}

fn render(worker: &GpuWorker, id: u64, source: SourceDescriptor) {
    let extent = source.extent;
    let node = NodeId(1);
    let graph = Graph::new(
        vec![Node {
            id: node,
            input: None,
            params: NodeParams::Source(source),
        }],
        node,
    )
    .unwrap();
    worker
        .request(RenderRequest {
            request_id: id,
            snapshot: Arc::new(EvaluationSnapshot {
                generation: id,
                graph,
            }),
            output: node,
            extent,
            quality: Quality::Full,
        })
        .unwrap();
}

fn install(worker: &GpuWorker, upload: TypedSourceUpload) {
    let expected = upload.descriptor.content_hash;
    worker.install_typed_source(upload).unwrap();
    let event = wait(|| worker.try_event());
    assert!(
        matches!(event, WorkerEvent::SourceReady { content_hash } if content_hash == expected),
        "{event:?}"
    );
}

#[test]
fn pending_source_pin_survives_eviction_and_releases_on_unpin() {
    gpu::with_gpu(|gpu| {
        let worker =
            GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default()).unwrap();
        let extent = Extent::new(16, 16).unwrap();
        let first = image(extent, 1);
        let protected = first.descriptor.clone();
        let token = ImportToken(1);
        worker.pin_sources(token, vec![protected.content_hash]);
        install(&worker, first);

        let capacity = u8::try_from(worker.source_quota().max_count).unwrap();
        for value in 2..=capacity {
            install(&worker, image(extent, value));
        }
        let overflow = image(extent, capacity + 1);
        let newest = overflow.descriptor.clone();
        install(&worker, overflow);
        render(&worker, 1, protected.clone());
        wait(|| {
            worker
                .try_latest()
                .map(Ok)
                .or_else(|| worker.try_event().map(Err))
        })
        .unwrap();

        worker.unpin_sources(token);
        // Move the interactive scheduler's retention to another source first.
        render(&worker, 2, newest);
        wait(|| {
            worker
                .try_latest()
                .map(Ok)
                .or_else(|| worker.try_event().map(Err))
        })
        .unwrap();
        install(&worker, image(extent, capacity + 2));
        render(&worker, 3, protected);
        let event = wait(|| {
            worker.try_event().or_else(|| {
                worker
                    .try_latest()
                    .map(|_| panic!("unpinned source still resident"))
            })
        });
        assert!(
            matches!(event, WorkerEvent::Error(error) if error.0.contains("source hash is not installed"))
        );
        worker.join().unwrap();
    });
}
