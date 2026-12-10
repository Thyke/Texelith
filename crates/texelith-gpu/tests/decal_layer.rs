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

fn grey(gpu: &Gpu, width: u32, height: u32) -> Fixture {
    Fixture::with_color(gpu, Extent::new(width, height).unwrap(), |_| {
        [128, 128, 128, 255]
    })
}

fn install(f: &Fixture, extent: Extent, pixels: impl Fn(u32, u32) -> [u8; 4]) -> SourceDescriptor {
    let mut rgba = Vec::with_capacity((extent.width * extent.height * 4) as usize);
    for y in 0..extent.height {
        for x in 0..extent.width {
            rgba.extend(pixels(x, y));
        }
    }
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: rgba.into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(extent).unwrap();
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

fn install_solid(f: &Fixture, rgba: [u8; 4]) -> SourceDescriptor {
    install(f, Extent::new(64, 32).unwrap(), |_, _| rgba)
}

fn decal(
    f: &Fixture,
    source: SourceDescriptor,
    overrides: &[(ParameterId, ParameterValue)],
) -> Graph {
    use ParameterId::*;
    use ParameterValue::Float;
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: f.base.clone(),
    });
    let token = ImportToken(1);
    session
        .dispatch(CommandRequest::AddDecalLayer {
            token,
            source: OpaqueLocator("installed decal".into()),
        })
        .unwrap();
    session.complete_decal_import(token, source).unwrap();
    let node = session.view_state().selected_layer.unwrap();
    let defaults = [(DecalWidth, Float(0.5)), (DecalHeight, Float(0.25))];
    for (parameter, value) in defaults.iter().chain(overrides).cloned() {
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

fn render(f: &Fixture, graph: &Graph, kinds: &[MapKind], id: u64) -> CompletedMaterial {
    f.evaluate(f.request(graph, kinds, id, Quality::Full))
}

fn near(actual: [f64; 4], expected: [f64; 4]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 0.001, "{actual:?} vs {expected:?}");
    }
}

fn srgb(code: u8) -> f64 {
    ((f64::from(code) / 255.0 + 0.055) / 1.055).powf(2.4)
}

