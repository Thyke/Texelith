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

#[test]
fn rectangular_trim_clips_coverage_and_bevels_height_at_the_strip_boundary() {
    with_gpu(|gpu| {
        let extent = Extent::new(1024, 256).unwrap();
        let mut session = Session::new();
        session
            .dispatch(CommandRequest::NewMix { base: None, extent })
            .unwrap();
        let mut layout = TrimLayout::weighted(extent, &[1, 1]).unwrap();
        let edge = StripEdge {
            profile: TrimProfile::Bevel,
            width: 8,
            depth: 0.25,
        };
        layout.set_edge(0, edge).unwrap();
        session
            .dispatch(CommandRequest::InsertGroup {
                token: ImportToken(1),
                group: Box::new(layout.group("Trim".into(), |i| format!("Strip {i}"), None)),
                assets: Vec::new(),
                files: Default::default(),
                above: None,
            })
            .unwrap();
        let nodes: Vec<_> = TrimLayout::authored(&session.layer_document().unwrap().layers)
            .map(|(id, _, _)| id.node())
            .collect();
        for (&node, albedo) in nodes.iter().zip([[1., 0., 0.], [0., 1., 0.]]) {
            session
                .fill_trim_strip(
                    node,
                    SolidValues {
                        albedo,
                        height: 0.5,
                        ..Default::default()
                    }
                    .into(),
                )
                .unwrap();
        }
        let graph = session.snapshot().unwrap().graph;
        let f = Fixture {
            base: graph.clone(),
            extent,
            worker: GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default())
                .unwrap(),
        };
        let material = full(
            &f,
            &graph,
            &[MapKind::Albedo, MapKind::Height, MapKind::Normal],
            1,
        );
        let colour = read(gpu, &material, MapKind::Albedo);
        let height = read(gpu, &material, MapKind::Height);
        assert_eq!(colour.len(), 1024 * 256);
        let pixel = |x: usize, y: usize| y * 1024 + x;
        for x in [0, 511, 1023] {
            near(colour[pixel(x, 127)], [1., 0., 0., 1.]);
            near(colour[pixel(x, 128)], GREEN);
            near(height[pixel(x, 119)], [0.5, 0., 0., 1.]);
            near(
                height[pixel(x, 127)],
                [f64::from(0.5 + edge.height_delta(0.5)), 0., 0., 1.],
            );
            near(height[pixel(x, 128)], height[pixel(x, 127)]);
        }
    });
}

#[test]
fn solid_mix_evaluates_all_six_maps_without_uploads() {
    with_gpu(|gpu| {
        let values = SolidValues {
            albedo: [0.125, 0.25, 0.75],
            height: 0.625,
            roughness: 0.375,
            metallic: 0.875,
        };
        let mut session = Session::new();
        session
            .dispatch(CommandRequest::NewMix {
                base: Some(values),
                extent: Extent::square(1024),
            })
            .unwrap();
        let graph = session.snapshot().unwrap().graph;
        let f = Fixture {
            base: graph.clone(),
            extent: Extent::new(1024, 1024).unwrap(),
            worker: GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default())
                .unwrap(),
        };
        let expected = [
            (MapKind::Albedo, [0.125, 0.25, 0.75, 1.]),
            (MapKind::Height, [0.625, 0., 0., 1.]),
            (MapKind::Roughness, [0.375, 0., 0., 1.]),
            (MapKind::Metallic, [0.875, 0., 0., 1.]),
            (MapKind::Normal, [0., 0., 1., 1.]),
            (MapKind::Ao, [1., 0., 0., 1.]),
        ];
        let material = full(&f, &graph, &expected.map(|(kind, _)| kind), 1);
        for (kind, value) in expected {
            for pixel in read(gpu, &material, kind) {
                near(pixel, value);
            }
        }
    });
}

#[test]
fn empty_mix_base_ignores_height_blend_opacity_and_masks() {
    with_gpu(|gpu| {
        let mut session = Session::new();
        session
            .dispatch(CommandRequest::NewMix {
                base: None,
                extent: Extent::square(1024),
            })
            .unwrap();
        let values = SolidValues {
            albedo: [0.125, 0.25, 0.75],
            height: 0.125,
            ..Default::default()
        };
        session
            .dispatch(CommandRequest::AddMaterialSolid { values })
            .unwrap();
        let base = session.view_state().selected_layer.unwrap();
        session
            .dispatch(CommandRequest::AddMask { node: base })
            .unwrap();
        session
            .dispatch(CommandRequest::SetMaskSource {
                node: base,
                source: MaskSource::Noise,
            })
            .unwrap();
        set(
            &mut session,
            base,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.0),
        );
        set(
            &mut session,
            base,
            ParameterId::HeightScale,
            ParameterValue::Float(0.0),
        );
        let graph = session.snapshot().unwrap().graph;
        let fixture = Fixture {
            base: graph.clone(),
            extent: Extent::new(1024, 1024).unwrap(),
            worker: GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default())
                .unwrap(),
        };
        let material = full(&fixture, &graph, &[MapKind::Albedo, MapKind::Height], 1);
        for pixel in read(gpu, &material, MapKind::Albedo) {
            near(pixel, [0.125, 0.25, 0.75, 1.]);
        }
        for pixel in read(gpu, &material, MapKind::Height) {
            near(pixel, [0.125, 0., 0., 1.]);
        }
    });
}

fn ramp(gpu: &Gpu, width: u32, height: u32) -> Fixture {
    Fixture::with_height_field(
        gpu,
        Extent::new(width, height).unwrap(),
        |_| [128, 128, 128, 255],
        |i| (i % width as usize) as f32 / (width - 1) as f32,
    )
}

