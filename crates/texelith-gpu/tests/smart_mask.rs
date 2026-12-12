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
use texelith_core::{
    ParameterId::{
        DecalHeight, DecalWidth, HeightBlend, Invert, MaskBreakup, MaskDetail, MaskHigh, MaskLow,
        MaskNoiseScale, MaskSeed,
    },
    ParameterValue::{Bool, Float, UInt},
    *,
};
use texelith_gpu::*;

const MAGENTA: [f64; 4] = [1.0, 0.0, 1.0, 1.0];
const GREEN: [f64; 4] = [0.0, 1.0, 0.0, 1.0];

fn height_field(gpu: &Gpu, width: u32, height: u32, field: impl Fn(f32) -> f32) -> Fixture {
    Fixture::with_height_field(
        gpu,
        Extent::new(width, height).unwrap(),
        |_| [255, 0, 255, 255],
        |i| field((i % width as usize) as f32 / (width - 1) as f32),
    )
}

fn layer(f: &Fixture, material: bool, alpha: u8) -> (Session, NodeId) {
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: vec![0, 255, 0, alpha].into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(Extent::new(1, 1).unwrap()).unwrap();
    f.worker
        .install_typed_source(TypedSourceUpload {
            pixels,
            descriptor: descriptor.clone(),
        })
        .unwrap();
    assert!(matches!(
        wait(|| f.worker.try_event()),
        WorkerEvent::SourceReady { content_hash } if content_hash == descriptor.content_hash
    ));

    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: f.base.clone(),
    });
    let token = ImportToken(1);
    let source = OpaqueLocator("installed green photo".into());
    if material {
        session
            .dispatch(CommandRequest::AddMaterialLayer { token, source })
            .unwrap();
        session
            .complete_layer_material_import(token, descriptor)
            .unwrap();
    } else {
        session
            .dispatch(CommandRequest::AddDecalLayer { token, source })
            .unwrap();
        session.complete_decal_import(token, descriptor).unwrap();
    }
    let node = session.view_state().selected_layer.unwrap();
    (session, node)
}

fn set(session: &mut Session, node: NodeId, parameter: ParameterId, value: ParameterValue) {
    session
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress { node, parameter },
            value,
            gesture: None,
        })
        .unwrap();
}

fn attach_mask(session: &mut Session, node: NodeId, source: MaskSource) -> OutputRef {
    session.dispatch(CommandRequest::AddMask { node }).unwrap();
    session
        .dispatch(CommandRequest::SetMaskSource { node, source })
        .unwrap();
    session
        .snapshot()
        .unwrap()
        .graph
        .material_node(node)
        .unwrap()
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::Mask)
        .unwrap()
        .source
}

fn read(gpu: &Gpu, material: &CompletedMaterial, kind: MapKind) -> Vec<[f64; 4]> {
    let texture = material.outputs[&kind].texture();
    assert_eq!(
        (texture.width(), texture.height()),
        (material.extent.width, material.extent.height)
    );
    gpu.read(texture)
}

fn read_mask(
    gpu: &Gpu,
    f: &Fixture,
    session: &Session,
    mask: OutputRef,
    request_id: u64,
) -> Vec<f64> {
    let graph = session.snapshot().unwrap().graph;
    let mut request = f.request(&graph, &[], request_id, Quality::Full);
    request.outputs.insert(MapKind::Mask, mask);
    let material = f.evaluate(request);
    assert_eq!(
        material.outputs[&MapKind::Mask].texture().format(),
        wgpu::TextureFormat::R32Float
    );
    read(gpu, &material, MapKind::Mask)
        .into_iter()
        .map(|p| p[0])
        .collect()
}

