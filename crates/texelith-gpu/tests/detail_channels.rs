//! Stack detail channels on the GPU (F-6). A detail normal and an AO channel
//! carried through a painted layer change only the final Normal (reoriented
//! normal mapping onto the height-derived normal) and the final AO (product),
//! in either normal convention; every other map is bit-identical.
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
use std::sync::Arc;
use texelith_core::*;
use texelith_gpu::*;

const SIZE: u32 = 64;
const UNCHANGED: [MapKind; 4] = [
    MapKind::Albedo,
    MapKind::Height,
    MapKind::Roughness,
    MapKind::Metallic,
];

fn extent() -> Extent {
    Extent::new(SIZE, SIZE).unwrap()
}

fn bumps(i: usize) -> f32 {
    let (x, y) = ((i as u32 % SIZE) as f32, (i as u32 / SIZE) as f32);
    let tau = std::f32::consts::TAU;
    0.5 + 0.25 * (tau * x / SIZE as f32).sin() * (2.0 * tau * y / SIZE as f32).cos()
}

fn install(f: &Fixture, pixels: TypedSourcePixels) -> SourceDescriptor {
    let descriptor = pixels.descriptor(f.extent).unwrap();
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
    descriptor
}

/// Tilted normals that vary over the tile, encoded as RGB8 in `convention`.
fn detail_normals(convention: NormalConvention) -> TypedSourcePixels {
    let pixels = (0..(SIZE * SIZE) as usize)
        .flat_map(|i| {
            let (x, y) = ((i as u32 % SIZE) as f32, (i as u32 / SIZE) as f32);
            let tau = std::f32::consts::TAU;
            let n = [
                0.45 * (tau * y / SIZE as f32).sin(),
                0.35 * (tau * x / SIZE as f32).cos(),
                1.0,
            ];
            let length = n.iter().map(|c| c * c).sum::<f32>().sqrt();
            n.map(|c| ((c / length * 0.5 + 0.5) * 255.0).round() as u8)
        })
        .collect::<Vec<_>>();
    TypedSourcePixels::NormalRgb8 {
        pixels: pixels.into(),
        convention,
    }
}

fn edge(port: InputPort, node: NodeId, output: OutputPort) -> InputEdge {
    InputEdge {
        port,
        source: OutputRef { node, port: output },
    }
}

struct Detail {
    normal: OutputRef,
    ao: OutputRef,
}

/// The fixture's base with its final normal in `base_convention`, optionally
/// with a detail normal and an AO channel read by its final maps.
fn base(
    f: &Fixture,
    base_convention: NormalConvention,
    detail: Option<(SourceDescriptor, NormalConvention, SourceDescriptor)>,
) -> (Graph, Option<Detail>) {
    let mut dto = MaterialGraphDto::from(f.base.clone());
    let final_normal = dto.outputs[&MapKind::Normal].node;
    let final_ao = dto.outputs[&MapKind::Ao].node;
    for node in &mut dto.graph {
        if let MaterialNodeParams::NormalFromHeight { convention, .. } = &mut node.params {
            *convention = base_convention;
        }
    }
    let Some((normal, convention, ao_height)) = detail else {
        return (Graph::try_from(dto).unwrap(), None);
    };
    let next = dto.graph.iter().map(|n| n.id.0).max().unwrap() + 1;
    let (normal_id, height_id, ao_id) = (NodeId(next), NodeId(next + 1), NodeId(next + 2));
    dto.graph.extend([
        MaterialNode {
            id: normal_id,
            inputs: Vec::new(),
            params: MaterialNodeParams::NormalSource {
                source: normal,
                convention,
            },
        },
        MaterialNode {
            id: height_id,
            inputs: Vec::new(),
            params: MaterialNodeParams::HeightSource(ao_height),
        },
        MaterialNode {
            id: ao_id,
            inputs: vec![edge(InputPort::Height, height_id, OutputPort::Height)],
            params: MaterialNodeParams::HorizonAo {
                directions: 8,
                steps: 8,
                radius_source_px: 6.0,
                bias: 0.0,
                boundary: Boundary::Repeat,
            },
        },
    ]);
    for node in &mut dto.graph {
        if node.id == final_normal {
            node.inputs
                .push(edge(InputPort::DetailNormal, normal_id, OutputPort::Normal));
        }
        if node.id == final_ao {
            node.inputs
                .push(edge(InputPort::DetailAo, ao_id, OutputPort::Ao));
        }
    }
    let detail = Detail {
        normal: OutputRef {
            node: normal_id,
            port: OutputPort::Normal,
        },
        ao: OutputRef {
            node: ao_id,
            port: OutputPort::Ao,
        },
    };
    (Graph::try_from(dto).unwrap(), Some(detail))
}