#[test]
fn flatten_group_and_all_preserve_1k_composite_and_undo() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 1024, 1024);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.12, 0.23, 0.31],
                height: 0.72,
                ..Default::default()
            },
        })
        .unwrap();
        let child = s.view_state().selected_layer.unwrap();
        s.dispatch(CommandRequest::GroupLayers { nodes: vec![child] })
            .unwrap();
        let group = s.layer_document().unwrap().layers.layers[0].id.node();
        s.dispatch(CommandRequest::SelectLayer { node: Some(group) })
            .unwrap();
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.27, 0.15, 0.19],
                height: 0.3,
                ..Default::default()
            },
        })
        .unwrap();
        let above = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            above,
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        );
        s.dispatch(CommandRequest::SetClip {
            node: above,
            clip: true,
        })
        .unwrap();
        let channels = [MapKind::Albedo, MapKind::Height];
        let mut id = 1;
        // A Multiply layer flattens to its live composite like a Normal one (B-2).
        let (normal, multiply) = (LayerBlend::Normal, LayerBlend::Multiply);
        for (blend, target) in [
            (normal, Some(group)),
            (normal, None),
            (multiply, Some(group)),
            (multiply, None),
        ] {
            let layers = &s.layer_document().unwrap().layers;
            if layers.layer(LayerId(above.0)).unwrap().blend != blend {
                set(
                    &mut s,
                    above,
                    ParameterId::LayerBlend,
                    ParameterValue::LayerBlend(blend),
                );
            }
            let doc = s.layer_document().unwrap().clone();
            let graph = s.snapshot().unwrap().graph;
            id += 1;
            let baseline = full(&f, &graph, &channels, id);
            let expected = channels.map(|k| read(gpu, &baseline, k));
            drop(baseline);
            id += 1;
            let node = target.unwrap_or(above);
            let mut request = f.request(&graph, &channels, id, Quality::Full);
            for (map, port) in [
                (MapKind::Albedo, OutputPort::Albedo),
                (MapKind::Height, OutputPort::Height),
                (MapKind::Mask, OutputPort::BlendMask),
            ] {
                request.outputs.insert(map, OutputRef { node, port });
            }
            let result = f.evaluate(request);
            let upload = |pixels: TypedSourcePixels| {
                let descriptor = pixels.descriptor(f.extent).unwrap();
                f.worker
                    .install_typed_source(TypedSourceUpload {
                        descriptor: descriptor.clone(),
                        pixels,
                    })
                    .unwrap();
                assert!(matches!(
                    wait(|| f.worker.try_event()),
                    WorkerEvent::SourceReady { .. }
                ));
                descriptor
            };
            let srgb = |v: f64| {
                let v = if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                (v * 255.).round() as u8
            };
            let rgb = read(gpu, &result, MapKind::Albedo)
                .into_iter()
                .flat_map(|[r, g, b, _]| [srgb(r), srgb(g), srgb(b), 255])
                .collect::<Vec<_>>();
            let scalar = |k| {
                upload(TypedSourcePixels::HeightF32(
                    read(gpu, &result, k)
                        .into_iter()
                        .map(|p| p[0] as f32)
                        .collect::<Vec<_>>()
                        .into(),
                ))
            };
            let maps = SurfaceMaps {
                albedo: Some(upload(TypedSourcePixels::Rgba8 {
                    pixels: rgb.into(),
                    interpretation: InputInterpretation::SrgbPhoto,
                })),
                height: Some(scalar(MapKind::Height)),
                coverage: target.map(|_| scalar(MapKind::Mask)),
                ..Default::default()
            };
            let token = ImportToken(id);
            s.dispatch(CommandRequest::AddMaterialSet {
                token,
                files: Box::new(
                    maps.try_map(|_, _| Ok::<_, ()>(OpaqueLocator("baked".into())))
                        .unwrap(),
                ),
            })
            .unwrap();
            let revision = s.document_revision();
            let count = s.history().undo_entries;
            s.install_flattened_surface(token, revision, target, maps)
                .unwrap();
            assert_eq!(s.history().undo_entries, count + 1);
            id += 1;
            let actual = full(&f, &s.snapshot().unwrap().graph, &channels, id);
            for (i, k) in channels.into_iter().enumerate() {
                let tolerance = if k == MapKind::Height {
                    0.001
                } else {
                    1. / 255.
                };
                for (a, b) in read(gpu, &actual, k).iter().zip(&expected[i]) {
                    assert!(
                        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= tolerance),
                        "{k:?}: {a:?} {b:?}"
                    );
                }
            }
            s.dispatch(CommandRequest::Undo).unwrap();
            assert_eq!(s.layer_document(), Some(&doc));
        }
        f.worker.join().unwrap();
    });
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
fn imported_six_maps_share_coverage_and_resample_across_tile_boundary() {
    with_gpu(|gpu| {
        let f = Fixture::with_sources(
            gpu,
            Extent::new(64, 64).unwrap(),
            |_| [128, 128, 128, 255],
            0.5,
        );
        let upload = |pixels: TypedSourcePixels| {
            let descriptor = pixels.descriptor(Extent::new(2, 1).unwrap()).unwrap();
            f.worker
                .install_typed_source(TypedSourceUpload {
                    pixels,
                    descriptor: descriptor.clone(),
                })
                .unwrap();
            assert!(matches!(
                wait(|| f.worker.try_event()),
                WorkerEvent::SourceReady { .. }
            ));
            descriptor
        };
        let scalar = |v: [f32; 2]| upload(TypedSourcePixels::HeightF32(Vec::from(v).into()));
        let convention = NormalConvention::DirectX;
        let files = SurfaceMaps {
            albedo: Some("a"),
            height: Some("h"),
            roughness: Some("r"),
            metallic: Some("m"),
            normal: Some(("n", convention)),
            ao: Some("ao"),
            opacity: None,
            region: None,
            coverage: None,
            provenance: None,
        };
        let maps = SurfaceMaps {
            albedo: Some(install(&f, 2, 1, |_, _| [0, 255, 0, 255])),
            height: Some(scalar([0.8; 2])),
            roughness: Some(scalar([0.25; 2])),
            metallic: Some(scalar([0.75; 2])),
            normal: Some((
                upload(TypedSourcePixels::NormalRgb8 {
                    pixels: vec![128, 204, 230, 128, 204, 230].into(),
                    convention,
                }),
                convention,
            )),
            ao: Some(scalar([0.2, 0.8])),
            opacity: None,
            region: None,
            coverage: None,
            provenance: None,
        };
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let token = ImportToken(1);
        s.dispatch(CommandRequest::AddMaterialSet {
            token,
            files: Box::new(
                files
                    .try_map(|_, v| Ok::<_, ()>(OpaqueLocator((*v).into())))
                    .unwrap(),
            ),
        })
        .unwrap();
        s.complete_material_set_import(token, maps).unwrap();
        let node = s.view_state().selected_layer.unwrap();
        s.dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::LayerOpacity,
            },
            value: ParameterValue::Float(0.5),
            gesture: None,
        })
        .unwrap();
        let graph = s.snapshot().unwrap().graph;
        let kinds = [
            MapKind::Albedo,
            MapKind::Height,
            MapKind::Roughness,
            MapKind::Metallic,
            MapKind::Ao,
            MapKind::Normal,
        ];
        let base = full(&f, &f.base, &kinds, 1);
        let result = full(&f, &graph, &kinds, 2);
        for (kind, target) in [
            (MapKind::Albedo, GREEN),
            (MapKind::Height, [0.8, 0.0, 0.0, 1.0]),
            (MapKind::Roughness, [0.25, 0.0, 0.0, 1.0]),
            (MapKind::Metallic, [0.75, 0.0, 0.0, 1.0]),
        ] {
            let expected = mix(read(gpu, &base, kind)[0], target, 0.5);
            for pixel in read(gpu, &result, kind) {
                near(pixel, expected);
            }
        }
        for (i, pixel) in read(gpu, &result, MapKind::Ao).into_iter().enumerate() {
            let x = (i % 64) as f64;
            let u = ((x + 0.5) / 32.0 - 0.5).rem_euclid(2.0);
            let ao = 0.2 + 0.6 * u.min(2.0 - u);
            assert!((pixel[0] - (1.0 + ao) * 0.5).abs() < 1e-5);
        }
        let mut n = [1.0_f64, -153.0, 205.0];
        let length = |n: [f64; 3]| n.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        n = n.map(|v| v / length(n));
        n[2] += 1.0;
        n = n.map(|v| v / length(n));
        if graph
            .output_normal_convention(graph.material_outputs().unwrap()[&MapKind::Normal])
            .unwrap()
            == Some(NormalConvention::DirectX)
        {
            n[1] = -n[1];
        }
        for pixel in read(gpu, &result, MapKind::Normal) {
            near(pixel, [n[0], n[1], n[2], 1.0]);
        }

        let mut channels = LayerChannels {
            normal_strength: 0.,
            ao_strength: 0.5,
            ..Default::default()
        };
        channels.enabled[1] = false;
        set(
            &mut s,
            node,
            ParameterId::LayerChannels,
            ParameterValue::LayerChannels(channels),
        );
        let neutral_graph = s.snapshot().unwrap().graph;
        let final_normal = neutral_graph.material_outputs().unwrap()[&MapKind::Normal].node;
        assert!(
            !neutral_graph
                .material_node(final_normal)
                .unwrap()
                .inputs
                .iter()
                .any(|e| e.port == InputPort::DetailNormal)
        );
        let neutral = full(&f, &neutral_graph, &[MapKind::Normal, MapKind::Ao], 3);
        for (actual, original) in
            read(gpu, &neutral, MapKind::Ao)
                .into_iter()
                .zip(read(gpu, &result, MapKind::Ao))
        {
            near(actual, mix([1., 0., 0., 1.], original, 0.5));
        }
        assert_eq!(
            read(gpu, &neutral, MapKind::Normal),
            read(gpu, &base, MapKind::Normal)
        );
        s.dispatch(CommandRequest::Undo).unwrap();

        // These are the stack's detail channels, before final height-derived
        // normal composition and AO multiplication.
        let details = |graph: &Graph, node, id| {
            let mut request = f.request(graph, &[MapKind::Normal, MapKind::Ao], id, Quality::Full);
            for output in request.outputs.values_mut() {
                output.node = node;
            }
            f.evaluate(request)
        };
        let child = details(&graph, node, 4);
        s.dispatch(CommandRequest::GroupLayers { nodes: vec![node] })
            .unwrap();
        let group = layer_stack(&s.snapshot().unwrap().graph)[0];
        set(
            &mut s,
            group,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        let grouped = details(&s.snapshot().unwrap().graph, group, 5);
        for (map, neutral) in [
            (MapKind::Normal, [0., 0., 1., 1.]),
            (MapKind::Ao, [1., 0., 0., 1.]),
        ] {
            let upper = read(gpu, &child, map);
            for (i, p) in read(gpu, &grouped, map).into_iter().enumerate() {
                near(p, mix(neutral, upper[i], 0.5));
            }
        }
        let keys = |graph: &Graph| {
            MaterialPlan::new(
                &f.request(graph, &kinds, 5, Quality::Full),
                u64::MAX,
                Default::default(),
            )
            .unwrap()
            .output_keys()
            .clone()
        };
        let visible_keys = keys(&s.snapshot().unwrap().graph);
        set(
            &mut s,
            group,
            ParameterId::LayerVisible,
            ParameterValue::Bool(false),
        );
        assert_eq!(keys(&s.snapshot().unwrap().graph), keys(&f.base));
        s.dispatch(CommandRequest::Undo).unwrap();
        assert_eq!(keys(&s.snapshot().unwrap().graph), visible_keys);
        f.worker.join().unwrap();
    });
}