#[test]
fn procedural_patterns_return_expected_values_at_pixel_centers() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 8, 8, |u| u);
        let (mut session, node) = layer(&f, true, 255);
        for (i, (kind, scale, bright, dark)) in [
            (PatternKind::Stripes, 1, (3, 3), (0, 3)),
            (PatternKind::Checker, 2, (5, 1), (1, 1)),
            (PatternKind::Bricks, 1, (3, 3), (0, 0)),
            (PatternKind::Dots, 1, (3, 3), (0, 0)),
            (PatternKind::Hexagons, 1, (0, 0), (3, 3)),
        ]
        .into_iter()
        .enumerate()
        {
            let source = MaskComponent::Pattern {
                kind,
                scale,
                angle: 0.0,
                width: 0.5,
                softness: 0.0,
                offset_x: 0.0,
                offset_y: 0.0,
                seed: 0,
            };
            let kind_value = MaskItemKind::Component {
                source,
                op: MaskOp::Normal,
                opacity: 1.0,
            };
            session
                .dispatch(CommandRequest::EditMaskItem {
                    node,
                    edit: if i == 0 {
                        MaskItemEdit::Add {
                            id: 1,
                            index: 0,
                            kind: kind_value,
                        }
                    } else {
                        MaskItemEdit::Set {
                            id: 1,
                            kind: kind_value,
                            gesture: None,
                        }
                    },
                })
                .unwrap();
            let output = mask_output(&session, node);
            let mask = read_mask(gpu, &f, &session, output, i as u64 + 1);
            let sample = |(x, y): (usize, usize)| mask[x + 8 * y];
            assert_eq!(sample(bright), 1.0, "{kind:?}");
            assert_eq!(sample(dark), 0.0, "{kind:?}");
        }

        let source = MaskComponent::BaseMap {
            channel: LayerMaskChannel::Height,
            adjustments: TextureMaskAdjustments {
                normalize: true,
                invert: true,
                min: 0.2,
                max: 0.8,
            },
        };
        session
            .dispatch(CommandRequest::EditMaskItem {
                node,
                edit: MaskItemEdit::Set {
                    id: 1,
                    kind: MaskItemKind::Component {
                        source,
                        op: MaskOp::Normal,
                        opacity: 1.0,
                    },
                    gesture: None,
                },
            })
            .unwrap();
        let mask = read_mask(gpu, &f, &session, mask_output(&session, node), 6);
        assert!((mask[0] - 0.8).abs() < 1e-6 && (mask[7] - 0.2).abs() < 1e-6);
        f.worker.join().unwrap();
    });
}

fn smoothstep(low: f64, high: f64, value: f64) -> f64 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[test]
fn projection_resamples_the_accumulated_noise_with_wrap() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 32, 32, |_| 0.5);
        let (mut s, node) = layer(&f, true, 255);
        let output = attach_mask(&mut s, node, MaskSource::Noise);
        let before = read_mask(gpu, &f, &s, output, 1);
        let original_nodes = s.snapshot().unwrap().graph.material_nodes().len();
        let stack = s
            .layer_document()
            .unwrap()
            .layers
            .layer(LayerId(node.0))
            .unwrap()
            .mask
            .as_ref()
            .unwrap();
        let index = stack.items.len();
        let id = stack.items.iter().map(|i| i.id).max().unwrap() + 1;
        item(
            &mut s,
            node,
            MaskItemEdit::Add {
                id,
                index,
                kind: MaskItemKind::Modifier(MaskModifier::Projection {
                    scale: [1.; 2],
                    offset: [0.; 2],
                    rotation: 0.,
                }),
            },
        );
        assert_eq!(
            s.snapshot().unwrap().graph.material_nodes().len(),
            original_nodes
        );
        item(
            &mut s,
            node,
            MaskItemEdit::Set {
                id,
                gesture: None,
                kind: MaskItemKind::Modifier(MaskModifier::Projection {
                    scale: [1., 1.],
                    offset: [0.125, -0.25],
                    rotation: 90.,
                }),
            },
        );
        let after = read_mask(gpu, &f, &s, output, 2);
        for y in 0..32 {
            for x in 0..32 {
                near(
                    after[y * 32 + x],
                    before[((x + 24) % 32) * 32 + (35 - y) % 32],
                    1e-5,
                );
            }
        }
        f.worker.join().unwrap();
    });
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected}"
    );
}

fn item(session: &mut Session, node: NodeId, edit: MaskItemEdit) {
    session
        .dispatch(CommandRequest::EditMaskItem { node, edit })
        .unwrap();
}

