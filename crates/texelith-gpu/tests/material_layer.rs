#[allow(dead_code)]
#[path = "support/abi.rs"]
mod abi;
#[allow(dead_code)]
#[path = "paint_layer/fixture.rs"]
mod fixture;
#[path = "mvp_t057/gpu.rs"]
mod gpu;
#[path = "common/gpu_availability.rs"]
mod gpu_availability;
#[allow(dead_code)]
#[path = "mvp_t056/reference.rs"]
mod mask_reference;

use fixture::{Fixture, wait};
use gpu::{Gpu, with_gpu};
use texelith_core::*;
use texelith_gpu::*;

const ALBEDO: [MapKind; 1] = [MapKind::Albedo];
const CHANNELS: [MapKind; 5] = [
    MapKind::Albedo,
    MapKind::Height,
    MapKind::Roughness,
    MapKind::Metallic,
    MapKind::Normal,
];
const GREEN: [f64; 4] = [0.0, 1.0, 0.0, 1.0];

fn ramp(gpu: &Gpu, width: u32, height: u32) -> Fixture {
    Fixture::with_height_field(
        gpu,
        Extent::new(width, height).unwrap(),
        |_| [128, 128, 128, 255],
        |i| (i % width as usize) as f32 / (width - 1) as f32,
    )
}

fn install(
    f: &Fixture,
    width: u32,
    height: u32,
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> SourceDescriptor {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            rgba.extend(pixel(x, y));
        }
    }
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: rgba.into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels
        .descriptor(Extent::new(width, height).unwrap())
        .unwrap();
    f.worker
        .install_typed_source(TypedSourceUpload {
            pixels,
            descriptor: descriptor.clone(),
        })
        .unwrap();
    assert!(
        matches!(wait(|| f.worker.try_event()), WorkerEvent::SourceReady { content_hash } if content_hash == descriptor.content_hash)
    );
    descriptor
}

fn layer(
    f: &Fixture,
    source: &SourceDescriptor,
    parameters: &[(ParameterId, ParameterValue)],
) -> Graph {
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: f.base.clone(),
    });
    let token = ImportToken(225);
    session
        .dispatch(CommandRequest::AddMaterialLayer {
            token,
            source: OpaqueLocator("installed layer photo".into()),
        })
        .unwrap();
    session
        .complete_layer_material_import(token, source.clone())
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    for (parameter, value) in parameters.iter().cloned() {
        session
            .dispatch(CommandRequest::SetParameter {
                address: ParameterAddress { node, parameter },
                value,
                gesture: None,
            })
            .unwrap();
    }
    session.snapshot().unwrap().graph
}

fn full(f: &Fixture, graph: &Graph, kinds: &[MapKind], id: u64) -> CompletedMaterial {
    f.evaluate(f.request(graph, kinds, id, Quality::Full))
}

fn read(gpu: &Gpu, material: &CompletedMaterial, kind: MapKind) -> Vec<[f64; 4]> {
    let texture = material.outputs[&kind].texture();
    assert_eq!(
        (texture.width(), texture.height()),
        (material.extent.width, material.extent.height)
    );
    gpu.read(texture)
}

fn near(actual: [f64; 4], expected: [f64; 4]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 0.001),
        "{actual:?} vs {expected:?}"
    );
}

fn mix(a: [f64; 4], b: [f64; 4], weight: f64) -> [f64; 4] {
    std::array::from_fn(|c| a[c] * (1.0 - weight) + b[c] * weight)
}