fn set(s: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    s.dispatch(CommandRequest::SetParameter {
        address: ParameterAddress { node, parameter },
        value,
        gesture: None,
    })
    .unwrap();
}

fn coverage_pixels(f: &Fixture, gpu: &Gpu, graph: &Graph, node: NodeId, id: u64) -> Vec<[f64; 4]> {
    let mut r = f.request(graph, &ALBEDO, id, Quality::Full);
    r.outputs.clear();
    r.outputs.insert(
        MapKind::Mask,
        OutputRef {
            node,
            port: OutputPort::BlendMask,
        },
    );
    read(gpu, &f.evaluate(r), MapKind::Mask)
}

#[test]
fn atlas_region_opacity_footprint_and_height_weight() {
    with_gpu(|gpu| {
        let f = Fixture::with_sources(gpu, Extent::new(32, 32).unwrap(), |_| [0, 0, 0, 255], 0.5);
        // Select one native texel column from a sheet four times wider than the canvas.
        let sheet = install(&f, 128, 32, |x, _| {
            if x != 71 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 128]
            }
        });
        let maps = SurfaceMaps {
            albedo: Some(sheet.clone()),
            opacity: Some(sheet),
            region: Some([71. / 128., 0., 72. / 128., 1.]),
            ..Default::default()
        };
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let token = ImportToken(1);
        s.dispatch(CommandRequest::AddMaterialSet {
            token,
            files: Box::new(
                maps.try_map(|p, _| Ok::<_, ()>(OpaqueLocator(format!("{p:?}"))))
                    .unwrap(),
            ),
        })
        .unwrap();
        s.complete_material_set_import(token, maps).unwrap();
        let node = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            node,
            ParameterId::LayerPlacement,
            ParameterValue::Placement(Placement {
                mode: PlacementMode::Freeform,
                scale: [2.; 2],
                offset: [-0.5; 2],
                rotation: 0.,
                ..Default::default()
            }),
        );
        for (id, blend) in [(1, false), (3, true)] {
            set(
                &mut s,
                node,
                ParameterId::HeightBlend,
                ParameterValue::Bool(blend),
            );
            let graph = s.snapshot().unwrap().graph;
            let mask = coverage_pixels(&f, gpu, &graph, node, id);
            let color = read(gpu, &full(&f, &graph, &ALBEDO, id + 1), MapKind::Albedo);
            for y in 0..32 {
                for x in 0..32 {
                    let inside = (8..24).contains(&x) && (8..24).contains(&y);
                    let weight = if inside {
                        (128. / 255.) * if blend { 0.5 } else { 1. }
                    } else {
                        0.
                    };
                    near(mask[y * 32 + x], [weight, 0., 0., 1.]);
                    near(color[y * 32 + x], [0., weight, 0., 1.]);
                }
            }
        }
    });
}

