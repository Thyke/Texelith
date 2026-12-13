use crate::{gpu::Gpu, mask_reference};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::*;
use texelith_gpu::*;

pub fn wait<T>(mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = poll() {
            return result;
        }
        assert!(Instant::now() < deadline, "paint layer worker timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub struct Fixture {
    pub worker: GpuWorker,
    pub base: Graph,
    pub extent: Extent,
}

impl Fixture {
    pub fn new(gpu: &Gpu, extent: Extent) -> Self {
        // Constant magenta is exactly representable in linear RGB.
        Self::with_color(gpu, extent, |_| [255, 0, 255, 255])
    }

    pub fn with_color(gpu: &Gpu, extent: Extent, pixel: impl Fn(usize) -> [u8; 4]) -> Self {
        Self::with_sources(gpu, extent, pixel, 0.25)
    }

    pub fn with_sources(
        gpu: &Gpu,
        extent: Extent,
        pixel: impl Fn(usize) -> [u8; 4],
        height: f32,
    ) -> Self {
        Self::with_height_field(gpu, extent, pixel, |_| height)
    }

    pub fn with_height_field(
        gpu: &Gpu,
        extent: Extent,
        pixel: impl Fn(usize) -> [u8; 4],
        height: impl Fn(usize) -> f32,
    ) -> Self {
        let worker =
            GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default()).unwrap();
        let install = |pixels: TypedSourcePixels| {
            let descriptor = pixels.descriptor(extent).unwrap();
            worker
                .install_typed_source(TypedSourceUpload {
                    pixels,
                    descriptor: descriptor.clone(),
                })
                .unwrap();
            assert!(
                matches!(wait(|| worker.try_event()), WorkerEvent::SourceReady { content_hash } if content_hash == descriptor.content_hash)
            );
            descriptor
        };
        let count = (extent.width * extent.height) as usize;
        let color = install(TypedSourcePixels::Rgba8 {
            pixels: (0..count).flat_map(pixel).collect::<Vec<_>>().into(),
            interpretation: InputInterpretation::SrgbPhoto,
        });
        let height = install(TypedSourcePixels::HeightF32(
            (0..count).map(height).collect::<Vec<_>>().into(),
        ));
        let base = configure_material(&material_from_source(color).unwrap(), false, false).unwrap();
        let mut dto = MaterialGraphDto::from(base);
        let node = dto
            .graph
            .iter_mut()
            .find(|n| matches!(n.params, MaterialNodeParams::HeightFromAlbedo { .. }))
            .unwrap();
        node.params = MaterialNodeParams::HeightSource(height);
        node.inputs.clear();
        Self {
            worker,
            base: Graph::try_from(dto).unwrap(),
            extent,
        }
    }

    pub fn layer(&self, strokes: &[PaintStroke], opacity: f32, visible: bool) -> Graph {
        self.layer_with_blend(strokes, opacity, visible, LayerBlend::Normal)
    }

    pub fn layer_with_blend(
        &self,
        strokes: &[PaintStroke],
        opacity: f32,
        visible: bool,
        blend: LayerBlend,
    ) -> Graph {
        let mut session = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: self.base.clone(),
        });
        session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
        let id = session.view_state().selected_layer.unwrap();
        let mut dto = MaterialGraphDto::from(session.snapshot().unwrap().graph);
        dto.graph
            .iter_mut()
            .find(|node| node.id == id)
            .unwrap()
            .params = MaterialNodeParams::PaintLayer {
            ordinal: 1,
            boundary: Boundary::Repeat,
            extent: self.extent,
            visible,
            opacity,
            blend,
            stroke_digest: paint_stroke_digest(strokes).unwrap(),
            strokes: strokes.to_vec(),
        };
        Graph::try_from(dto).unwrap()
    }

    pub fn request(
        &self,
        graph: &Graph,
        kinds: &[MapKind],
        id: u64,
        quality: Quality,
    ) -> MaterialRequest {
        MaterialRequest {
            job_id: JobId(202),
            request_id: id,
            extent: if quality == Quality::Full {
                self.extent
            } else {
                proxy_extent(self.extent).unwrap()
            },
            quality,
            snapshot: Arc::new(EvaluationSnapshot {
                generation: id,
                graph: graph.clone(),
            }),
            outputs: kinds
                .iter()
                .map(|kind| (*kind, graph.material_outputs().unwrap()[kind]))
                .collect(),
        }
    }

    pub fn evaluate(&self, request: MaterialRequest) -> CompletedMaterial {
        let id = request.request_id;
        self.worker.request_material(request).unwrap();
        let bundle = wait(|| {
            if let Some(event) = self.worker.try_event() {
                panic!("material worker: {event:?}");
            }
            self.worker.try_latest_material()
        });
        assert_eq!(bundle.request_id, id);
        bundle
    }

    pub fn clear(&self) {
        self.worker
            .invalidate_result_caches()
            .unwrap()
            .recv_timeout(Duration::from_secs(30))
            .unwrap();
    }
}