#[test]
fn weathering_mask_kernels_remap_distort_and_select_direction() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 33, 16, |_| 0.5);
        let (mut s, node) = layer(&f, true, 255);
        let component = |source| MaskItemKind::Component {
            source,
            op: MaskOp::Normal,
            opacity: 1.0,
        };
        let gradient = component(MaskComponent::PositionGradient {
            angle: 0.0,
            offset: 0.0,
            softness: 1.0,
            mirror: false,
        });
        item(
            &mut s,
            node,
            MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: gradient.clone(),
            },
        );
        let output = s
            .snapshot()
            .unwrap()
            .graph
            .material_node(node)
            .unwrap()
            .inputs
            .iter()
            .find(|edge| edge.port == InputPort::Mask)
            .unwrap()
            .source;
        let base = read_mask(gpu, &f, &s, output, 1);
        for row in base.as_chunks::<33>().0 {
            assert!(row.windows(2).all(|samples| samples[0] < samples[1]));
        }

        let remap = |stops| MaskItemKind::Modifier(MaskModifier::GradientRemap { stops });
        let set_item = |s: &mut Session, id, kind| {
            item(
                s,
                node,
                MaskItemEdit::Set {
                    id,
                    kind,
                    gesture: None,
                },
            )
        };
        let stop = GradientStop::new;
        item(
            &mut s,
            node,
            MaskItemEdit::Add {
                id: 2,
                index: 1,
                kind: remap(vec![stop(0.0, 1.0), stop(1.0, 0.0)]),
            },
        );
        let inverted = read_mask(gpu, &f, &s, output, 2);
        for (&actual, &input) in inverted.iter().zip(&base) {
            near(actual, 1.0 - input, 1e-6);
        }
        set_item(
            &mut s,
            2,
            remap(vec![stop(0.0, 0.0), stop(0.5, 1.0), stop(1.0, 0.0)]),
        );
        let band = read_mask(gpu, &f, &s, output, 3);
        for x in [8, 16, 24] {
            near(band[x], 1.0 - (2.0 * base[x] - 1.0).abs(), 1e-6);
        }

        let distort = |strength, kind| {
            MaskItemKind::Modifier(MaskModifier::Distort {
                strength,
                kind,
                scale: 5,
                seed: 31,
            })
        };
        item(
            &mut s,
            node,
            MaskItemEdit::Add {
                id: 3,
                index: 2,
                kind: distort(0.0, NoiseKind::Value),
            },
        );
        assert_eq!(read_mask(gpu, &f, &s, output, 4), band);
        for (kind, request) in [(NoiseKind::Value, 5), (NoiseKind::Perlin, 6)] {
            set_item(&mut s, 3, distort(0.16, kind));
            let warped = read_mask(gpu, &f, &s, output, request);
            assert!(warped.iter().all(|value| (0.0..=1.0).contains(value)));
            assert!(warped.iter().zip(&band).any(|(a, b)| (a - b).abs() > 0.02));
        }

        for id in [2, 3] {
            item(&mut s, node, MaskItemEdit::Remove { id });
        }
        for (tilt, expected, request) in [(15.0, 0.0, 7), (0.0, 1.0, 8)] {
            set_item(
                &mut s,
                1,
                component(MaskComponent::NormalDirection {
                    angle: 90.0,
                    tilt,
                    softness: 0.25,
                }),
            );
            assert!(
                read_mask(gpu, &f, &s, output, request)
                    .into_iter()
                    .all(|pixel| pixel == expected)
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn linked_mask_samples_image_tiles_and_layer_outputs() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 16, 8, |x| x);
        let (mut s, lower) = layer(&f, false, 180);
        s.dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues::default(),
        })
        .unwrap();
        let node = s.view_state().selected_layer.unwrap();
        let pixels = TypedSourcePixels::Rgba8 {
            pixels: vec![24, 188, 99, 35, 168, 11, 66, 213].into(),
            interpretation: InputInterpretation::LinearHeight,
        };
        let source = pixels.descriptor(Extent::new(2, 1).unwrap()).unwrap();
        f.worker
            .install_typed_source(TypedSourceUpload {
                descriptor: source.clone(),
                pixels,
            })
            .unwrap();
        assert!(matches!(
            wait(|| f.worker.try_event()),
            WorkerEvent::SourceReady { .. }
        ));
        let kind = |source| MaskItemKind::Component {
            source,
            op: MaskOp::Normal,
            opacity: 1.0,
        };
        item(
            &mut s,
            node,
            MaskItemEdit::Add {
                id: 1,
                index: 0,
                kind: kind(MaskComponent::TextureMap {
                    image: ImageSource {
                        node: NodeId(0),
                        source,
                    },
                    channel: MaskChannel::Red,
                    tiling: 2,
                    offset: [0.; 2],
                    library: false,
                    adjustments: Default::default(),
                }),
            },
        );
        let output = mask_output(&s, node);
        for (i, actual) in read_mask(gpu, &f, &s, output, 1).into_iter().enumerate() {
            near(
                actual,
                if i % 8 < 4 { 24. / 255. } else { 168. / 255. },
                1e-6,
            );
        }
        for (i, channel) in [LayerMaskChannel::Coverage, LayerMaskChannel::Height]
            .into_iter()
            .enumerate()
        {
            item(
                &mut s,
                node,
                MaskItemEdit::Set {
                    id: 1,
                    gesture: None,
                    kind: kind(MaskComponent::Layer {
                        layer: LayerId(lower.0),
                        channel,
                        adjustments: Default::default(),
                    }),
                },
            );
            let graph = s.snapshot().unwrap().graph;
            let mut request = f.request(&graph, &[], 2 + i as u64 * 2, Quality::Full);
            let map = channel.port().map_kind();
            request.outputs.insert(
                map,
                OutputRef {
                    node: lower,
                    port: channel.port(),
                },
            );
            let expected = read(gpu, &f.evaluate(request), map);
            for (actual, expected) in read_mask(gpu, &f, &s, output, 3 + i as u64 * 2)
                .into_iter()
                .zip(expected)
            {
                near(actual, expected[0], 1e-6);
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn expanded_blends_opacity_modifiers_and_bypass() {
    use MaskItemEdit as E;
    use MaskItemKind::{Component, Modifier};
    with_gpu(|gpu| {
        let f = height_field(gpu, 64, 32, |x| x);
        let (mut s, node) = layer(&f, false, 255);
        let output = attach_mask(&mut s, node, MaskSource::Height);
        item(&mut s, node, E::Remove { id: 2 });
        let kind = |op| Component {
            source: MaskComponent::Solid { value: 0.6 },
            op,
            opacity: 0.5,
        };
        item(
            &mut s,
            node,
            E::Add {
                id: 8,
                index: 1,
                kind: kind(MaskOp::Add),
            },
        );
        for (i, op) in [
            MaskOp::Add,
            MaskOp::Subtract,
            MaskOp::Multiply,
            MaskOp::Normal,
            MaskOp::Max,
            MaskOp::Min,
        ]
        .into_iter()
        .enumerate()
        {
            item(
                &mut s,
                node,
                E::Set {
                    id: 8,
                    kind: kind(op),
                    gesture: None,
                },
            );
            let values = read_mask(gpu, &f, &s, output, i as u64 + 1);
            for (x, &v) in values[..64].iter().enumerate() {
                let a = x as f64 / 63.0;
                let expected = match op {
                    MaskOp::Add => a + 0.3,
                    MaskOp::Subtract => a - 0.3,
                    MaskOp::Multiply => a * 0.8,
                    MaskOp::Normal => (a + 0.6) * 0.5,
                    MaskOp::Max => (a + a.max(0.6)) * 0.5,
                    MaskOp::Min => (a + a.min(0.6)) * 0.5,
                };
                near(v, expected.clamp(0.0, 1.0), 1e-6);
            }
        }
        item(
            &mut s,
            node,
            E::Enable {
                id: 8,
                enabled: false,
            },
        );
        for (x, &v) in read_mask(gpu, &f, &s, output, 7)[..64].iter().enumerate() {
            near(v, x as f64 / 63.0, 1e-6);
        }
        item(
            &mut s,
            node,
            E::Add {
                id: 9,
                index: 2,
                kind: Modifier(MaskModifier::Blur { radius_px: 64.0 }),
            },
        );
        // At width 64 the 2K radius gives a two-pixel support on either side.
        let blurred = read_mask(gpu, &f, &s, output, 8);
        for (x, &actual) in blurred[..64].iter().enumerate() {
            let expected = [1, 4, 6, 4, 1]
                .into_iter()
                .enumerate()
                .map(|(tap, w)| f64::from(w) * ((x + tap + 62) % 64) as f64 / (16.0 * 63.0))
                .sum::<f64>();
            near(actual, expected, 1e-6);
        }
        item(
            &mut s,
            node,
            E::Add {
                id: 10,
                index: 3,
                kind: Modifier(MaskModifier::Clamp { min: 0.3, max: 0.8 }),
            },
        );
        for (&v, b) in read_mask(gpu, &f, &s, output, 9).iter().zip(blurred) {
            near(v, b.clamp(0.3, 0.8), 1e-6);
        }
        item(&mut s, node, E::Remove { id: 1 });
        item(&mut s, node, E::Remove { id: 8 });
        item(
            &mut s,
            node,
            E::Add {
                id: 11,
                index: 2,
                kind: kind(MaskOp::Multiply),
            },
        );
        assert!(read_mask(gpu, &f, &s, output, 10).iter().all(|v| *v == 0.0));
        f.worker.join().unwrap();
    });
}

#[test]
fn expanded_and_fused_masks_match_on_materials_and_decals() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 96, 32, |x| 0.5 + 0.35 * (x * 25.0).sin());
        let mut request = 0;
        for material in [false, true] {
            let (mut s, node) = layer(&f, material, 255);
            let output = attach_mask(&mut s, node, MaskSource::Height);
            set(&mut s, output.node, MaskLow, Float(0.13));
            set(&mut s, output.node, MaskHigh, Float(0.87));
            set(&mut s, output.node, Invert, Bool(true));
            set(&mut s, output.node, MaskSeed, UInt(39));
            set(&mut s, output.node, MaskBreakup, Float(0.6));
            for source in [
                MaskSource::Noise,
                MaskSource::Edges,
                MaskSource::Cavities,
                MaskSource::AmbientOcclusion,
                MaskSource::Height,
            ] {
                s.dispatch(CommandRequest::SetMaskSource { node, source })
                    .unwrap();
                set(&mut s, output.node, MaskDetail, Float(0.61));
                request += 1;
                let fused = read_mask(gpu, &f, &s, output, request);
                item(
                    &mut s,
                    node,
                    MaskItemEdit::Add {
                        id: 5,
                        index: 4,
                        kind: MaskItemKind::Modifier(MaskModifier::Clamp { min: 0.0, max: 1.0 }),
                    },
                );
                request += 1;
                let expanded = read_mask(gpu, &f, &s, output, request);
                // R32Float intermediates may round before the next pass.
                for (a, b) in fused.into_iter().zip(expanded) {
                    near(a, b, 1e-6);
                }
                item(&mut s, node, MaskItemEdit::Remove { id: 5 });
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn expanded_noise_repeats_across_seam_and_matches_filtered_full_resolution() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 2048, 512, |_| 0.5);
        let (mut s, layer) = layer(&f, false, 255);
        let output = attach_mask(&mut s, layer, MaskSource::Noise);
        item(&mut s, layer, MaskItemEdit::Remove { id: 2 });
        let mut request = 0;
        for kind in [NoiseKind::Value, NoiseKind::Perlin, NoiseKind::Worley] {
            item(
                &mut s,
                layer,
                MaskItemEdit::Set {
                    id: 1,
                    gesture: None,
                    kind: MaskItemKind::Component {
                        source: MaskComponent::Noise {
                            kind,
                            scale: 2,
                            octaves: 3,
                            seed: 27,
                        },
                        op: MaskOp::Normal,
                        opacity: 1.0,
                    },
                },
            );
            request += 1;
            let full = read_mask(gpu, &f, &s, output, request);
            assert!(full.iter().any(|v| (v - full[0]).abs() > 0.05));
            request += 1;
            let mut proxy = f.request(&s.snapshot().unwrap().graph, &[], request, Quality::Proxy);
            proxy.outputs.insert(MapKind::Mask, output);
            let filtered = read(gpu, &f.evaluate(proxy), MapKind::Mask);
            for y in 0..256 {
                near(filtered[y * 1024][0], filtered[y * 1024 + 1023][0], 0.012);
                for x in 0..1024 {
                    let p = 2 * y * 2048 + 2 * x;
                    near(
                        filtered[y * 1024 + x][0],
                        (full[p] + full[p + 1] + full[p + 2048] + full[p + 2049]) * 0.25,
                        0.006,
                    );
                }
            }
            for x in 0..1024 {
                near(filtered[x][0], filtered[255 * 1024 + x][0], 0.035);
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn height_levels_invert_and_breakup() {
    with_gpu(|gpu| {
        let ramp = |x| 0.125 + 0.75 * x;
        let f = height_field(gpu, 128, 32, ramp);
        let (mut session, node) = layer(&f, false, 255);
        let mask = attach_mask(&mut session, node, MaskSource::Height);
        set(&mut session, mask.node, MaskLow, Float(0.25));
        set(&mut session, mask.node, MaskHigh, Float(0.75));
        let original = read_mask(gpu, &f, &session, mask, 1);
        for (i, &actual) in original.iter().enumerate() {
            near(
                actual,
                smoothstep(0.25, 0.75, f64::from(ramp((i % 128) as f32 / 127.0))),
                1e-6,
            );
        }

        set(&mut session, mask.node, Invert, Bool(true));
        let inverted = read_mask(gpu, &f, &session, mask, 2);
        for (&before, &after) in original.iter().zip(&inverted) {
            near(after, 1.0 - before, 1e-6);
        }
        set(&mut session, mask.node, MaskSeed, UInt(u32::MAX));
        assert_eq!(read_mask(gpu, &f, &session, mask, 3), inverted);

        set(&mut session, mask.node, MaskBreakup, Float(1.0));
        let eroded = read_mask(gpu, &f, &session, mask, 4);
        assert!(
            eroded
                .iter()
                .zip(&inverted)
                .all(|(&a, &b)| (0.0..=b).contains(&a))
        );
        assert!(eroded.iter().zip(&inverted).any(|(&a, &b)| b - a > 0.1));

        set(&mut session, mask.node, MaskBreakup, Float(0.0));
        assert_eq!(read_mask(gpu, &f, &session, mask, 5), inverted);
        f.worker.join().unwrap();
    });
}

#[test]
fn noise_is_periodic_and_resolution_independent() {
    with_gpu(|gpu| {
        let noise = |size| {
            let f = height_field(gpu, size, size, |_| 0.25);
            let (mut session, node) = layer(&f, false, 255);
            let mask = attach_mask(&mut session, node, MaskSource::Noise);
            set(&mut session, mask.node, MaskLow, Float(0.0));
            set(&mut session, mask.node, MaskHigh, Float(1.0));
            set(&mut session, mask.node, MaskNoiseScale, UInt(4));
            set(&mut session, mask.node, MaskSeed, UInt(u32::MAX));
            let values = read_mask(gpu, &f, &session, mask, 1);
            assert_eq!(values, read_mask(gpu, &f, &session, mask, 2));
            set(&mut session, mask.node, MaskSeed, UInt(1));
            assert_ne!(values, read_mask(gpu, &f, &session, mask, 3));
            f.worker.join().unwrap();
            values
        };
        let low = noise(128);
        let high = noise(256);
        for i in 0..128 {
            // Opposite edge pixels sample half a texel to either side of the seam.
            near(low[i * 128], low[i * 128 + 127], 0.007);
            near(low[i], low[127 * 128 + i], 0.007);
            for x in 0..128 {
                let j = 2 * i * 256 + 2 * x;
                let averaged = (high[j] + high[j + 1] + high[j + 256] + high[j + 257]) * 0.25;
                near(low[i * 128 + x], averaged, 0.006);
            }
        }
    });
}

#[test]
fn cavity_mask_limits_material_to_the_groove() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 128, 64, |x| {
            let distance = ((x - 0.5).abs() * 12.0).min(1.0);
            0.1 + 0.8 * distance * distance
        });
        let (mut session, node) = layer(&f, true, 255);
        set(&mut session, node, HeightBlend, Bool(false));
        let unmasked = session.snapshot().unwrap().graph;
        let mask = attach_mask(&mut session, node, MaskSource::Cavities);
        set(&mut session, mask.node, MaskDetail, Float(1.0));
        let masked = session.snapshot().unwrap().graph;
        let mut request = f.request(&masked, &[MapKind::Albedo], 1, Quality::Full);
        request.outputs.insert(MapKind::Mask, mask);
        let rendered = f.evaluate(request);
        let values = read(gpu, &rendered, MapKind::Mask);
        let albedo = read(gpu, &rendered, MapKind::Albedo);
        let groove = 32 * 128 + 64;
        let flat = 32 * 128 + 16;
        assert!(
            values[groove][0] > 0.99,
            "groove mask: {:?}",
            values[groove]
        );
        assert_eq!(values[flat][0], 0.0);
        assert_eq!(albedo[groove], GREEN);
        assert_eq!(albedo[flat], MAGENTA);
        for (p, m) in albedo.iter().zip(values) {
            near(p[0], 1.0 - m[0], 0.001);
            near(p[1], m[0], 0.001);
        }

        let before = f.evaluate(f.request(&unmasked, &[MapKind::Albedo], 2, Quality::Full));
        assert!(
            read(gpu, &before, MapKind::Albedo)
                .iter()
                .all(|p| *p == GREEN)
        );
        f.worker.join().unwrap();
    });
}