#[test]
fn placement_repeats_rotates_and_limits_coverage() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 32, 32);
        let albedo = install(&f, 32, 32, |x, y| [(x * 8) as u8, (y * 8) as u8, 0, 255]);
        for (index, convention) in [NormalConvention::OpenGl, NormalConvention::DirectX]
            .into_iter()
            .enumerate()
        {
            let first = index as u64 * 10 + 1;
            let pixels = TypedSourcePixels::NormalRgb8 {
                pixels: vec![170, 204, 230].into(),
                convention,
            };
            let normal = pixels.descriptor(Extent::new(1, 1).unwrap()).unwrap();
            f.worker
                .install_typed_source(TypedSourceUpload {
                    descriptor: normal.clone(),
                    pixels,
                })
                .unwrap();
            assert!(matches!(
                wait(|| f.worker.try_event()),
                WorkerEvent::SourceReady { .. }
            ));
            let maps = SurfaceMaps {
                albedo: Some(albedo.clone()),
                normal: Some((normal, convention)),
                ..Default::default()
            };
            let mut s = Session::from_snapshot(EvaluationSnapshot {
                generation: 1,
                graph: f.base.clone(),
            });
            let token = ImportToken(1);
            s.dispatch(CommandRequest::AddMaterialSet {
                token,
                files: Box::new(
                    maps.try_map(|p, _| Ok::<_, ()>(OpaqueLocator(format!("{p:?}.png"))))
                        .unwrap(),
                ),
            })
            .unwrap();
            s.complete_material_set_import(token, maps).unwrap();
            let node = s.view_state().selected_layer.unwrap();
            set(
                &mut s,
                node,
                ParameterId::HeightBlend,
                ParameterValue::Bool(false),
            );
            let evaluate = |s: &Session, id| {
                let graph = s.snapshot().unwrap().graph;
                let mut r = f.request(
                    &graph,
                    &[MapKind::Albedo, MapKind::Normal],
                    id,
                    Quality::Full,
                );
                r.outputs.get_mut(&MapKind::Normal).unwrap().node = node;
                f.evaluate(r)
            };
            let original = evaluate(&s, first);
            let colors = read(gpu, &original, MapKind::Albedo);
            let normals = read(gpu, &original, MapKind::Normal);
            let place = |s: &mut Session, p| {
                set(
                    s,
                    node,
                    ParameterId::LayerPlacement,
                    ParameterValue::Placement(p),
                )
            };
            place(
                &mut s,
                Placement {
                    scale: [2.; 2],
                    ..Default::default()
                },
            );
            let repeated = read(gpu, &evaluate(&s, first + 1), MapKind::Albedo);
            place(
                &mut s,
                Placement {
                    rotation: 90.,
                    ..Default::default()
                },
            );
            let rotated = evaluate(&s, first + 2);
            let turned = read(gpu, &rotated, MapKind::Albedo);
            let turned_normals = read(gpu, &rotated, MapKind::Normal);
            place(
                &mut s,
                Placement {
                    mode: PlacementMode::Freeform,
                    scale: [2.; 2],
                    offset: [-0.5; 2],
                    ..Default::default()
                },
            );
            let mask = coverage_pixels(&f, gpu, &s.snapshot().unwrap().graph, node, first + 3);
            for y in 0..32 {
                for x in 0..32 {
                    let i = y * 32 + x;
                    let p = (y * 2 % 32) * 32 + x * 2 % 32;
                    near(
                        repeated[i],
                        mix(
                            mix(colors[p], colors[p + 1], 0.5),
                            mix(colors[p + 32], colors[p + 33], 0.5),
                            0.5,
                        ),
                    );
                    near(turned[i], colors[x * 32 + 31 - y]);
                    let n = normals[x * 32 + 31 - y];
                    near(turned_normals[i], [-n[1], n[0], n[2], 1.]);
                    assert_eq!(
                        mask[i][0],
                        if (8..24).contains(&x) && (8..24).contains(&y) {
                            1.
                        } else {
                            0.
                        }
                    );
                }
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn group_mix_mask_clip_and_hidden_passthrough() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 32, 32);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let solid = |s: &mut Session, values| {
            s.dispatch(CommandRequest::AddMaterialSolid { values })
                .unwrap();
            s.view_state().selected_layer.unwrap()
        };
        let base = solid(
            &mut s,
            SolidValues {
                height: 0.5,
                ..Default::default()
            },
        );
        set(
            &mut s,
            base,
            ParameterId::HeightSoftness,
            ParameterValue::Float(0.0),
        );
        let entering = s.snapshot().unwrap().graph;
        let first = solid(
            &mut s,
            SolidValues {
                albedo: [1., 0., 0.],
                height: 0.2,
                metallic: 0.6,
                roughness: 0.1,
            },
        );
        let second = solid(
            &mut s,
            SolidValues {
                albedo: [0., 1., 0.],
                height: 0.8,
                metallic: 0.2,
                roughness: 0.8,
            },
        );
        for node in [first, second] {
            set(
                &mut s,
                node,
                ParameterId::HeightBlend,
                ParameterValue::Bool(false),
            );
        }
        set(
            &mut s,
            second,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        let children = s.snapshot().unwrap().graph;
        s.dispatch(CommandRequest::GroupLayers {
            nodes: vec![first, second],
        })
        .unwrap();
        let group = *layer_stack(&s.snapshot().unwrap().graph).last().unwrap();
        set(
            &mut s,
            group,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        let verify = |s: &Session, id, expected: &dyn Fn(usize) -> f64| {
            let maps = [
                MapKind::Albedo,
                MapKind::Height,
                MapKind::Roughness,
                MapKind::Metallic,
            ];
            let before = full(&f, &entering, &maps, id);
            let after = full(&f, &children, &maps, id + 1);
            let graph = s.snapshot().unwrap().graph;
            let result = full(&f, &graph, &maps, id + 2);
            for map in maps {
                let a = read(gpu, &before, map);
                let b = read(gpu, &after, map);
                for (i, pixel) in read(gpu, &result, map).into_iter().enumerate() {
                    near(pixel, mix(a[i], b[i], expected(i)));
                }
            }
            for (i, p) in coverage_pixels(&f, gpu, &graph, group, id + 3)
                .into_iter()
                .enumerate()
            {
                assert!((p[0] - expected(i)).abs() < 1e-5);
            }
        };
        verify(&s, 1, &|_| 0.5);
        s.dispatch(CommandRequest::EditMaskItem {
            node: group,
            edit: MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: MaskItemKind::Component {
                    source: MaskComponent::Height,
                    op: MaskOp::Normal,
                    opacity: 1.0,
                },
            },
        })
        .unwrap();
        let entering_height = read(
            gpu,
            &full(&f, &entering, &[MapKind::Height], 5),
            MapKind::Height,
        );
        verify(&s, 6, &|i| 0.5 * entering_height[i][0]);
        s.dispatch(CommandRequest::SetClip {
            node: group,
            clip: true,
        })
        .unwrap();
        verify(&s, 10, &|i| if i % 32 < 16 { 0.25 } else { 0.0 });
        set(
            &mut s,
            group,
            ParameterId::LayerVisible,
            ParameterValue::Bool(false),
        );
        verify(&s, 14, &|_| 0.0);
        f.worker.join().unwrap();
    });
}

