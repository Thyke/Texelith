//! Layer blend modes (B-2) on the GPU composite, against hand-computed pixels.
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

/// Linear colours below and in the layer. Every expected value below was
/// worked out by hand from these two, per channel.
const BELOW: [f32; 3] = [0.25, 0.5, 0.75];
const ABOVE: [f32; 3] = [0.5, 0.25, 0.8];

/// (mode, result at full coverage, result at half coverage).
const COLOUR_MODES: [(LayerBlend, [f64; 3], [f64; 3]); 9] = [
    (LayerBlend::Normal, [0.5, 0.25, 0.8], [0.375, 0.375, 0.775]),
    (
        LayerBlend::Multiply,
        [0.125, 0.125, 0.6],
        [0.1875, 0.3125, 0.675],
    ),
    // 1 - (1 - a)(1 - b)
    (
        LayerBlend::Screen,
        [0.625, 0.625, 0.95],
        [0.4375, 0.5625, 0.85],
    ),
    // a < 0.5: 2ab, else 1 - 2(1 - a)(1 - b)
    (LayerBlend::Overlay, [0.25, 0.25, 0.9], [0.25, 0.375, 0.825]),
    // a²(1 - 2b) + 2ab
    (
        LayerBlend::SoftLight,
        [0.25, 0.375, 0.8625],
        [0.25, 0.4375, 0.80625],
    ),
    // a + b, clamped to 1
    (LayerBlend::Add, [0.75, 0.75, 1.0], [0.5, 0.625, 0.875]),
    // a - b, clamped to 0
    (
        LayerBlend::Subtract,
        [0.0, 0.25, 0.0],
        [0.125, 0.375, 0.375],
    ),
    (LayerBlend::Darken, [0.25, 0.25, 0.75], [0.25, 0.375, 0.75]),
    (LayerBlend::Lighten, [0.5, 0.5, 0.8], [0.375, 0.5, 0.775]),
];

fn worker(gpu: &Gpu) -> GpuWorker {
    GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default()).unwrap()
}

/// A mix over a solid base with one solid layer that covers by opacity alone.
fn solid_mix(gpu: &Gpu, below: SolidValues, above: SolidValues) -> (Session, Fixture, NodeId) {
    let mut session = Session::new();
    session
        .dispatch(CommandRequest::NewMix {
            base: Some(below),
            extent: Extent::square(1024),
        })
        .unwrap();
    let f = Fixture {
        base: session.snapshot().unwrap().graph,
        extent: Extent::new(1024, 1024).unwrap(),
        worker: worker(gpu),
    };
    session
        .dispatch(CommandRequest::AddMaterialSolid { values: above })
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    set(
        &mut session,
        node,
        ParameterId::HeightBlend,
        ParameterValue::Bool(false),
    );
    (session, f, node)
}

fn set(s: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    s.dispatch(CommandRequest::SetParameter {
        address: ParameterAddress { node, parameter },
        value,
        gesture: None,
    })
    .unwrap();
}

fn set_channels(s: &mut Session, node: NodeId, edit: impl FnOnce(&mut LayerChannels)) {
    let mut channels = s
        .layer_document()
        .unwrap()
        .layers
        .layer(LayerId(node.0))
        .unwrap()
        .channels;
    edit(&mut channels);
    set(
        s,
        node,
        ParameterId::LayerChannels,
        ParameterValue::LayerChannels(channels),
    );
}

fn render(f: &Fixture, s: &Session, kinds: &[MapKind], id: u64) -> CompletedMaterial {
    let graph = s.snapshot().unwrap().graph;
    f.evaluate(f.request(&graph, kinds, id, Quality::Full))
}

fn read(gpu: &Gpu, material: &CompletedMaterial, kind: MapKind) -> Vec<[f64; 4]> {
    gpu.read(material.outputs[&kind].texture())
}

/// Every pixel equals `expected` in the first `n` channels (f16 storage).
fn uniform(pixels: &[[f64; 4]], expected: &[f64], what: &str) {
    for pixel in [
        pixels[0],
        pixels[pixels.len() / 2],
        pixels[pixels.len() - 1],
    ] {
        for (c, e) in expected.iter().enumerate() {
            assert!(
                (pixel[c] - e).abs() < 2e-3,
                "{what}: channel {c} is {} not {e}",
                pixel[c]
            );
        }
    }
}