#[test]
fn cavity_detail_separates_a_wide_groove_from_fine_height_noise() {
    with_gpu(|gpu| {
        let width = 1024;
        let f = height_field(gpu, width, 64, |x| {
            let distance = ((x - 0.5).abs() * 19.0).min(1.0);
            let noise = (x * 217.0 * std::f32::consts::TAU).sin() * 0.018;
            0.1 + 0.88 * distance * distance + noise
        });
        let (mut session, node) = layer(&f, true, 255);
        let mask = attach_mask(&mut session, node, MaskSource::Cavities);

        let row_center = (32 * width + width / 2) as usize;
        let mean = |samples: &[f64]| samples.iter().sum::<f64>() / samples.len() as f64;
        let coarse = read_mask(gpu, &f, &session, mask, 1);
        let coarse_flat = mean(&coarse[row_center - 400..row_center - 200]);
        let groove = mean(&coarse[row_center - 8..row_center + 8]);
        assert!(coarse_flat < 0.2, "coarse flat mean: {coarse_flat}");
        assert!(groove > 0.6, "coarse groove mean: {groove}");

        set(&mut session, mask.node, MaskDetail, Float(1.0));
        let fine = read_mask(gpu, &f, &session, mask, 2);
        let fine_flat = mean(&fine[row_center - 400..row_center - 200]);
        assert!(fine_flat > coarse_flat + 0.2, "fine flat mean: {fine_flat}");
        f.worker.join().unwrap();
    });
}