#[test]
fn clipped_decals_share_the_material_base() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 32, 32);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                height: 0.5,
                ..Default::default()
            },
        })
        .unwrap();
        let base = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            base,
            ParameterId::HeightSoftness,
            ParameterValue::Float(0.0),
        );
        let src = install(&f, 1, 1, |_, _| [255, 0, 0, 255]);
        let below = full(&f, &s.snapshot().unwrap().graph, &ALBEDO, 1);
        let before = read(gpu, &below, MapKind::Albedo);
        for id in 2..=3 {
            let token = ImportToken(id);
            s.dispatch(CommandRequest::AddDecalLayer {
                token,
                source: OpaqueLocator("decal".into()),
            })
            .unwrap();
            s.complete_decal_import(token, src.clone()).unwrap();
            let decal = s.view_state().selected_layer.unwrap();
            for p in [ParameterId::DecalWidth, ParameterId::DecalHeight] {
                set(&mut s, decal, p, ParameterValue::Float(1.0));
            }
            set(
                &mut s,
                decal,
                ParameterId::LayerOpacity,
                ParameterValue::Float(0.5),
            );
            s.dispatch(CommandRequest::SetClip {
                node: decal,
                clip: true,
            })
            .unwrap();
            let graph = s.snapshot().unwrap().graph;
            for (i, p) in coverage_pixels(&f, gpu, &graph, decal, 2 * id)
                .into_iter()
                .enumerate()
            {
                assert_eq!(p[0], if i % 32 < 16 { 0.5 } else { 0.0 });
            }
        }
        let result = full(&f, &s.snapshot().unwrap().graph, &ALBEDO, 7);
        for (i, p) in read(gpu, &result, MapKind::Albedo).into_iter().enumerate() {
            near(
                p,
                mix(
                    before[i],
                    [1., 0., 0., 1.],
                    if i % 32 < 16 { 0.75 } else { 0.0 },
                ),
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn group_coverage_clips_material_and_paint_without_chaining_their_weights() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 32, 32);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let mut children = Vec::new();
        for alpha in [0.25, 0.5] {
            s.dispatch(CommandRequest::AddMaterialSolid {
                values: Default::default(),
            })
            .unwrap();
            let node = s.view_state().selected_layer.unwrap();
            set(
                &mut s,
                node,
                ParameterId::HeightBlend,
                ParameterValue::Bool(false),
            );
            set(
                &mut s,
                node,
                ParameterId::LayerOpacity,
                ParameterValue::Float(alpha),
            );
            children.push(node);
        }
        s.dispatch(CommandRequest::GroupLayers { nodes: children })
            .unwrap();
        let group = layer_stack(&s.snapshot().unwrap().graph)[0];
        set(
            &mut s,
            group,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        s.dispatch(CommandRequest::SelectLayer { node: Some(group) })
            .unwrap();
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0., 1., 0.],
                ..Default::default()
            },
        })
        .unwrap();
        let material = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            material,
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        );
        s.dispatch(CommandRequest::SetClip {
            node: material,
            clip: true,
        })
        .unwrap();
        let graph = s.snapshot().unwrap().graph;
        assert!(
            coverage_pixels(&f, gpu, &graph, material, 1)
                .iter()
                .all(|p| p[0] == 0.25)
        );
        let under = read(gpu, &full(&f, &graph, &ALBEDO, 2), MapKind::Albedo);
        s.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
        let paint = s.view_state().selected_layer.unwrap();
        let mut stroke = fixture::color(1, [0.5, 0.5], [1., 0., 0.]);
        stroke.stroke.points[0].pressure = 1.0;
        stroke.stroke.brush.opacity = 0.5;
        s.dispatch(CommandRequest::BeginPaintStroke {
            node: paint,
            stroke_id: stroke.stroke.id,
            brush: stroke.stroke.brush,
            sample: stroke.stroke.points[0],
            paint: stroke.paint,
            erase: false,
            clone: None,
        })
        .unwrap();
        s.dispatch(CommandRequest::CommitStroke {
            stroke_id: stroke.stroke.id,
        })
        .unwrap();
        s.dispatch(CommandRequest::SetClip {
            node: paint,
            clip: true,
        })
        .unwrap();
        let graph = s.snapshot().unwrap().graph;
        let weights = coverage_pixels(&f, gpu, &graph, paint, 3);
        let result = full(&f, &graph, &ALBEDO, 4);
        assert_eq!(weights[16 * 32 + 16][0], 0.125);
        for (i, p) in read(gpu, &result, MapKind::Albedo).into_iter().enumerate() {
            near(p, mix(under[i], [1., 0., 0., 1.], weights[i][0]));
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn paint_coverage_uses_maximum_channel_alpha() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 32, 32);
        let mut a = fixture::color(1, [0.5, 0.5], [1., 0., 0.]);
        a.stroke.points[0].pressure = 1.0;
        a.stroke.brush.opacity = 0.5;
        let mut b = a.clone();
        b.stroke.id = StrokeId(2);
        b.paint = PaintValues {
            height: Some(1.0),
            ..Default::default()
        };
        let graph = f.layer(&[a, b], 0.75, true);
        let p = coverage_pixels(&f, gpu, &graph, layer_stack(&graph)[0], 1);
        assert_eq!(p[16 * 32 + 16][0], 0.375);
        assert_eq!(p[0][0], 0.0);
        f.worker.join().unwrap();
    });
}

#[test]
fn channel_controls_adjust_linear_values_while_height_only_drives_coverage() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 32, 32);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.8, 0.4, 0.2],
                height: 0.625,
                roughness: 0.25,
                metallic: 0.75,
            },
        })
        .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            node,
            ParameterId::HeightSoftness,
            ParameterValue::Float(0.),
        );
        let channels = LayerChannels {
            enabled: [true, false, true, true, true, true],
            albedo: AlbedoAdjustment {
                tint: [0.5, 0.5, 0.5],
                contrast: 0.5,
                brightness: 0.1,
                saturation: 0.5,
                hue: 120.,
            },
            height_contrast: 2.,
            roughness: [0.2, 0.8],
            invert_roughness: true,
            metallic: [0.1, 0.5],
            ..Default::default()
        };
        set(
            &mut s,
            node,
            ParameterId::LayerChannels,
            ParameterValue::LayerChannels(channels),
        );
        let graph = s.snapshot().unwrap().graph;
        let maps = [
            MapKind::Albedo,
            MapKind::Height,
            MapKind::Roughness,
            MapKind::Metallic,
        ];
        let lower = full(&f, &f.base, &maps, 1);
        let upper = full(&f, &graph, &maps, 2);
        let weights = coverage_pixels(&f, gpu, &graph, node, 3);
        let luma = 0.2126 * 0.55 + 0.7152 * 0.45 + 0.0722 * 0.40;
        // A positive third-turn sends R to G, G to B, and B to R.
        let rgb = [0.40, 0.55, 0.45].map(|v| (luma + v) * 0.5);
        for (kind, adjusted) in [
            (MapKind::Albedo, [rgb[0], rgb[1], rgb[2], 1.]),
            (MapKind::Roughness, [0.65, 0., 0., 1.]),
            (MapKind::Metallic, [0.4, 0., 0., 1.]),
        ] {
            let base = read(gpu, &lower, kind);
            for (i, pixel) in read(gpu, &upper, kind).into_iter().enumerate() {
                // Contrast doubles the distance from 0.5, giving an effective height of 0.75.
                let covered = i % 32 < 24;
                assert_eq!(weights[i][0], if covered { 1. } else { 0. });
                near(pixel, if covered { adjusted } else { base[i] });
            }
        }
        assert_eq!(
            read(gpu, &upper, MapKind::Height),
            read(gpu, &lower, MapKind::Height)
        );
        f.worker.join().unwrap();
    });
}