pub fn color(id: u64, uv: [f32; 2], rgb: [f32; 3]) -> PaintStroke {
    PaintStroke {
        stroke: BrushStroke {
            id: StrokeId(id),
            projected: None,
            brush: Brush {
                radius: 0.193,
                opacity: 0.75,
                hardness: 1.0,
                mode: MaskMode::Subtract,
                dynamics: Default::default(),
            },
            points: vec![BrushSample {
                uv,
                pressure: 0.875,
            }],
        },
        paint: PaintValues {
            color: Some(rgb),
            ..Default::default()
        },
        erase: false,
        clone: None,
    }
}

pub fn reference(extent: Extent, strokes: &[PaintStroke], opacity: f32) -> Vec<[f64; 4]> {
    reference_over(extent, strokes, opacity, MapKind::Albedo, |_| {
        [1.0, 0.0, 1.0, 1.0]
    })
}

pub fn reference_over(
    extent: Extent,
    strokes: &[PaintStroke],
    opacity: f32,
    map: MapKind,
    base: impl Fn(usize) -> [f64; 4],
) -> Vec<[f64; 4]> {
    reference_blend_over(extent, strokes, opacity, map, LayerBlend::Normal, base)
}

pub fn reference_blend_over(
    extent: Extent,
    strokes: &[PaintStroke],
    opacity: f32,
    map: MapKind,
    blend: LayerBlend,
    base: impl Fn(usize) -> [f64; 4],
) -> Vec<[f64; 4]> {
    let mut accumulation = vec![[0.0; 4]; (extent.width * extent.height) as usize];
    for stroke in strokes {
        let values = match map {
            MapKind::Albedo => stroke.paint.color,
            MapKind::Roughness => stroke.paint.roughness.map(|value| [value, 0.0, 0.0]),
            _ => panic!("unsupported reference map"),
        };
        if !stroke.erase && values.is_none() {
            continue;
        }
        let mut brush = stroke.stroke.clone();
        brush.brush.mode = MaskMode::Replace;
        let alphas = mask_reference::raster(extent, &[brush], Boundary::Repeat);
        for (pa, a) in accumulation.iter_mut().zip(alphas) {
            if let Some(rgb) = values {
                for c in 0..3 {
                    pa[c] = pa[c] * (1.0 - a) + f64::from(rgb[c]) * a;
                }
                pa[3] += (1.0 - pa[3]) * a;
            } else {
                for component in pa {
                    *component *= 1.0 - a;
                }
            }
        }
    }
    for (i, pa) in accumulation.iter_mut().enumerate() {
        let rgb = base(i);
        let alpha = pa[3];
        if alpha == 0.0 {
            *pa = rgb;
            continue;
        }
        let weight = f64::from(opacity) * alpha;
        for (premultiplied, b) in pa[..3].iter_mut().zip(rgb) {
            let p = *premultiplied / alpha;
            let blended = match blend {
                LayerBlend::Normal => p,
                LayerBlend::Multiply => b * p,
                LayerBlend::Screen => 1.0 - (1.0 - b) * (1.0 - p),
                LayerBlend::Overlay if b < 0.5 => 2.0 * b * p,
                LayerBlend::Overlay => 1.0 - 2.0 * (1.0 - b) * (1.0 - p),
                LayerBlend::Add => b + p,
                LayerBlend::SoftLight => b * b * (1.0 - 2.0 * p) + 2.0 * b * p,
                LayerBlend::Subtract => b - p,
                LayerBlend::Darken => b.min(p),
                LayerBlend::Lighten => b.max(p),
            };
            *premultiplied = (b * (1.0 - weight) + blended * weight).clamp(0.0, 1.0);
        }
        pa[3] = 1.0;
    }
    accumulation
}

pub fn compare(actual: &[[f64; 4]], expected: &[[f64; 4]]) {
    assert_eq!(actual.len(), expected.len());
    for (i, (pixel, target)) in actual.iter().zip(expected).enumerate() {
        for c in 0..4 {
            assert!(
                (pixel[c] - target[c]).abs() < 0.001,
                "pixel {i}, channel {c}: {pixel:?} vs {target:?}"
            );
        }
    }
}