#[test]
fn colour_modes_match_hand_computed_pixels_at_full_and_half_coverage() {
    with_gpu(|gpu| {
        let (mut s, f, node) = solid_mix(
            gpu,
            SolidValues {
                albedo: BELOW,
                ..Default::default()
            },
            SolidValues {
                albedo: ABOVE,
                ..Default::default()
            },
        );
        let mut id = 0;
        for (mode, full, half) in COLOUR_MODES {
            set(
                &mut s,
                node,
                ParameterId::LayerBlend,
                ParameterValue::LayerBlend(mode),
            );
            for (opacity, expected) in [(1.0, full), (0.5, half)] {
                set(
                    &mut s,
                    node,
                    ParameterId::LayerOpacity,
                    ParameterValue::Float(opacity),
                );
                id += 1;
                let result = render(&f, &s, &[MapKind::Albedo], id);
                uniform(
                    &read(gpu, &result, MapKind::Albedo),
                    &expected,
                    &format!("{mode:?} at {opacity}"),
                );
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn height_add_and_subtract_use_relief_around_mid_level() {
    with_gpu(|gpu| {
        let below = SolidValues {
            height: 0.3,
            ..Default::default()
        };
        let flat = SolidValues {
            height: 0.5,
            ..Default::default()
        };
        let (mut s, f, node) = solid_mix(gpu, below, flat);
        let base = f.evaluate(f.request(&f.base, &[MapKind::Height], 1, Quality::Full));
        let base = read(gpu, &base, MapKind::Height);
        uniform(&base, &[0.3], "below");
        // Normal mode is the plain cover: the flat layer replaces the height.
        let normal = render(&f, &s, &[MapKind::Height], 2);
        uniform(&read(gpu, &normal, MapKind::Height), &[0.5], "normal");
        // A flat layer adds nothing, at any coverage.
        set_channels(&mut s, node, |c| c.height_mode = HeightBlendMode::Add);
        for (opacity, id) in [(1.0, 3), (0.5, 4)] {
            set(
                &mut s,
                node,
                ParameterId::LayerOpacity,
                ParameterValue::Float(opacity),
            );
            let added = render(&f, &s, &[MapKind::Height], id);
            assert_eq!(
                read(gpu, &added, MapKind::Height),
                base,
                "flat add {opacity}"
            );
        }
        set(
            &mut s,
            node,
            ParameterId::LayerOpacity,
            ParameterValue::Float(1.0),
        );
        set(
            &mut s,
            node,
            ParameterId::SolidHeight,
            ParameterValue::Float(0.7),
        );
        // 0.3 + (0.7 - 0.5) and, at height scale 2, 0.3 + (1.4 - 1.0).
        let raised = render(&f, &s, &[MapKind::Height], 5);
        uniform(&read(gpu, &raised, MapKind::Height), &[0.5], "add");
        set(
            &mut s,
            node,
            ParameterId::HeightScale,
            ParameterValue::Float(2.0),
        );
        let scaled = render(&f, &s, &[MapKind::Height], 6);
        uniform(&read(gpu, &scaled, MapKind::Height), &[0.7], "add x2");
        set_channels(&mut s, node, |c| c.height_mode = HeightBlendMode::Subtract);
        let carved = render(&f, &s, &[MapKind::Height], 7);
        uniform(&read(gpu, &carved, MapKind::Height), &[-0.1], "subtract x2");
        f.worker.join().unwrap();
    });
}

#[test]
fn height_max_and_min_pick_per_pixel_over_a_ramp() {
    with_gpu(|gpu| {
        let width = 64;
        let f = Fixture::with_height_field(
            gpu,
            Extent::new(width, 16).unwrap(),
            |_| [128, 128, 128, 255],
            |i| (i % width as usize) as f32 / (width - 1) as f32,
        );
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
        let node = s.view_state().selected_layer.unwrap();
        set(
            &mut s,
            node,
            ParameterId::HeightBlend,
            ParameterValue::Bool(false),
        );
        let base = f.evaluate(f.request(&f.base, &[MapKind::Height], 1, Quality::Full));
        let base = read(gpu, &base, MapKind::Height);
        assert!(base.iter().any(|p| p[0] < 0.4) && base.iter().any(|p| p[0] > 0.6));
        for (mode, pick, id) in [
            (HeightBlendMode::Max, f64::max as fn(f64, f64) -> f64, 2),
            (HeightBlendMode::Min, f64::min, 3),
        ] {
            set_channels(&mut s, node, |c| c.height_mode = mode);
            let result = render(&f, &s, &[MapKind::Height], id);
            for (pixel, below) in read(gpu, &result, MapKind::Height).iter().zip(&base) {
                let expected = pick(below[0], 0.5);
                assert!(
                    (pixel[0] - expected).abs() < 1e-6,
                    "{mode:?}: {pixel:?} {below:?}"
                );
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn roughness_and_metallic_share_one_mode() {
    with_gpu(|gpu| {
        let (mut s, f, node) = solid_mix(
            gpu,
            SolidValues {
                roughness: 0.6,
                metallic: 0.2,
                ..Default::default()
            },
            SolidValues {
                roughness: 0.5,
                metallic: 0.9,
                ..Default::default()
            },
        );
        let kinds = [MapKind::Roughness, MapKind::Metallic];
        for (i, (mode, roughness, metallic)) in [
            (SurfaceBlendMode::Normal, 0.5, 0.9),
            (SurfaceBlendMode::Multiply, 0.3, 0.18),
            (SurfaceBlendMode::Min, 0.5, 0.2),
            (SurfaceBlendMode::Max, 0.6, 0.9),
            (SurfaceBlendMode::Add, 1.0, 1.0),
            (SurfaceBlendMode::Subtract, 0.1, 0.0),
        ]
        .into_iter()
        .enumerate()
        {
            set_channels(&mut s, node, |c| c.surface_mode = mode);
            let result = render(&f, &s, &kinds, i as u64 + 1);
            uniform(
                &read(gpu, &result, MapKind::Roughness),
                &[roughness],
                &format!("roughness {mode:?}"),
            );
            uniform(
                &read(gpu, &result, MapKind::Metallic),
                &[metallic],
                &format!("metallic {mode:?}"),
            );
        }
        f.worker.join().unwrap();
    });
}

fn normal_layer(f: &Fixture, s: &mut Session, token: u64, rgb: [u8; 3]) -> NodeId {
    let pixels = TypedSourcePixels::NormalRgb8 {
        pixels: [rgb, rgb].concat().into(),
        convention: NormalConvention::OpenGl,
    };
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
    let files = SurfaceMaps {
        normal: Some((OpaqueLocator("n".into()), NormalConvention::OpenGl)),
        ..Default::default()
    };
    let maps = SurfaceMaps {
        normal: Some((descriptor, NormalConvention::OpenGl)),
        ..Default::default()
    };
    let token = ImportToken(token);
    s.dispatch(CommandRequest::AddMaterialSet {
        token,
        files: Box::new(files),
    })
    .unwrap();
    s.complete_material_set_import(token, maps).unwrap();
    let node = s.view_state().selected_layer.unwrap();
    set(
        s,
        node,
        ParameterId::HeightBlend,
        ParameterValue::Bool(false),
    );
    node
}

fn layer_normal(f: &Fixture, gpu: &Gpu, s: &Session, node: NodeId, id: u64) -> Vec<[f64; 4]> {
    let graph = s.snapshot().unwrap().graph;
    let mut request = f.request(&graph, &[MapKind::Normal], id, Quality::Full);
    request.outputs.insert(
        MapKind::Normal,
        OutputRef {
            node,
            port: OutputPort::Normal,
        },
    );
    read(gpu, &f.evaluate(request), MapKind::Normal)
}

fn unit(rgb: [u8; 3]) -> [f64; 3] {
    let v = rgb.map(|c| f64::from(c) / 255.0 * 2.0 - 1.0);
    let length = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    v.map(|c| c / length)
}

#[test]
fn combine_bends_the_layer_normal_and_a_flat_one_keeps_the_stack() {
    with_gpu(|gpu| {
        let f = Fixture::with_sources(
            gpu,
            Extent::new(32, 32).unwrap(),
            |_| [128, 128, 128, 255],
            0.5,
        );
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let tilted = [64, 200, 220];
        let below = normal_layer(&f, &mut s, 1, tilted);
        // 8-bit 128 decodes to 0.004, not 0: a near-zero strength makes the
        // layer normal flat while it still takes the Combine path.
        let above = normal_layer(&f, &mut s, 2, [128, 128, 255]);
        set_channels(&mut s, above, |c| {
            c.normal_mode = NormalBlendMode::Combine;
            c.normal_strength = 1e-6;
        });
        let stack = layer_normal(&f, gpu, &s, below, 1);
        let combined = layer_normal(&f, gpu, &s, above, 2);
        for (a, b) in combined.iter().zip(&stack) {
            assert!((0..3).all(|c| (a[c] - b[c]).abs() < 2e-3), "{a:?} {b:?}");
        }
        // A tilted detail over the tilted stack: rotate it by the stack normal.
        let detail = [170, 110, 230];
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: f.base.clone(),
        });
        let below = normal_layer(&f, &mut s, 3, tilted);
        let above = normal_layer(&f, &mut s, 4, detail);
        set_channels(&mut s, above, |c| c.normal_mode = NormalBlendMode::Combine);
        let n = layer_normal(&f, gpu, &s, below, 3)[0];
        let d = unit(detail);
        let k = [-n[1], n[0], 0.0];
        let cross = [
            k[1] * d[2] - k[2] * d[1],
            k[2] * d[0] - k[0] * d[2],
            k[0] * d[1] - k[1] * d[0],
        ];
        let dot = k[0] * d[0] + k[1] * d[1];
        let r: [f64; 3] =
            std::array::from_fn(|c| d[c] * n[2] + cross[c] + k[c] * dot / (1.0 + n[2]));
        let length = r.iter().map(|c| c * c).sum::<f64>().sqrt();
        let combined = layer_normal(&f, gpu, &s, above, 4)[0];
        for c in 0..3 {
            assert!(
                (combined[c] - r[c] / length).abs() < 3e-3,
                "{combined:?} vs {r:?}"
            );
        }
        // Normal mode replaces the stack normal with the detail.
        set_channels(&mut s, above, |c| c.normal_mode = NormalBlendMode::Normal);
        let replaced = layer_normal(&f, gpu, &s, above, 5)[0];
        for c in 0..3 {
            assert!((replaced[c] - d[c]).abs() < 3e-3, "{replaced:?} vs {d:?}");
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn a_blending_group_composites_its_children_as_one_layer() {
    with_gpu(|gpu| {
        let (mut s, f, child) = solid_mix(
            gpu,
            SolidValues {
                albedo: BELOW,
                ..Default::default()
            },
            SolidValues {
                albedo: ABOVE,
                ..Default::default()
            },
        );
        s.dispatch(CommandRequest::GroupLayers { nodes: vec![child] })
            .unwrap();
        let group = s.layer_document().unwrap().layers.layers[0].id.node();
        set(
            &mut s,
            group,
            ParameterId::LayerBlend,
            ParameterValue::LayerBlend(LayerBlend::Multiply),
        );
        let (_, multiply, half) = COLOUR_MODES[1];
        let full = render(&f, &s, &[MapKind::Albedo], 1);
        uniform(&read(gpu, &full, MapKind::Albedo), &multiply, "group");
        // Half opacity on the group, or half coverage inside it, both halve
        // the multiplied colour's weight.
        set(
            &mut s,
            group,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        let faded = render(&f, &s, &[MapKind::Albedo], 2);
        uniform(&read(gpu, &faded, MapKind::Albedo), &half, "group opacity");
        set(
            &mut s,
            group,
            ParameterId::LayerOpacity,
            ParameterValue::Float(1.0),
        );
        set(
            &mut s,
            child,
            ParameterId::LayerOpacity,
            ParameterValue::Float(0.5),
        );
        let partial = render(&f, &s, &[MapKind::Albedo], 3);
        uniform(
            &read(gpu, &partial, MapKind::Albedo),
            &half,
            "child coverage",
        );
        f.worker.join().unwrap();
    });
}