#[test]
fn height_mask_cuts_decal_in_full_proxy_and_export() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 2048, 32, |x| x);
        let (mut session, node) = layer(&f, false, 128);
        set(&mut session, node, DecalWidth, Float(1.0));
        set(&mut session, node, DecalHeight, Float(1.0));
        let mask = attach_mask(&mut session, node, MaskSource::Height);
        let graph = session.snapshot().unwrap().graph;
        let mut full = Vec::new();
        for (id, quality) in [(1, Quality::Full), (2, Quality::Proxy)] {
            let mut request = f.request(&graph, &[MapKind::Albedo], id, quality);
            request.outputs.insert(MapKind::Mask, mask);
            let material = f.evaluate(request);
            let pixels = read(gpu, &material, MapKind::Albedo);
            let values = read(gpu, &material, MapKind::Mask);
            let width = material.extent.width as usize;
            let expected_width = if quality == Quality::Proxy {
                1024
            } else {
                2048
            };
            assert_eq!(width, expected_width);
            assert_eq!(pixels[0], MAGENTA);
            near(pixels[width - 1][1], 128.0 / 255.0, 0.001);
            for (pixel, value) in pixels.iter().zip(values) {
                let alpha = value[0] * 128.0 / 255.0;
                near(pixel[0], 1.0 - alpha, 0.001);
                near(pixel[1], alpha, 0.001);
                near(pixel[2], 1.0 - alpha, 0.001);
            }
            if quality == Quality::Full {
                full = pixels;
            }
        }

        f.clear();
        let albedo = graph.material_outputs().unwrap()[&MapKind::Albedo];
        let snapshot = EvaluationSnapshot {
            generation: 2,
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
        f.worker
            .request_export(ExportRequest::new(JobId(228), capture, plan).unwrap())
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
        let (pixels, remainder) = plane.pixels.as_chunks::<3>();
        assert!(remainder.is_empty());
        assert_eq!(pixels.len(), full.len());
        for (pixel, expected) in pixels.iter().zip(full) {
            for (&code, value) in pixel.iter().zip(expected) {
                assert!(code.abs_diff((value * 255.0).round() as u8) <= 1);
            }
        }
        f.worker.acknowledge_export(plane, Ok(())).unwrap();
        f.worker.join().unwrap();
    });
}