#[test]
fn procedural_liquid_fills_ramp_and_darkens_with_depth() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 65, 16);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let mut v = LiquidSurface {
            level: 0.5,
            colour: [0.75, 0.5, 1.],
            depth_darkening: 0.8,
            ..Default::default()
        };
        s.dispatch(CommandRequest::AddMaterialLiquid { values: v })
            .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        let maps = [
            MapKind::Height,
            MapKind::Albedo,
            MapKind::Roughness,
            MapKind::Metallic,
        ];
        let base = full(&f, &f.base, &maps, 1);
        let base_pixels = maps.map(|kind| read(gpu, &base, kind));
        for (pass, softness) in [0., 0.125].into_iter().enumerate() {
            v.edge_softness = softness;
            set(
                &mut s,
                node,
                ParameterId::LiquidSurface,
                ParameterValue::Liquid(v),
            );
            let graph = s.snapshot().unwrap().graph;
            let image = full(&f, &graph, &maps, 2 + 2 * pass as u64);
            let [height, albedo, roughness, metallic] = maps.map(|kind| read(gpu, &image, kind));
            let coverage = coverage_pixels(&f, gpu, &graph, node, 3 + 2 * pass as u64);
            for (i, sample) in coverage.iter().enumerate() {
                let h = base_pixels[0][i][0];
                let depth = (0.5 - h).max(0.);
                let w = if softness == 0. {
                    f64::from(h < 0.5)
                } else {
                    let t = (depth / f64::from(softness)).clamp(0., 1.);
                    t * t * (3. - 2. * t)
                };
                assert!((sample[0] - w).abs() < 1e-5);
                assert!((height[i][0] - (h + depth * w)).abs() < 1e-5);
                assert!(
                    (roughness[i][0] - (base_pixels[2][i][0] * (1. - w) + 0.03 * w)).abs() < 1e-5
                );
                assert!((metallic[i][0] - base_pixels[3][i][0] * (1. - w)).abs() < 1e-5);
                let below = base_pixels[1][i];
                let above = std::array::from_fn(|c| {
                    if c == 3 {
                        1.
                    } else {
                        below[c] * f64::from(v.colour[c]) * (1. - depth * 0.8)
                    }
                });
                near(albedo[i], mix(below, above, w));
            }
            assert!(albedo[0][0] < albedo[16][0]);
        }

        v.level = 0.25;
        set(
            &mut s,
            node,
            ParameterId::LiquidSurface,
            ParameterValue::Liquid(v),
        );
        set(
            &mut s,
            node,
            ParameterId::LayerChannels,
            ParameterValue::LayerChannels(LayerChannels {
                height_contrast: 0.,
                ..Default::default()
            }),
        );
        s.dispatch(CommandRequest::EditMaskItem {
            node,
            edit: MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: MaskItemKind::Component {
                    source: MaskComponent::Solid { value: 0.5 },
                    op: MaskOp::Normal,
                    opacity: 1.,
                },
            },
        })
        .unwrap();
        set(
            &mut s,
            node,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        })
        .unwrap();
        let clipped = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            clipped,
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        );
        s.dispatch(CommandRequest::SetClip {
            node: clipped,
            clip: true,
        })
        .unwrap();
        let graph = s.snapshot().unwrap().graph;
        let wet = coverage_pixels(&f, gpu, &graph, node, 8);
        assert_eq!(wet[0][0], 0.25);
        assert_eq!(wet[16][0], 0.25);
        assert_eq!(wet[64][0], 0.);
        assert_eq!(coverage_pixels(&f, gpu, &graph, clipped, 9), wet);
        f.worker.join().unwrap();
    });
}

