//! The Mix daily loop on the GPU (A-1): every generator preset covers part of
//! a test surface, an Adjust layer leaves the channels it does not adjust
//! bit-identical, and world-scale noise keeps its size in world units.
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

use fixture::Fixture;
use gpu::{Gpu, with_gpu};
use texelith_core::*;
use texelith_gpu::*;

/// Brick courses with mortar grooves and a little stone relief: edges,
/// cavities, high ground and upward slopes for every preset to find.
fn bricks(extent: Extent) -> impl Fn(usize) -> f32 {
    move |i| {
        let (w, h) = (extent.width as f32, extent.height as f32);
        let x = (i % extent.width as usize) as f32 / w;
        let y = (i / extent.width as usize) as f32 / h;
        let row = (y * 6.0).floor();
        let u = (x * 3.0 + 0.5 * (row % 2.0)).fract();
        let v = (y * 6.0).fract();
        let mortar = u.min(1.0 - u).min(v.min(1.0 - v) * 0.5);
        let face = (mortar * 18.0).min(1.0);
        let relief = 0.06 * ((x * 41.0).sin() * (y * 37.0).cos());
        0.2 + 0.6 * face * face + relief
    }
}

fn photo(i: usize) -> [u8; 4] {
    let v = (i * 2654435761) >> 7;
    [
        90 + (v % 90) as u8,
        60 + (v % 70) as u8,
        40 + (v % 50) as u8,
        255,
    ]
}

fn session(f: &Fixture) -> Session {
    Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: f.base.clone(),
    })
}

fn mask_input(session: &Session) -> OutputRef {
    let node = session.view_state().selected_layer.unwrap();
    session
        .snapshot()
        .unwrap()
        .graph
        .material_node(node)
        .unwrap()
        .inputs
        .iter()
        .find(|e| e.port == InputPort::Mask)
        .unwrap()
        .source
}

fn read_mask(gpu: &Gpu, f: &Fixture, session: &Session, id: u64) -> Vec<f64> {
    let graph = session.snapshot().unwrap().graph;
    let mut request = f.request(&graph, &[], id, Quality::Full);
    request.outputs.insert(MapKind::Mask, mask_input(session));
    let material = f.evaluate(request);
    gpu.read(material.outputs[&MapKind::Mask].texture())
        .into_iter()
        .map(|p| p[0])
        .collect()
}

#[test]
fn every_generator_preset_covers_part_of_a_test_surface() {
    with_gpu(|gpu| {
        let extent = Extent::new(256, 256).unwrap();
        let f = Fixture::with_height_field(gpu, extent, photo, bricks(extent));
        for (index, preset) in GeneratorPreset::ALL.into_iter().enumerate() {
            let mut s = session(&f);
            s.dispatch(CommandRequest::AddMaskedLayer {
                add: Box::new(CommandRequest::AddMaterialSolid {
                    values: SolidValues {
                        albedo: [0.1; 3],
                        roughness: 0.9,
                        metallic: 0.0,
                        height: 0.5,
                    },
                }),
                mask: Box::new(preset.build(
                    GeneratorRecord::new(preset),
                    WorldScale::new(PLANE_TILE_METRES),
                    false,
                )),
                name: None,
            })
            .unwrap();
            let mask = read_mask(gpu, &f, &s, index as u64 + 1);
            let mean = mask.iter().sum::<f64>() / mask.len() as f64;
            let covered = mask.iter().filter(|v| **v > 0.5).count() as f64 / mask.len() as f64;
            eprintln!("{preset:?}: mean {mean:.3}, covered {covered:.3}");
            assert!(
                mean > 0.01 && covered > 0.005,
                "{preset:?} covers something: mean {mean}, covered {covered}"
            );
            assert!(
                covered < 0.95,
                "{preset:?} leaves something uncovered: {covered}"
            );
        }
        f.worker.join().unwrap();
    });
}