fn paint_item(white: bool, op: MaskOp) -> MaskItemKind {
    MaskItemKind::Component {
        source: MaskComponent::Paint { white },
        op,
        opacity: 1.0,
    }
}

/// One hard round dab on a mask's Paint component.
fn dab(session: &mut Session, node: NodeId, item: u64, id: u64, erase: bool, uv: [f32; 2]) {
    session
        .dispatch(CommandRequest::BeginMaskStroke {
            node,
            item,
            stroke_id: StrokeId(id),
            brush: Brush {
                radius: DAB,
                hardness: 1.0,
                opacity: 1.0,
                mode: MaskMode::Replace,
                dynamics: Default::default(),
            },
            erase,
            sample: BrushSample { uv, pressure: 1.0 },
        })
        .unwrap();
    session
        .dispatch(CommandRequest::CommitStroke {
            stroke_id: StrokeId(id),
        })
        .unwrap();
}

const DAB: f32 = 0.05;

/// Inside (true) or outside (false) the dabs on the repeating tile, `None`
/// on the antialiased rim.
fn under_dabs(uv: [f64; 2], dabs: &[[f32; 2]]) -> Option<bool> {
    let distance = dabs
        .iter()
        .map(|dab| {
            let d = |i: usize| {
                let d = (uv[i] - f64::from(dab[i])).abs();
                d.min(1.0 - d)
            };
            d(0).hypot(d(1))
        })
        .fold(f64::MAX, f64::min);
    let radius = f64::from(DAB);
    if distance < radius * 0.9 {
        Some(true)
    } else if distance > radius * 1.1 {
        Some(false)
    } else {
        None
    }
}