#[test]
fn opaque_rectangle_and_unmodified_channels() {
    with_gpu(|gpu| {
        let f = grey(gpu, 96, 80);
        let image = install_solid(&f, [255, 0, 0, 255]);
        let kinds = [
            MapKind::Albedo,
            MapKind::Height,
            MapKind::Roughness,
            MapKind::Metallic,
        ];
        let base = render(&f, &f.base, &kinds, 1);
        let graph = decal(&f, image.clone(), &[]);
        let actual = render(&f, &graph, &kinds, 2);
        for kind in [MapKind::Height, MapKind::Roughness, MapKind::Metallic] {
            assert_eq!(
                actual.outputs[&kind].texture(),
                base.outputs[&kind].texture()
            );
        }
        let read = |m: &CompletedMaterial| gpu.read(m.outputs[&MapKind::Albedo].texture());
        let base_color = read(&base);
        for (i, pixel) in read(&actual).into_iter().enumerate() {
            if (24..72).contains(&(i % 96)) && (30..50).contains(&(i / 96)) {
                near(pixel, [1.0, 0.0, 0.0, 1.0]);
            } else {
                assert_eq!(pixel, base_color[i]);
            }
        }
        for (id, override_) in [
            (ParameterId::LayerVisible, ParameterValue::Bool(false)),
            (ParameterId::LayerOpacity, ParameterValue::Float(0.0)),
        ]
        .into_iter()
        .enumerate()
        {
            let hidden = decal(&f, image.clone(), &[override_]);
            assert_eq!(
                read(&render(&f, &hidden, &kinds, id as u64 + 3)),
                base_color
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn alpha_and_opacity_mix_in_linear_color() {
    with_gpu(|gpu| {
        let f = grey(gpu, 65, 65);
        let image = install_solid(&f, [180, 0, 0, 128]);
        let color = |graph: &Graph, id| {
            let material = render(&f, graph, &[MapKind::Albedo], id);
            gpu.read(material.outputs[&MapKind::Albedo].texture())[32 * 65 + 32]
        };
        let base = color(&f.base, 1);
        let expected = |alpha| {
            let over = [srgb(180), 0.0, 0.0, 1.0];
            std::array::from_fn(|c| base[c] * (1.0 - alpha) + over[c] * alpha)
        };
        for (id, opacity) in [(2, 1.0), (3, 0.5)] {
            let graph = decal(
                &f,
                image.clone(),
                &[(ParameterId::LayerOpacity, ParameterValue::Float(opacity))],
            );
            near(
                color(&graph, id),
                expected(f64::from(opacity) * 128.0 / 255.0),
            );
        }
        let two_texels = install(&f, Extent::new(2, 1).unwrap(), |x, _| {
            if x == 0 {
                [180, 0, 0, 255]
            } else {
                [0, 255, 0, 0]
            }
        });
        near(color(&decal(&f, two_texels, &[]), 4), expected(0.5));
        f.worker.join().unwrap();
    });
}

#[test]
fn wrap_and_rotation_transform_coverage() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let f = grey(gpu, 80, 80);
        let image = install_solid(&f, [255, 0, 0, 255]);
        let read = |g: &Graph, id| {
            let m = render(&f, g, &[MapKind::Albedo], id);
            gpu.read(m.outputs[&MapKind::Albedo].texture())
        };
        let base = read(&f.base, 1);
        let red = [1.0, 0.0, 0.0, 1.0];
        for (id, wrap) in [(2, true), (3, false)] {
            let graph = decal(
                &f,
                image.clone(),
                &[
                    (DecalCenterX, Float(0.95)),
                    (DecalWidth, Float(0.3)),
                    (DecalWrap, Bool(wrap)),
                ],
            );
            let pixels = read(&graph, id);
            assert_eq!(pixels[40 * 80 + 79], red);
            assert_eq!(pixels[40 * 80], if wrap { red } else { base[40 * 80] });
        }
        let rotated = decal(
            &f,
            image,
            &[(DecalRotation, Float(std::f32::consts::FRAC_PI_2))],
        );
        for (i, pixel) in read(&rotated, 4).into_iter().enumerate() {
            if (30..50).contains(&(i % 80)) && (20..60).contains(&(i / 80)) {
                assert_eq!(pixel, red);
            } else {
                assert_eq!(pixel, base[i]);
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn scalar_channels_share_the_mask_and_height_drives_normals() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::Float;
        let f = grey(gpu, 64, 64);
        let image = install_solid(&f, [255, 0, 0, 255]);
        let kinds = [
            MapKind::Height,
            MapKind::Normal,
            MapKind::Roughness,
            MapKind::Metallic,
        ];
        let base = render(&f, &f.base, &kinds, 1);
        let scalars = [
            (DecalHeightValue, Float(0.8)),
            (DecalRoughnessValue, Float(0.75)),
            (DecalMetallicValue, Float(0.4)),
        ];
        let graph = decal(&f, image.clone(), &scalars);
        let actual = render(&f, &graph, &kinds, 2);
        let read = |m: &CompletedMaterial, kind| gpu.read(m.outputs[&kind].texture());
        for (kind, value) in [
            (MapKind::Height, 0.8),
            (MapKind::Roughness, 0.75),
            (MapKind::Metallic, 0.4),
        ] {
            let before = read(&base, kind);
            for (i, pixel) in read(&actual, kind).into_iter().enumerate() {
                if (16..48).contains(&(i % 64)) && (24..40).contains(&(i / 64)) {
                    assert!((pixel[0] - value).abs() < 0.001, "{kind:?}: {pixel:?}");
                } else {
                    assert_eq!(pixel, before[i]);
                }
            }
        }
        assert_ne!(read(&actual, MapKind::Normal), read(&base, MapKind::Normal));
        let additive = decal(
            &f,
            image,
            &[
                (DecalHeightValue, Float(0.8)),
                (
                    LayerBlend,
                    ParameterValue::LayerBlend(texelith_core::LayerBlend::Add),
                ),
            ],
        );
        let added = render(&f, &additive, &[MapKind::Height], 3);
        assert!((read(&added, MapKind::Height)[32 * 64 + 32][0] - 1.05).abs() < 0.001);
        f.worker.join().unwrap();
    });
}

#[test]
fn white_multiply_preserves_albedo() {
    with_gpu(|gpu| {
        let f = grey(gpu, 64, 64);
        let image = install_solid(&f, [255, 255, 255, 128]);
        let graph = decal(
            &f,
            image,
            &[(
                ParameterId::LayerBlend,
                ParameterValue::LayerBlend(LayerBlend::Multiply),
            )],
        );
        let read = |g: &Graph, id| {
            let m = render(&f, g, &[MapKind::Albedo], id);
            gpu.read(m.outputs[&MapKind::Albedo].texture())
        };
        assert_eq!(read(&f.base, 1), read(&graph, 2));
        f.worker.join().unwrap();
    });
}

#[test]
fn proxy_and_full_agree_after_footprint_filtering() {
    with_gpu(|gpu| {
        let f = grey(gpu, 2048, 64);
        let image = install(&f, Extent::new(2048, 32).unwrap(), |x, _| {
            [if x % 2 == 0 { 64 } else { 192 }, 0, 0, 255]
        });
        let graph = decal(
            &f,
            image,
            &[(ParameterId::DecalWidth, ParameterValue::Float(0.25))],
        );
        let kinds = [MapKind::Albedo];
        let full = render(&f, &graph, &kinds, 1);
        let proxy = f.evaluate(f.request(&graph, &kinds, 2, Quality::Proxy));
        assert_eq!(proxy.extent, Extent::new(1024, 32).unwrap());
        let read = |m: &CompletedMaterial| {
            let texture = m.outputs[&MapKind::Albedo].texture();
            assert_eq!(
                (texture.width(), texture.height()),
                (m.extent.width, m.extent.height)
            );
            gpu.read(texture)
        };
        let full = read(&full);
        let proxy = read(&proxy);
        near(
            proxy[16 * 1024 + 512],
            [(srgb(64) + srgb(192)) / 2.0, 0.0, 0.0, 1.0],
        );
        for (i, pixel) in proxy.into_iter().enumerate() {
            let first = 2 * (i % 1024) + 4096 * (i / 1024);
            let averaged = std::array::from_fn(|c| {
                [first, first + 1, first + 2048, first + 2049]
                    .into_iter()
                    .map(|j| full[j][c])
                    .sum::<f64>()
                    / 4.0
            });
            near(pixel, averaged);
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn export_captures_the_image_and_contains_the_decal() {
    with_gpu(|gpu| {
        let f = grey(gpu, 64, 64);
        let image = install_solid(&f, [255, 0, 0, 255]);
        let graph = decal(&f, image.clone(), &[]);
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
        assert!(capture.sources.contains(&image));
        f.worker
            .request_export(ExportRequest::new(JobId(219), capture, plan).unwrap())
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
        assert_eq!(pixels.len(), 64 * 64);
        for (i, &pixel) in pixels.iter().enumerate() {
            let expected = if (16..48).contains(&(i % 64)) && (24..40).contains(&(i / 64)) {
                [255, 0, 0]
            } else {
                [(255.0 * srgb(128)).round() as u8; 3]
            };
            assert_eq!(pixel, expected);
        }
        f.worker.acknowledge_export(plane, Ok(())).unwrap();
        f.worker.join().unwrap();
    });
}