#[test]
fn procedural_noise_interpolates_channels_at_periodic_uvs() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 64, 32);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let mut v = NoiseSurface {
            scale: 5,
            octaves: 4,
            seed: 901,
            colour_a: [0.25, 0.05, 0.8],
            colour_b: [0.75, 0.9, 0.2],
            height_amount: 1.,
            ..Default::default()
        };
        s.dispatch(CommandRequest::AddMaterialNoise { values: v })
            .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            node,
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        );
        // Put the first and last texel centers exactly one UV period apart.
        set(
            &mut s,
            node,
            ParameterId::LayerPlacement,
            ParameterValue::Placement(Placement {
                scale: [64. / 63., 1.],
                ..Default::default()
            }),
        );
        let maps = [
            MapKind::Height,
            MapKind::Albedo,
            MapKind::Roughness,
            MapKind::Metallic,
        ];
        for (i, kind) in [NoiseKind::Value, NoiseKind::Perlin, NoiseKind::Worley]
            .into_iter()
            .enumerate()
        {
            v.kind = kind;
            v.metallic_b = 0.8;
            set(
                &mut s,
                node,
                ParameterId::NoiseSurface,
                ParameterValue::Noise(v),
            );
            let image = full(&f, &s.snapshot().unwrap().graph, &maps, 1 + i as u64);
            let [height, albedo, roughness, metallic] = maps.map(|kind| read(gpu, &image, kind));
            assert!(height.iter().any(|p| (p[0] - height[0][0]).abs() > 0.05));
            for (y, row) in height.as_chunks::<64>().0.iter().enumerate() {
                assert!((row[0][0] - row[63][0]).abs() < 1e-5);
                for (x, p) in row.iter().enumerate() {
                    let j = y * 64 + x;
                    let n = p[0];
                    let a = v.colour_a.map(f64::from);
                    let b = v.colour_b.map(f64::from);
                    near(
                        albedo[j],
                        mix([a[0], a[1], a[2], 1.], [b[0], b[1], b[2], 1.], n),
                    );
                    assert!((roughness[j][0] - (0.4 + 0.4 * n)).abs() < 1e-5);
                    assert!((metallic[j][0] - 0.8 * n).abs() < 1e-5);
                }
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn solid_height_covers_only_lower_parts_of_ramp() {
    with_gpu(|gpu| {
        let f = ramp(gpu, 64, 64);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [0.0, 1.0, 0.0],
                height: 0.8,
                ..Default::default()
            },
        })
        .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        s.dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::HeightSoftness,
            },
            value: ParameterValue::Float(0.0),
            gesture: None,
        })
        .unwrap();
        let base = full(&f, &f.base, &ALBEDO, 1);
        let result = full(&f, &s.snapshot().unwrap().graph, &ALBEDO, 2);
        let before = read(gpu, &base, MapKind::Albedo);
        for (i, pixel) in read(gpu, &result, MapKind::Albedo).into_iter().enumerate() {
            near(
                pixel,
                if (i % 64) as f64 / 63.0 < 0.8 {
                    GREEN
                } else {
                    before[i]
                },
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn ao_only_surface_uses_uniform_defaults_and_hidden_first_writer_is_neutral() {
    with_gpu(|gpu| {
        let f = Fixture::new(gpu, Extent::new(32, 32).unwrap());
        let base = full(&f, &f.base, &[MapKind::Ao, MapKind::Normal], 1);
        let token = ImportToken(1);
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        s.dispatch(CommandRequest::AddMaterialSet {
            token,
            files: Box::new(SurfaceMaps {
                ao: Some(OpaqueLocator("ao.png".into())),
                ..Default::default()
            }),
        })
        .unwrap();
        let pixels = TypedSourcePixels::HeightF32(vec![0.35; 32 * 32].into());
        let descriptor = pixels.descriptor(f.extent).unwrap();
        f.worker
            .install_typed_source(TypedSourceUpload {
                pixels,
                descriptor: descriptor.clone(),
            })
            .unwrap();
        assert!(matches!(
            wait(|| f.worker.try_event()),
            WorkerEvent::SourceReady { .. }
        ));
        s.complete_material_set_import(
            token,
            SurfaceMaps {
                ao: Some(descriptor),
                ..Default::default()
            },
        )
        .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        let parameter = |parameter, value| CommandRequest::SetParameter {
            address: ParameterAddress { node, parameter },
            value,
            gesture: None,
        };
        s.dispatch(parameter(
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        ))
        .unwrap();
        let maps = [
            MapKind::Albedo,
            MapKind::Height,
            MapKind::Roughness,
            MapKind::Metallic,
            MapKind::Ao,
        ];
        let result = full(&f, &s.snapshot().unwrap().graph, &maps, 2);
        for (kind, expected) in maps.into_iter().zip([
            [0.5, 0.5, 0.5, 1.0],
            [0.5, 0.0, 0.0, 1.0],
            [0.5, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
            [0.35, 0.0, 0.0, 1.0],
        ]) {
            for pixel in read(gpu, &result, kind) {
                near(pixel, expected);
            }
        }
        s.dispatch(parameter(
            ParameterId::LayerVisible,
            ParameterValue::Bool(false),
        ))
        .unwrap();
        let hidden = full(
            &f,
            &s.snapshot().unwrap().graph,
            &[MapKind::Ao, MapKind::Normal],
            3,
        );
        for kind in [MapKind::Ao, MapKind::Normal] {
            assert_eq!(read(gpu, &base, kind), read(gpu, &hidden, kind));
        }
        f.worker.join().unwrap();
    });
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

/// The blend weight and effective layer height of the shader, in f64.
fn model_weight(
    base_h: f64,
    layer_h: f64,
    cover: bool,
    offset: f64,
    softness: f64,
    opacity: f64,
) -> (f64, f64) {
    let h_eff = if cover {
        layer_h - offset
    } else {
        layer_h + offset
    };
    let d = if cover {
        base_h - h_eff
    } else {
        h_eff - base_h
    };
    let s = (softness * 0.5).max(1e-4);
    let t = ((d + s) / (2.0 * s)).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t) * opacity, h_eff)
}

/// The preserve-details low-pass: a periodic, bilinear 9x9 binomial blur whose
/// taps span 1% of the larger tile side.
fn model_lowpass(heights: &[[f64; 4]], width: usize, height: usize, x: usize, y: usize) -> f64 {
    let step = 0.01 * width.max(height) as f64 * 0.25;
    let at = |x: i64, y: i64| {
        heights[y.rem_euclid(height as i64) as usize * width + x.rem_euclid(width as i64) as usize]
            [0]
    };
    let binomial = [1.0, 8.0, 28.0, 56.0, 70.0, 56.0, 28.0, 8.0, 1.0];
    let mut sum = 0.0;
    for (j, wy) in binomial.iter().enumerate() {
        for (i, wx) in binomial.iter().enumerate() {
            let qx = x as f64 + (i as f64 - 4.0) * step;
            let qy = y as f64 + (j as f64 - 4.0) * step;
            let (ix, iy) = (qx.floor(), qy.floor());
            let (fx, fy) = (qx - ix, qy - iy);
            let (ix, iy) = (ix as i64, iy as i64);
            let top = at(ix, iy) * (1.0 - fx) + at(ix + 1, iy) * fx;
            let bottom = at(ix, iy + 1) * (1.0 - fx) + at(ix + 1, iy + 1) * fx;
            sum += wx * wy * (top * (1.0 - fy) + bottom * fy);
        }
    }
    sum / 65536.0
}

fn layer_node(graph: &Graph) -> NodeId {
    graph
        .material_nodes()
        .iter()
        .find(|node| matches!(node.params, MaterialNodeParams::MaterialLayer { .. }))
        .unwrap()
        .id
}

#[test]
fn wrap_conforms_the_covered_height_to_the_stack_below() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let f = ramp(gpu, 128, 128);
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let base = full(&f, &f.base, &CHANNELS, 1);
        let base_h = read(gpu, &base, MapKind::Height);

        // Fully covered (no height blend, opacity one): the layer's own relief
        // at wrap 0, exactly the underlying relief at wrap 1.
        let own = layer(&f, &photo, &[(HeightBlend, Bool(false))]);
        let own = full(&f, &own, &CHANNELS, 2);
        let own_h = read(gpu, &own, MapKind::Height);
        assert!(own_h.iter().all(|p| p[0] == 0.5));
        for (id, wrap) in [(3, 0.5), (4, 1.0)] {
            let graph = layer(
                &f,
                &photo,
                &[(HeightBlend, Bool(false)), (HeightWrap, Float(wrap))],
            );
            let wrapped = full(&f, &graph, &CHANNELS, id);
            for (i, pixel) in read(gpu, &wrapped, MapKind::Height).into_iter().enumerate() {
                let expected = 0.5 * (1.0 - f64::from(wrap)) + base_h[i][0] * f64::from(wrap);
                near(pixel, [expected, 0.0, 0.0, 1.0]);
            }
            // The weight, and so every other channel, ignores wrap.
            for kind in [MapKind::Albedo, MapKind::Roughness, MapKind::Metallic] {
                assert_eq!(read(gpu, &wrapped, kind), read(gpu, &own, kind));
            }
        }

        // Partial coverage: only the covered share of the height conforms.
        let (cover, offset, softness, opacity, wrap) = (false, 0.0, 0.4, 0.75, 1.0);
        let graph = layer(
            &f,
            &photo,
            &[
                (HeightSoftness, Float(softness)),
                (LayerOpacity, Float(opacity)),
                (HeightWrap, Float(wrap)),
            ],
        );
        let wrapped = full(&f, &graph, &CHANNELS, 5);
        let mut partial = 0;
        for (i, pixel) in read(gpu, &wrapped, MapKind::Height).into_iter().enumerate() {
            let (w, h_eff) = model_weight(
                base_h[i][0],
                own_h[i][0],
                cover,
                offset,
                f64::from(softness),
                f64::from(opacity),
            );
            partial += usize::from(w > 0.05 && w < 0.7);
            let covered = h_eff * (1.0 - f64::from(wrap)) + base_h[i][0] * f64::from(wrap);
            near(
                pixel,
                [base_h[i][0] * (1.0 - w) + covered * w, 0.0, 0.0, 1.0],
            );
        }
        assert!(partial > 0, "fixture never blends partially");
        f.worker.join().unwrap();
    });
}