fn mask_output(session: &Session, node: NodeId) -> OutputRef {
    session
        .snapshot()
        .unwrap()
        .graph
        .material_node(node)
        .unwrap()
        .inputs
        .iter()
        .find(|edge| edge.port == InputPort::Mask)
        .unwrap()
        .source
}

#[test]
fn paint_component_reveals_hides_wraps_and_matches_proxy() {
    use MaskItemEdit as E;
    with_gpu(|gpu| {
        let f = height_field(gpu, 2048, 256, |_| 0.5);
        let (mut s, node) = layer(&f, false, 255);
        item(
            &mut s,
            node,
            E::Add {
                id: 1,
                index: 0,
                kind: paint_item(false, MaskOp::Normal),
            },
        );
        let output = mask_output(&s, node);
        assert!(read_mask(gpu, &f, &s, output, 1).iter().all(|v| *v == 0.0));
        // A dab in the middle and one across the left edge, which repeats on
        // the right edge of the tile.
        let dabs = [[0.5, 0.5], [0.01, 0.5]];
        for (i, uv) in dabs.into_iter().enumerate() {
            dab(&mut s, node, 1, i as u64 + 1, false, uv);
        }
        let graph = s.snapshot().unwrap().graph;
        let check = |values: &[[f64; 4]], width: usize, height: usize, white: bool| {
            let mut inside = 0;
            for (i, value) in values.iter().enumerate() {
                let uv = [
                    ((i % width) as f64 + 0.5) / width as f64,
                    ((i / width) as f64 + 0.5) / height as f64,
                ];
                if let Some(painted) = under_dabs(uv, &dabs) {
                    inside += usize::from(painted);
                    let revealed = painted != white;
                    near(value[0], if revealed { 1.0 } else { 0.0 }, 1e-6);
                }
            }
            assert!(inside > 0);
        };
        for (id, quality, width) in [(2, Quality::Full, 2048), (3, Quality::Proxy, 1024)] {
            let mut request = f.request(&graph, &[], id, quality);
            request.outputs.insert(MapKind::Mask, output);
            let material = f.evaluate(request);
            assert_eq!(material.extent.width as usize, width);
            let values = read(gpu, &material, MapKind::Mask);
            check(&values, width, width / 8, false);
            // The right edge of the middle row is under the wrapped dab.
            let row = width / 16 * width;
            near(values[row + width - 1][0], 1.0, 1e-6);
            near(values[row + width / 4][0], 0.0, 1e-6);
        }

        // White starts revealed: the same strokes now hide.
        item(
            &mut s,
            node,
            E::Set {
                id: 1,
                kind: paint_item(true, MaskOp::Normal),
                gesture: None,
            },
        );
        let values: Vec<_> = read_mask(gpu, &f, &s, output, 4)
            .into_iter()
            .map(|v| [v; 4])
            .collect();
        check(&values, 2048, 256, true);
        item(&mut s, node, E::ClearPaint { id: 1 });
        assert!(read_mask(gpu, &f, &s, output, 5).iter().all(|v| *v == 1.0));
        // The eraser on a white component hides under the brush.
        dab(&mut s, node, 1, 3, true, [0.5, 0.5]);
        let values = read_mask(gpu, &f, &s, output, 6);
        near(values[128 * 2048 + 1024], 0.0, 1e-6);
        near(values[128 * 2048 + 1536], 1.0, 1e-6);
        f.worker.join().unwrap();
    });
}