#[test]
#[ignore = "diagnostic"]
fn generator_stage_statistics() {
    with_gpu(|gpu| {
        // TEXELITH_DIAG_RGBA: a 512² raw RGBA photo whose derived height is used.
        let f = match std::env::var("TEXELITH_DIAG_RGBA") {
            Ok(path) => {
                let extent = Extent::new(512, 512).unwrap();
                let worker =
                    GpuWorker::spawn(gpu.device.clone(), gpu.queue.clone(), GpuConfig::default())
                        .unwrap();
                let pixels = TypedSourcePixels::Rgba8 {
                    pixels: std::fs::read(path).unwrap().into(),
                    interpretation: InputInterpretation::SrgbPhoto,
                };
                let descriptor = pixels.descriptor(extent).unwrap();
                worker
                    .install_typed_source(TypedSourceUpload {
                        pixels,
                        descriptor: descriptor.clone(),
                    })
                    .unwrap();
                fixture::wait(|| worker.try_event());
                let base =
                    configure_material(&material_from_source(descriptor).unwrap(), true, false)
                        .unwrap();
                Fixture {
                    worker,
                    base,
                    extent,
                }
            }
            Err(_) => {
                let extent = Extent::new(256, 256).unwrap();
                Fixture::with_height_field(gpu, extent, photo, bricks(extent))
            }
        };
        let mut id = 1;
        for preset in GeneratorPreset::ALL {
            let full = preset.build(
                GeneratorRecord::new(preset),
                WorldScale::new(PLANE_TILE_METRES),
                false,
            );
            for k in 1..=full.items.len() {
                let mut mask = full.clone();
                mask.items.truncate(k);
                let mut s = session(&f);
                s.dispatch(CommandRequest::AddMaskedLayer {
                    add: Box::new(CommandRequest::AddMaterialSolid {
                        values: SolidValues {
                            albedo: [0.1; 3],
                            roughness: 0.9,
                            metallic: 0.0,
                            height: 0.5,
                        },
                    }),
                    mask: Box::new(mask),
                    name: None,
                })
                .unwrap();
                id += 1;
                let mut v = read_mask(gpu, &f, &s, id);
                let mean = v.iter().sum::<f64>() / v.len() as f64;
                v.sort_by(f64::total_cmp);
                let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
                eprintln!(
                    "{preset:?} [..{k}] mean {mean:.3} p10 {:.3} p50 {:.3} p90 {:.3} p99 {:.3} max {:.3}",
                    q(0.1),
                    q(0.5),
                    q(0.9),
                    q(0.99),
                    q(1.0)
                );
            }
        }
        f.worker.join().unwrap();
    });
}

fn evaluate(gpu: &Gpu, f: &Fixture, graph: &Graph, id: u64) -> Vec<(MapKind, Vec<[f64; 4]>)> {
    let kinds = [
        MapKind::Albedo,
        MapKind::Roughness,
        MapKind::Metallic,
        MapKind::Height,
        MapKind::Normal,
        MapKind::Ao,
    ];
    let available: Vec<_> = kinds
        .into_iter()
        .filter(|k| graph.material_outputs().unwrap().contains_key(k))
        .collect();
    let material = f.evaluate(f.request(graph, &available, id, Quality::Full));
    available
        .into_iter()
        .map(|k| (k, gpu.read(material.outputs[&k].texture())))
        .collect()
}