/// An installed 32x32 photo for decal and material layers.
fn photo(f: &Fixture, hash: u8) -> SourceDescriptor {
    let pixels = (0..32 * 32)
        .flat_map(|i: u32| [(i * 7) as u8 ^ hash, (i / 32 * 8) as u8, hash, 255])
        .collect::<Vec<_>>();
    let pixels = TypedSourcePixels::Rgba8 {
        pixels: pixels.into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let descriptor = pixels.descriptor(Extent::new(32, 32).unwrap()).unwrap();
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
    descriptor
}

/// `base` under a decal, a height-blended material layer and, on top, a paint
/// layer that paints color, roughness and height.
fn painted(f: &Fixture, base: Graph, photos: &[SourceDescriptor; 2]) -> Graph {
    let mut session = Session::from_snapshot(EvaluationSnapshot {
        generation: 1,
        graph: base,
    });
    session
        .dispatch(CommandRequest::AddDecalLayer {
            token: ImportToken(1),
            source: OpaqueLocator("decal.png".into()),
        })
        .unwrap();
    session
        .complete_decal_import(ImportToken(1), photos[0].clone())
        .unwrap();
    session
        .dispatch(CommandRequest::AddMaterialLayer {
            token: ImportToken(2),
            source: OpaqueLocator("layer.png".into()),
        })
        .unwrap();
    session
        .complete_layer_material_import(ImportToken(2), photos[1].clone())
        .unwrap();
    session.dispatch(CommandRequest::AddPaintLayer {}).unwrap();
    let id = session.view_state().selected_layer.unwrap();
    let mut stroke = fixture::color(1, [0.4, 0.6], [0.1, 0.8, 0.3]);
    stroke.paint.roughness = Some(0.2);
    stroke.paint.height = Some(0.9);
    let strokes = vec![stroke];
    let mut dto = MaterialGraphDto::from(session.snapshot().unwrap().graph);
    dto.graph
        .iter_mut()
        .find(|node| node.id == id)
        .unwrap()
        .params = MaterialNodeParams::PaintLayer {
        ordinal: 1,
        boundary: Boundary::Repeat,
        extent: f.extent,
        visible: true,
        opacity: 0.8,
        blend: LayerBlend::Normal,
        stroke_digest: paint_stroke_digest(&strokes).unwrap(),
        strokes,
    };
    Graph::try_from(dto).unwrap()
}

fn evaluate(f: &Fixture, graph: &Graph, outputs: MaterialOutputs, id: u64) -> CompletedMaterial {
    f.evaluate(MaterialRequest {
        job_id: JobId(606),
        request_id: id,
        extent: f.extent,
        quality: Quality::Full,
        snapshot: Arc::new(EvaluationSnapshot {
            generation: id,
            graph: graph.clone(),
        }),
        outputs,
    })
}

fn named(graph: &Graph, kinds: &[MapKind]) -> MaterialOutputs {
    kinds
        .iter()
        .map(|kind| (*kind, graph.material_outputs().unwrap()[kind]))
        .collect()
}

fn read(gpu: &Gpu, material: &CompletedMaterial, kind: MapKind) -> Vec<[f64; 4]> {
    gpu.read(material.outputs[&kind].texture())
}

/// Reoriented normal mapping in f64, both inputs and the result in OpenGL.
fn rnm(base: [f64; 3], detail: [f64; 3]) -> [f64; 3] {
    let t = [base[0], base[1], base[2] + 1.0];
    let u = [-detail[0], -detail[1], detail[2]];
    let dot = t[0] * u[0] + t[1] * u[1] + t[2] * u[2];
    let r: [f64; 3] = std::array::from_fn(|c| t[c] * dot / t[2] - u[c]);
    let length = r.iter().map(|c| c * c).sum::<f64>().sqrt();
    r.map(|c| c / length)
}

fn flip(n: [f64; 4], directx: bool) -> [f64; 3] {
    [n[0], if directx { -n[1] } else { n[1] }, n[2]]
}

fn check_combine(gpu: &Gpu, base_convention: NormalConvention, detail: NormalConvention) {
    let f = Fixture::with_height_field(gpu, extent(), |i| [(i % 251) as u8, 90, 160, 255], bumps);
    let normal = install(&f, detail_normals(detail));
    let ao_height = install(
        &f,
        TypedSourcePixels::HeightF32(
            (0..(SIZE * SIZE) as usize)
                .map(|i| bumps((i * 7) % (SIZE * SIZE) as usize))
                .collect::<Vec<_>>()
                .into(),
        ),
    );
    let photos = [photo(&f, 3), photo(&f, 4)];
    let (plain, _) = base(&f, base_convention, None);
    let plain = painted(&f, plain, &photos);
    let (with, channels) = base(&f, base_convention, Some((normal, detail, ao_height)));
    let with = painted(&f, with, &photos);
    let channels = channels.unwrap();
    assert_eq!(layer_stack(&with).len(), 3);
    let all = [&UNCHANGED[..], &[MapKind::Normal, MapKind::Ao]].concat();

    let before = evaluate(&f, &plain, named(&plain, &all), 1);
    let after = evaluate(&f, &with, named(&with, &all), 2);
    // The detail sources themselves, as the combine reads them.
    let sources = evaluate(
        &f,
        &with,
        [
            (MapKind::Normal, channels.normal),
            (MapKind::Ao, channels.ao),
        ]
        .into(),
        3,
    );
    for kind in UNCHANGED {
        assert_eq!(
            read(gpu, &before, kind),
            read(gpu, &after, kind),
            "{kind:?} must not see the detail channels"
        );
    }
    assert_eq!(after.normal_convention, Some(base_convention));

    let base_dx = base_convention == NormalConvention::DirectX;
    let detail_dx = detail == NormalConvention::DirectX;
    let height_normals = read(gpu, &before, MapKind::Normal);
    let detail_normals = read(gpu, &sources, MapKind::Normal);
    let combined = read(gpu, &after, MapKind::Normal);
    let mut changed = 0;
    for ((n1, n2), actual) in height_normals.iter().zip(&detail_normals).zip(&combined) {
        let mut expected = rnm(flip(*n1, base_dx), flip(*n2, detail_dx));
        if base_dx {
            expected[1] = -expected[1];
        }
        for c in 0..3 {
            assert!(
                (actual[c] - expected[c]).abs() < 2e-3,
                "{actual:?} vs {expected:?} ({base_convention:?} base, {detail:?} detail)"
            );
        }
        changed += usize::from((0..3).any(|c| (actual[c] - n1[c]).abs() > 1e-2));
    }
    assert!(
        changed > combined.len() / 2,
        "detail must reorient the normal"
    );

    let height_ao = read(gpu, &before, MapKind::Ao);
    let detail_ao = read(gpu, &sources, MapKind::Ao);
    let final_ao = read(gpu, &after, MapKind::Ao);
    assert!(
        detail_ao.iter().any(|v| v[0] < 0.9),
        "AO channel must occlude"
    );
    for ((a, d), actual) in height_ao.iter().zip(&detail_ao).zip(&final_ao) {
        let expected = a[0] * d[0];
        assert!(
            (actual[0] - expected).abs() < 1e-5,
            "{actual:?} vs {expected}"
        );
    }
}

#[test]
fn detail_normal_reorients_the_final_normal_and_ao_channel_multiplies() {
    with_gpu(|gpu| check_combine(gpu, NormalConvention::OpenGl, NormalConvention::OpenGl));
}

#[test]
fn detail_combine_canonicalizes_both_normal_conventions() {
    with_gpu(|gpu| {
        check_combine(gpu, NormalConvention::OpenGl, NormalConvention::DirectX);
        check_combine(gpu, NormalConvention::DirectX, NormalConvention::OpenGl);
        check_combine(gpu, NormalConvention::DirectX, NormalConvention::DirectX);
    });
}

#[test]
fn a_neutral_detail_normal_returns_the_height_derived_normal() {
    with_gpu(|gpu| {
        let f = Fixture::with_height_field(gpu, extent(), |_| [128, 128, 128, 255], bumps);
        // Flat (0, 0, 1) normals and a flat AO height (no occlusion).
        let normal = install(
            &f,
            TypedSourcePixels::NormalRgb8 {
                pixels: [128u8, 128, 255].repeat((SIZE * SIZE) as usize).into(),
                convention: NormalConvention::OpenGl,
            },
        );
        let flat = install(
            &f,
            TypedSourcePixels::HeightF32(vec![0.25; (SIZE * SIZE) as usize].into()),
        );
        let (plain, _) = base(&f, NormalConvention::OpenGl, None);
        let (with, _) = base(
            &f,
            NormalConvention::OpenGl,
            Some((normal, NormalConvention::OpenGl, flat)),
        );
        let kinds = [MapKind::Normal, MapKind::Ao];
        let before = evaluate(&f, &plain, named(&plain, &kinds), 1);
        let after = evaluate(&f, &with, named(&with, &kinds), 2);
        // RGB8 128 decodes to 0.0039 rather than 0: allow that tilt.
        for (a, b) in
            read(gpu, &before, MapKind::Normal)
                .iter()
                .zip(read(gpu, &after, MapKind::Normal))
        {
            assert!((0..3).all(|c| (a[c] - b[c]).abs() < 1e-2), "{a:?} vs {b:?}");
        }
        for (a, b) in read(gpu, &before, MapKind::Ao)
            .iter()
            .zip(read(gpu, &after, MapKind::Ao))
        {
            assert!((a[0] - b[0]).abs() < 1e-3, "{a:?} vs {b:?}");
        }
    });
}