#[test]
fn painted_subtract_removes_a_cavity_mask_locally() {
    with_gpu(|gpu| {
        let f = height_field(gpu, 128, 64, |x| {
            let distance = ((x - 0.5).abs() * 12.0).min(1.0);
            0.1 + 0.8 * distance * distance
        });
        let (mut s, node) = layer(&f, true, 255);
        let mask = attach_mask(&mut s, node, MaskSource::Cavities);
        set(&mut s, mask.node, MaskDetail, Float(1.0));
        let groove = |row: usize| row * 128 + 64;
        let before = read_mask(gpu, &f, &s, mask, 1);
        assert!(before[groove(16)] > 0.99 && before[groove(48)] > 0.99);
        let index = s
            .layer_document()
            .unwrap()
            .layers
            .layer(LayerId(node.0))
            .unwrap()
            .mask
            .as_ref()
            .unwrap()
            .items
            .len();
        item(
            &mut s,
            node,
            MaskItemEdit::Add {
                id: 9,
                index,
                kind: paint_item(false, MaskOp::Subtract),
            },
        );
        // An empty black component subtracts nothing.
        for (a, b) in read_mask(gpu, &f, &s, mask, 2).into_iter().zip(&before) {
            near(a, *b, 1e-6);
        }
        dab(&mut s, node, 9, 1, false, [0.5, 0.25]);
        let after = read_mask(gpu, &f, &s, mask, 3);
        assert_eq!(after[groove(16)], 0.0);
        near(after[groove(48)], before[groove(48)], 1e-6);
        f.worker.join().unwrap();
    });
}
