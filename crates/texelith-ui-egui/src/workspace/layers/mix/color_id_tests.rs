//! The Color ID mask on a real GPU bake: an ID colour selects its geometry
//! part and nothing else, within the tolerance, and an added colour widens
//! the selection.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_core::*;
use texelith_gpu::{mesh_maps::*, *};

/// A cube with each face in its own UV cell; faces alternate parts 0 and 1.
fn cube() -> ModelGeometry {
    const FACES: [[[f32; 3]; 3]; 6] = [
        [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
        [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
        [[0., 1., 0.], [1., 0., 0.], [0., 0., -1.]],
        [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
        [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
        [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
    ];
    let mut geometry = ModelGeometry {
        mesh: MeshData {
            vertices: vec![],
            indices: vec![],
        },
        triangle_parts: vec![],
    };
    for (i, [center, u, v]) in FACES.into_iter().enumerate() {
        let normal = center;
        let rect = [
            0.04 + (i % 3) as f32 / 3.,
            0.06 + (i / 3) as f32 * 0.5,
            0.24,
            0.33,
        ];
        let base = geometry.mesh.vertices.len() as u32;
        for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
            geometry.mesh.vertices.push(Vertex {
                position: std::array::from_fn(|k| {
                    center[k] * 0.5 + (u[k] * (2. * x - 1.) + v[k] * (2. * y - 1.)) * 0.5
                }),
                normal,
                uv: [rect[0] + rect[2] * x, rect[1] + rect[3] * y],
                tangent: [u[0], u[1], u[2], 1.],
            });
        }
        geometry
            .mesh
            .indices
            .extend([base, base + 1, base + 2, base + 1, base + 3, base + 2]);
        geometry.triangle_parts.extend([(i % 2) as u32; 2]);
    }
    geometry
}

fn face_uv(face: usize) -> [f32; 2] {
    [
        0.16 + (face % 3) as f32 / 3.,
        0.225 + (face / 3) as f32 * 0.5,
    ]
}

fn wait<T>(mut read: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(result) = read() {
            return result;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "GPU worker timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1. } else { -1. };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    match exponent {
        0 => sign * mantissa * 2f32.powi(-24),
        31 => f32::NAN,
        _ => sign * (1. + mantissa / 1024.) * 2f32.powi(exponent - 15),
    }
}

/// RGBA of an `Rgba16Float` texture.
fn read(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<[f32; 4]> {
    assert_eq!(texture.format(), wgpu::TextureFormat::Rgba16Float);
    let tight = texture.width() * 8;
    let pitch = tight.div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("color id readback"),
        size: u64::from(pitch) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(texture.height()),
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .unwrap();
    receive
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    mapped
        .chunks_exact(pitch as usize)
        .flat_map(|row| {
            row[..tight as usize]
                .as_chunks::<8>()
                .0
                .iter()
                .map(|pixel| {
                    std::array::from_fn(|c| {
                        half(u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]]))
                    })
                })
        })
        .collect()
}

fn id_item(id: u64, colour: [f32; 3], tolerance: f32, op: MaskOp) -> MaskItemEdit {
    MaskItemEdit::Add {
        id,
        index: id as usize - 1,
        kind: MaskItemKind::Component {
            source: MaskComponent::MeshId { colour, tolerance },
            op,
            opacity: 1.,
        },
    }
}

fn part(part: u32) -> [f32; 3] {
    ModelGeometry::part_colour(part).map(|c| f32::from(c) / 255.)
}

#[test]
fn color_id_mask_selects_only_the_picked_colour_within_tolerance() {
    if crate::gpu_availability::skip_if_no_gpu() {
        return;
    }
    let Some((device, queue)) = crate::watch::tests::device() else {
        eprintln!("SKIP GPU: no GPU adapter (color_id_mask)");
        return;
    };
    let geometry = Arc::new(cube());
    let extent = Extent::new(128, 128).unwrap();
    let binding = ModelBinding {
        mesh: MeshAssetRef {
            relative_path: "cube.obj".into(),
            content_hash: geometry.content_hash(),
        },
        texture_set: 0,
        extent,
        mesh_maps: MeshMapSet::default(),
    };
    let worker = GpuWorker::spawn(device.clone(), queue.clone(), GpuConfig::default()).unwrap();
    worker
        .bake_model_maps(binding.map_key(), geometry.clone(), Arc::default())
        .unwrap();
    wait(|| match worker.model_bake_status() {
        Some(ModelBakeStatus::Ready { .. }) => Some(()),
        Some(ModelBakeStatus::Failed(error)) => panic!("mesh bake: {error}"),
        _ => None,
    });
    let mut session = Session::new();
    let mesh = OpaqueLocator("cube".into());
    session
        .dispatch(CommandRequest::NewModel {
            mesh: mesh.clone(),
            extent,
        })
        .unwrap();
    session
        .complete_model_import(mesh, extent, binding.mesh.clone())
        .unwrap();
    session
        .dispatch(CommandRequest::AddMaterialSolid {
            values: SolidValues {
                albedo: [1., 0., 0.],
                ..Default::default()
            },
        })
        .unwrap();
    let node = session.view_state().selected_layer.unwrap();
    session
        .dispatch(CommandRequest::SetParameter {
            address: ParameterAddress {
                node,
                parameter: ParameterId::HeightBlend,
            },
            value: ParameterValue::Bool(false),
            gesture: None,
        })
        .unwrap();
    let mut request = 0;
    // The faces whose albedo turned red.
    let mut red_faces = |session: &Session| -> Vec<usize> {
        request += 1;
        let snapshot = session.snapshot().unwrap();
        let named = snapshot.graph.material_outputs().unwrap();
        worker
            .request_material(MaterialRequest {
                job_id: JobId(request),
                request_id: request,
                outputs: [(MapKind::Albedo, named[&MapKind::Albedo])].into(),
                snapshot: Arc::new(snapshot),
                extent,
                quality: Quality::Full,
            })
            .unwrap();
        let material = wait(|| {
            if let Some(event) = worker.try_event() {
                panic!("material worker: {event:?}");
            }
            worker.try_latest_material()
        });
        let albedo = read(
            &device,
            &queue,
            material.outputs[&MapKind::Albedo].texture(),
        );
        (0..6)
            .filter(|&face| {
                let [u, v] = face_uv(face);
                let texel = albedo[(v * 128.) as usize * 128 + (u * 128.) as usize];
                texel[1] < 0.05 && texel[0] > 0.95
            })
            .collect()
    };

    // Part 1's exact colour: only the odd faces.
    session
        .dispatch(CommandRequest::EditMaskItem {
            node,
            edit: id_item(1, part(1), 0.01, MaskOp::Normal),
        })
        .unwrap();
    assert_eq!(red_faces(&session), [1, 3, 5]);

    // A colour 0.03 away: outside a 0.01 tolerance, inside 0.05.
    let mut near = part(1);
    near[0] = if near[0] > 0.5 {
        near[0] - 0.03
    } else {
        near[0] + 0.03
    };
    let set = |session: &mut Session, colour, tolerance| {
        session
            .dispatch(CommandRequest::EditMaskItem {
                node,
                edit: MaskItemEdit::Set {
                    id: 1,
                    kind: MaskItemKind::Component {
                        source: MaskComponent::MeshId { colour, tolerance },
                        op: MaskOp::Normal,
                        opacity: 1.,
                    },
                    gesture: None,
                },
            })
            .unwrap();
    };
    set(&mut session, near, 0.01);
    assert!(red_faces(&session).is_empty());
    set(&mut session, near, 0.05);
    assert_eq!(red_faces(&session), [1, 3, 5]);

    // A second colour (Add colour: a Max item) selects part 0 as well.
    set(&mut session, part(1), 0.01);
    session
        .dispatch(CommandRequest::EditMaskItem {
            node,
            edit: id_item(2, part(0), 0.01, MaskOp::Max),
        })
        .unwrap();
    assert_eq!(red_faces(&session), [0, 1, 2, 3, 4, 5]);
    worker.close();
    let _ = worker.join();
}