#[test]
fn an_adjust_layer_leaves_the_channels_it_does_not_adjust_bit_identical() {
    with_gpu(|gpu| {
        let extent = Extent::new(64, 64).unwrap();
        let f = Fixture::with_height_field(gpu, extent, photo, bricks(extent));
        let base = session(&f);
        let before = evaluate(gpu, &f, &base.snapshot().unwrap().graph, 1);
        let get = |maps: &[(MapKind, Vec<[f64; 4]>)], kind| {
            maps.iter().find(|(k, _)| *k == kind).unwrap().1.clone()
        };
        let cases = [
            (
                AdjustSettings {
                    colour: None,
                    roughness: Some((RoughnessOp::Offset, 0.25)),
                    height: None,
                },
                MapKind::Roughness,
            ),
            (
                AdjustSettings {
                    colour: Some(AlbedoAdjustment {
                        hue: 40.0,
                        saturation: 0.4,
                        ..Default::default()
                    }),
                    roughness: None,
                    height: None,
                },
                MapKind::Albedo,
            ),
            (
                AdjustSettings {
                    colour: None,
                    roughness: None,
                    height: Some((HeightOp::Scale, 1.5)),
                },
                MapKind::Height,
            ),
        ];
        for (index, (settings, adjusted)) in cases.into_iter().enumerate() {
            let mut s = session(&f);
            s.dispatch(CommandRequest::AddAdjustLayer { settings })
                .unwrap();
            let after = evaluate(gpu, &f, &s.snapshot().unwrap().graph, 10 + index as u64);
            for (kind, values) in &after {
                let old = get(&before, *kind);
                if *kind == adjusted {
                    assert_ne!(*values, old, "{kind:?} is adjusted");
                } else if !(adjusted == MapKind::Height
                    && matches!(kind, MapKind::Normal | MapKind::Ao))
                {
                    assert_eq!(*values, old, "{kind:?} is untouched by {settings:?}");
                }
            }
            match adjusted {
                MapKind::Roughness => {
                    for (a, b) in get(&after, MapKind::Roughness)
                        .iter()
                        .zip(get(&before, MapKind::Roughness))
                    {
                        assert!((a[0] - (b[0] + 0.25).min(1.0)).abs() < 1e-5);
                    }
                }
                MapKind::Height => {
                    for (a, b) in get(&after, MapKind::Height)
                        .iter()
                        .zip(get(&before, MapKind::Height))
                    {
                        let expected = ((b[0] - 0.5) * 1.5 + 0.5).clamp(0.0, 1.0);
                        assert!((a[0] - expected).abs() < 1e-5, "{} vs {expected}", a[0]);
                    }
                }
                _ => {}
            }
        }
        f.worker.join().unwrap();
    });
}

#[test]
fn world_scale_noise_is_identical_in_world_units_on_two_tile_sizes() {
    with_gpu(|gpu| {
        // One tile 2 m across at 64 px, and one 6 m across at the same texel
        // density. The first 2 m of the larger tile sample the same noise.
        let noise = |tile: f32, size: u32| {
            let extent = Extent::new(size, size).unwrap();
            let f = Fixture::with_height_field(gpu, extent, photo, |_| 0.5);
            let mut s = session(&f);
            let world = WorldScale::new(tile);
            let preset = GeneratorPreset::RustPatches;
            let mut mask = preset.build(GeneratorRecord::new(preset), world, false);
            mask.generator = None;
            mask.items = vec![MaskItem::new(
                1,
                MaskItemKind::Component {
                    source: MaskComponent::Noise {
                        kind: NoiseKind::Value,
                        scale: world.periods(0.25),
                        octaves: 3,
                        seed: 9,
                    },
                    op: MaskOp::Normal,
                    opacity: 1.0,
                },
            )];
            s.dispatch(CommandRequest::AddMaskedLayer {
                add: Box::new(CommandRequest::AddMaterialSolid {
                    values: SolidValues {
                        albedo: [0.5; 3],
                        roughness: 0.5,
                        metallic: 0.0,
                        height: 0.5,
                    },
                }),
                mask: Box::new(mask),
                name: None,
            })
            .unwrap();
            let values = read_mask(gpu, &f, &s, 1);
            f.worker.join().unwrap();
            values
        };
        let small = noise(2.0, 64);
        let large = noise(6.0, 192);
        // 8 noise cells across 2 m: skip the last cell, whose right-hand
        // lattice neighbour wraps in the 2 m tile but not in the 6 m one.
        let inside = 64 * 7 / 8;
        for y in 0..inside {
            for x in 0..inside {
                let a = small[y * 64 + x];
                let b = large[y * 192 + x];
                assert!((a - b).abs() < 1e-4, "({x}, {y}): {a} vs {b}");
            }
        }
    });
}