#[test]
fn blur_underlying_filters_the_comparison_and_keeps_the_original_height_in_the_mix() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let f = Fixture::with_height_field(
            gpu,
            Extent::new(64, 64).unwrap(),
            |_| [255, 0, 255, 255],
            |i| if i % 8 < 4 { 0.2 } else { 0.8 },
        );
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let base = full(&f, &f.base, &[MapKind::Height], 1);
        let base_h = read(gpu, &base, MapKind::Height);
        let settings = |radius| {
            layer(
                &f,
                &photo,
                &[
                    (HeightSoftness, Float(0.5)),
                    (BlurUnderlying, Float(radius)),
                ],
            )
        };
        let sample = |graph: &Graph, id| {
            let mut request = f.request(graph, &CHANNELS, id, Quality::Full);
            request.outputs.insert(
                MapKind::Mask,
                OutputRef {
                    node: layer_node(graph),
                    port: OutputPort::BlendMask,
                },
            );
            f.evaluate(request)
        };
        let plain = sample(&settings(0.0), 2);
        let blurred = sample(&settings(6.0), 3);
        let original_weights = read(gpu, &plain, MapKind::Mask);
        let weights = read(gpu, &blurred, MapKind::Mask);
        assert_ne!(weights, original_weights);
        for (i, pixel) in read(gpu, &blurred, MapKind::Height).into_iter().enumerate() {
            let expected = base_h[i][0] * (1.0 - weights[i][0]) + 0.5 * weights[i][0];
            near(pixel, [expected, 0.0, 0.0, 1.0]);
        }
        let full_height = |controls, id| {
            let graph = layer(&f, &photo, controls);
            let evaluated = full(&f, &graph, &[MapKind::Height], id);
            read(gpu, &evaluated, MapKind::Height)
        };
        assert_eq!(
            full_height(&[(HeightBlend, Bool(false))], 4),
            full_height(
                &[
                    (HeightBlend, Bool(false)),
                    (HeightFrequencyRadius, Float(32.0))
                ],
                5
            ),
        );
        f.worker.join().unwrap();
    });
}

#[test]
fn preserve_details_adds_the_underlying_high_pass_only_where_covered() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::Float;
        let (width, height) = (256usize, 256usize);
        let f = Fixture::with_height_field(
            gpu,
            Extent::new(width as u32, height as u32).unwrap(),
            |_| [128, 128, 128, 255],
            |i| {
                let hash = (i as u32).wrapping_mul(2_654_435_761) >> 8;
                0.2 + 0.6 * (hash & 0xffff) as f32 / 65535.0
            },
        );
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let base = full(&f, &f.base, &CHANNELS, 1);
        let base_h = read(gpu, &base, MapKind::Height);
        let own = layer(&f, &photo, &[(HeightBlend, ParameterValue::Bool(false))]);
        let own = full(&f, &own, &[MapKind::Height], 2);
        let own_h = read(gpu, &own, MapKind::Height);
        let plain = layer(&f, &photo, &[(HeightSoftness, Float(0.0))]);
        let plain = full(&f, &plain, &CHANNELS, 3);

        for (id, preserve, wrap) in [(4, 1.0, 0.0), (5, 0.5, 0.0), (6, 1.0, 1.0)] {
            let graph = layer(
                &f,
                &photo,
                &[
                    (HeightSoftness, Float(0.0)),
                    (PreserveDetails, Float(preserve)),
                    (HeightWrap, Float(wrap)),
                ],
            );
            let actual = full(&f, &graph, &CHANNELS, id);
            let (mut covered, mut uncovered, mut detail) = (0, 0, 0.0_f64);
            for (i, pixel) in read(gpu, &actual, MapKind::Height).into_iter().enumerate() {
                let (w, h_eff) = model_weight(base_h[i][0], own_h[i][0], false, 0.0, 0.0, 1.0);
                let b = base_h[i][0];
                let high_pass = b - model_lowpass(&base_h, width, height, i % width, i / width);
                let layer_h = h_eff * (1.0 - f64::from(wrap)) + b * f64::from(wrap);
                let expected = b * (1.0 - w)
                    + layer_h * w
                    + w * (1.0 - f64::from(wrap)) * f64::from(preserve) * high_pass;
                near(pixel, [expected, 0.0, 0.0, 1.0]);
                if w == 0.0 {
                    uncovered += 1;
                    assert!((pixel[0] - b).abs() < 1e-6, "uncovered pixel {i} changed");
                } else {
                    covered += 1;
                    detail = detail.max(high_pass.abs());
                }
            }
            assert!(covered > 1000 && uncovered > 1000);
            assert!(detail > 0.01, "fixture has no fine relief: {detail}");
            // Neither control moves the weight, so no other channel changes.
            for kind in [MapKind::Albedo, MapKind::Roughness, MapKind::Metallic] {
                assert_eq!(read(gpu, &actual, kind), read(gpu, &plain, kind));
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn blend_mask_output_is_the_weight_every_channel_uses() {
    with_gpu(|gpu| {
        use ParameterId::*;
        use ParameterValue::{Bool, Float};
        let f = ramp(gpu, 128, 128);
        let photo = install(&f, 64, 64, |_, _| [0, 255, 0, 255]);
        let base = full(&f, &f.base, &CHANNELS, 1);
        let base_h = read(gpu, &base, MapKind::Height);
        let base_green = read(gpu, &base, MapKind::Albedo)[0][1];
        let blend_mask = |graph: &Graph, id: u64| {
            let mut request = f.request(graph, &[MapKind::Albedo], id, Quality::Full);
            request.outputs.insert(
                MapKind::Mask,
                OutputRef {
                    node: layer_node(graph),
                    port: OutputPort::BlendMask,
                },
            );
            f.evaluate(request)
        };

        let (softness, opacity) = (0.4, 0.75);
        let graph = layer(
            &f,
            &photo,
            &[
                (HeightSoftness, Float(softness)),
                (LayerOpacity, Float(opacity)),
            ],
        );
        let result = blend_mask(&graph, 2);
        let weights = read(gpu, &result, MapKind::Mask);
        let albedo = read(gpu, &result, MapKind::Albedo);
        let mut partial = 0;
        for (i, weight) in weights.iter().enumerate() {
            let (expected, _) = model_weight(
                base_h[i][0],
                0.5,
                false,
                0.0,
                f64::from(softness),
                f64::from(opacity),
            );
            partial += usize::from(expected > 0.05 && expected < 0.7);
            assert!(
                (weight[0] - expected).abs() < 1e-4,
                "{weight:?} vs {expected}"
            );
            // The albedo is the mix of the two greens by the same weight.
            let used = (albedo[i][1] - base_green) / (1.0 - base_green);
            assert!((weight[0] - used).abs() < 2e-3, "{weight:?} vs {used}");
        }
        assert!(partial > 0, "fixture never blends partially");

        // Without height blending the weight is the opacity; hidden is zero.
        let uniform = |id: u64, parameters: &[(ParameterId, ParameterValue)], expected: f64| {
            let graph = layer(&f, &photo, parameters);
            let result = blend_mask(&graph, id);
            for pixel in read(gpu, &result, MapKind::Mask) {
                near(pixel, [expected, 0.0, 0.0, 1.0]);
            }
        };
        uniform(
            3,
            &[(HeightBlend, Bool(false)), (LayerOpacity, Float(0.5))],
            0.5,
        );
        uniform(4, &[(LayerVisible, Bool(false))], 0.0);
        f.worker.join().unwrap();
    });
}