#[test]
fn height_modes_use_one_weight_for_every_channel() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let f = ramp(gpu, 128, 128);
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let base = full(&f, &f.base, &CHANNELS, 1);
        let selected = layer(&f, &photo, &[(HeightBlend, Bool(false))]);
        let selected = configure_material(&selected, true, false).unwrap();
        let selected = full(&f, &selected, &CHANNELS, 2);
        let base_h = read(gpu, &base, MapKind::Height);
        let layer_h = read(gpu, &selected, MapKind::Height);
        assert!(layer_h.iter().all(|p| p[0] == 0.5));
        assert!(
            read(gpu, &selected, MapKind::Albedo)
                .iter()
                .all(|p| *p == GREEN)
        );

        for (id, cover, offset, softness, opacity) in [
            (3, false, 0.0, 0.0, 1.0),
            (4, true, 0.0, 0.0, 1.0),
            (5, false, 0.25, 0.0, 1.0),
            (6, false, 0.0, 0.4, 0.75),
        ] {
            let graph = layer(
                &f,
                &photo,
                &[
                    (CoverFromAbove, Bool(cover)),
                    (HeightOffset, Float(offset)),
                    (HeightSoftness, Float(softness)),
                    (LayerOpacity, Float(opacity)),
                ],
            );
            let actual = full(&f, &graph, &CHANNELS, id);
            for kind in CHANNELS[..4].iter().copied() {
                let before = read(gpu, &base, kind);
                let over = read(gpu, &selected, kind);
                assert_ne!(before, over, "ineffective {kind:?} fixture");
                for (i, pixel) in read(gpu, &actual, kind).into_iter().enumerate() {
                    let s = (f64::from(softness) * 0.5).max(1e-4);
                    let difference = if cover {
                        base_h[i][0] - 0.5
                    } else {
                        0.5 - base_h[i][0]
                    };
                    let d = difference + f64::from(offset);
                    let t = ((d + s) / (2.0 * s)).clamp(0.0, 1.0);
                    let w = t * t * (3.0 - 2.0 * t) * f64::from(opacity);
                    let target = if kind == MapKind::Height {
                        let h_eff = if cover {
                            over[i][0] - f64::from(offset)
                        } else {
                            over[i][0] + f64::from(offset)
                        };
                        [h_eff, 0.0, 0.0, 1.0]
                    } else {
                        over[i]
                    };
                    near(pixel, mix(before[i], target, w));
                }
            }
            assert_ne!(
                read(gpu, &actual, MapKind::Normal),
                read(gpu, &base, MapKind::Normal)
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn uniform_opacity_aliases_and_unclamped_height() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let f = Fixture::with_sources(
            gpu,
            Extent::new(64, 64).unwrap(),
            |_| [128, 128, 128, 255],
            1.5,
        );
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let kinds = [MapKind::Albedo, MapKind::Height];
        let base = full(&f, &f.base, &kinds, 1);
        let base_color = read(gpu, &base, MapKind::Albedo)[0];
        let half = layer(
            &f,
            &photo,
            &[(HeightBlend, Bool(false)), (LayerOpacity, Float(0.5))],
        );
        let half = full(&f, &half, &kinds, 2);
        for pixel in read(gpu, &half, MapKind::Albedo) {
            near(pixel, mix(base_color, GREEN, 0.5));
        }
        assert!(
            read(gpu, &half, MapKind::Height)
                .iter()
                .all(|pixel| pixel[0] == 1.0)
        );

        let raised = layer(
            &f,
            &photo,
            &[(HeightOffset, Float(0.75)), (HeightSoftness, Float(0.0))],
        );
        let raised = full(&f, &raised, &kinds, 3);
        assert_eq!(
            read(gpu, &raised, MapKind::Albedo),
            read(gpu, &base, MapKind::Albedo)
        );
        assert!(
            read(gpu, &raised, MapKind::Height)
                .iter()
                .all(|pixel| pixel[0] == 1.5)
        );
        let base = full(&f, &f.base, &kinds, 4);
        for (i, parameter) in [(LayerOpacity, Float(0.0)), (LayerVisible, Bool(false))]
            .into_iter()
            .enumerate()
        {
            let graph = layer(&f, &photo, &[parameter]);
            let actual = full(&f, &graph, &kinds, 5 + i as u64);
            for kind in kinds {
                assert_eq!(
                    actual.outputs[&kind].texture(),
                    base.outputs[&kind].texture()
                );
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn photo_magnifies_periodically_and_minifies_over_the_footprint() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 128, 128);
        let parameters = [(ParameterId::HeightBlend, ParameterValue::Bool(false))];
        let stripes = install(&f, 64, 64, |x, _| [0, if x < 32 { 0 } else { 255 }, 0, 255]);
        let graph = layer(&f, &stripes, &parameters);
        let actual = full(&f, &graph, &ALBEDO, 1);
        let pixels = read(gpu, &actual, MapKind::Albedo);
        for (i, actual) in pixels.into_iter().enumerate() {
            let green = match i % 128 {
                0 | 63 => 0.25,
                64 | 127 => 0.75,
                1..63 => 0.0,
                _ => 1.0,
            };
            near(actual, [0.0, green, 0.0, 1.0]);
        }

        let checker = install(&f, 256, 256, |x, y| {
            [0, if (x + y) % 2 == 0 { 128 } else { 255 }, 0, 255]
        });
        let graph = layer(&f, &checker, &parameters);
        let actual = full(&f, &graph, &ALBEDO, 2);
        let green = (1.0 + ((128.0_f64 / 255.0 + 0.055) / 1.055).powf(2.4)) / 2.0;
        for pixel in read(gpu, &actual, MapKind::Albedo) {
            near(pixel, [0.0, green, 0.0, 1.0]);
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn proxy_matches_full_and_keeps_private_source_cache_separate() {
    with_gpu(|gpu| {
        let f = Fixture::with_height_field(
            gpu,
            Extent::new(2048, 32).unwrap(),
            |i| [if i % 2 == 0 { 64 } else { 192 }, 0, 0, 255],
            |i| (i % 2048) as f32 / 2047.0,
        );
        let base_source = f
            .base
            .material_nodes()
            .iter()
            .find_map(|node| {
                if let MaterialNodeParams::ColorSource(source) = &node.params {
                    Some(source)
                } else {
                    None
                }
            })
            .unwrap();
        let graph = layer(
            &f,
            base_source,
            &[(ParameterId::LayerOpacity, ParameterValue::Float(0.75))],
        );
        // Prime the canonical ColorSource cache with the exact same descriptor and request extent.
        let base = f.evaluate(f.request(&f.base, &ALBEDO, 1, Quality::Proxy));
        let shared_photo = f.evaluate(f.request(&graph, &ALBEDO, 2, Quality::Proxy));
        for (actual, expected) in read(gpu, &shared_photo, MapKind::Albedo)
            .into_iter()
            .zip(read(gpu, &base, MapKind::Albedo))
        {
            near(actual, expected);
        }

        let green = install(&f, 512, 32, |_, _| [0, 255, 0, 255]);
        let graph = layer(&f, &green, &[]);
        let rendered = full(&f, &graph, &ALBEDO, 3);
        let proxy = f.evaluate(f.request(&graph, &ALBEDO, 4, Quality::Proxy));
        assert_eq!(proxy.extent, Extent::new(1024, 16).unwrap());
        let full_pixels = read(gpu, &rendered, MapKind::Albedo);
        let proxy_pixels = read(gpu, &proxy, MapKind::Albedo);
        assert_eq!(proxy_pixels[0], GREEN);
        assert_eq!(proxy_pixels[1023][1], 0.0);
        for (i, actual) in proxy_pixels.into_iter().enumerate() {
            let p = 2 * (i % 1024) + 4096 * (i / 1024);
            let expected = std::array::from_fn(|c| {
                [p, p + 1, p + 2048, p + 2049]
                    .into_iter()
                    .map(|j| full_pixels[j][c])
                    .sum::<f64>()
                    / 4.0
            });
            near(actual, expected);
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn export_captures_the_photo_and_contains_the_height_blend() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 128, 128);
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let graph = layer(
            &f,
            &photo,
            &[(ParameterId::HeightSoftness, ParameterValue::Float(0.0))],
        );
        let albedo = graph.material_outputs().unwrap()[&MapKind::Albedo];
        let snapshot = EvaluationSnapshot {
            generation: 1,
            graph,
        };
        let plan = ExportPlan {
            source_extent: f.extent,
            size: SizePolicy::Keep,
            naming: "T_{name}_{map}".into(),
            profile: EngineProfile {
                id: "custom".into(),
                revision: 1,
                engine_safe_srgb: false,
                normal_convention: NormalConvention::OpenGl,
            },
            outputs: vec![ExportOutput {
                name: "albedo".into(),
                format: ExportFormat::Png8,
                channels: [Component::R, Component::G, Component::B]
                    .map(|c| ChannelSpec {
                        source: ChannelSource::Map(albedo, c),
                        invert: false,
                        transfer: Transfer::Linear,
                    })
                    .into(),
                normal_has_negative_z: false,
                quantization: None,
                import_hints: None,
            }],
            displacement: DisplacementSettings::default(),
            padding: Boundary::Repeat,
        };
        let capture = ExportCapture::new(&snapshot, 1, &plan).unwrap();
        assert!(capture.sources.contains(&photo));
        f.worker
            .request_export(ExportRequest::new(JobId(225), capture, plan).unwrap())
            .unwrap();
        let plane = wait(|| {
            if let Some(progress) = f.worker.try_export_progress() {
                assert!(
                    !matches!(progress.stage, ExportStage::Failed | ExportStage::Cancelled),
                    "{progress:?}"
                );
            }
            f.worker.try_export_plane()
        });
        assert_eq!(plane.metadata.extent, f.extent);
        let pixels = plane.pixels.as_chunks::<3>().0;
        assert_eq!(pixels.len(), 128 * 128);
        for (i, &actual) in pixels.iter().enumerate() {
            assert_eq!(actual, if i % 128 < 64 { [0, 255, 0] } else { [55; 3] });
        }
        f.worker.acknowledge_export(plane, Ok(())).unwrap();
        f.worker.join().unwrap();
    });
}

#[test]
fn height_blend_is_continuous_at_transition_and_scales_layer_relief() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let width = 128;
        let f = ramp(gpu, width, 64);
        let flat = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let ramp_step = 1.0 / f64::from(width - 1);

        for cover in [false, true] {
            let graph = layer(
                &f,
                &flat,
                &[
                    (CoverFromAbove, Bool(cover)),
                    (HeightOffset, Float(0.3)),
                    (HeightSoftness, Float(0.0)),
                ],
            );
            let rendered = full(
                &f,
                &graph,
                &[MapKind::Height, MapKind::Albedo],
                1 + u64::from(cover),
            );
            let heights = read(gpu, &rendered, MapKind::Height);
            let albedo = read(gpu, &rendered, MapKind::Albedo);
            let row = &heights[..width as usize];
            let max_step = row
                .windows(2)
                .map(|pair| (pair[1][0] - pair[0][0]).abs())
                .fold(0.0_f64, f64::max);
            assert!(
                max_step <= ramp_step + 1e-4,
                "cover={cover}: height jumped by {max_step} across transition (ramp step {ramp_step})"
            );
            // Confirm the transition crosses from covered to base in the row.
            assert_ne!(albedo[0], albedo[width as usize - 1]);
        }

        let relief = install(&f, 64, 64, |x, _| {
            if (x / 8) % 2 == 0 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        for (id_base, height_blend, offset) in [(10, true, 0.8), (20, false, 0.0)] {
            let full_scale = layer(
                &f,
                &relief,
                &[
                    (HeightBlend, Bool(height_blend)),
                    (HeightOffset, Float(offset)),
                    (HeightSoftness, Float(0.0)),
                    (HeightScale, Float(1.0)),
                ],
            );
            let half_scale = layer(
                &f,
                &relief,
                &[
                    (HeightBlend, Bool(height_blend)),
                    (HeightOffset, Float(offset)),
                    (HeightSoftness, Float(0.0)),
                    (HeightScale, Float(0.5)),
                ],
            );
            let full_out = full(
                &f,
                &full_scale,
                &[MapKind::Height, MapKind::Albedo],
                id_base,
            );
            let half_out = full(
                &f,
                &half_scale,
                &[MapKind::Height, MapKind::Albedo],
                id_base + 1,
            );
            let full_h = read(gpu, &full_out, MapKind::Height);
            let half_h = read(gpu, &half_out, MapKind::Height);
            let full_a = read(gpu, &full_out, MapKind::Albedo);
            let half_a = read(gpu, &half_out, MapKind::Albedo);
            let covered: Vec<usize> = if height_blend {
                // Inside the left covered region where base_h <= 0.25 and layer albedo is black or white.
                (0..full_h.len())
                    .filter(|&i| {
                        (i % width as usize) < 32
                            && (full_a[i][0] < 0.05 || full_a[i][0] > 0.95)
                            && (half_a[i][0] < 0.05 || half_a[i][0] > 0.95)
                    })
                    .collect()
            } else {
                (0..full_h.len()).collect()
            };
            assert!(!covered.is_empty());
            let span = |values: &[[f64; 4]]| {
                let min = covered
                    .iter()
                    .map(|&i| values[i][0])
                    .fold(f64::INFINITY, f64::min);
                let max = covered
                    .iter()
                    .map(|&i| values[i][0])
                    .fold(f64::NEG_INFINITY, f64::max);
                max - min
            };
            let full_span = span(&full_h);
            let half_span = span(&half_h);
            assert!(
                full_span > 0.05,
                "expected non-trivial relief, got {full_span}"
            );
            assert!(
                (half_span - 0.5 * full_span).abs() < 1e-3,
                "height_blend={height_blend}: expected half relief {}, got {half_span}",
                0.5 * full_span
            );
            for &i in &covered {
                near(
                    [half_h[i][0], 0.0, 0.0, 1.0],
                    [
                        0.5 * (full_h[i][0] - f64::from(offset)) + f64::from(offset),
                        0.0,
                        0.0,
                        1.0,
                    ],
                );
            }
        }
        f.worker.join().unwrap();
    });
}
