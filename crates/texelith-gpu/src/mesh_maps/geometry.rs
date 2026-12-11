use crate::GpuError;
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use texelith_core::ModelGeometry;

/// Labels are stable across extents and duplicated vertices with matching UVs.
pub(super) fn islands(mesh: &texelith_core::MeshData) -> Vec<u32> {
    let vertices: Vec<_> = mesh
        .vertices
        .iter()
        .map(|v| {
            let bits = |x: f32| if x == 0. { 0 } else { x.to_bits() };
            [
                v.position[0],
                v.position[1],
                v.position[2],
                v.uv[0],
                v.uv[1],
            ]
            .map(bits)
        })
        .collect();
    let triangles = mesh.indices.as_chunks::<3>().0;
    let mut parents: Vec<_> = (0..triangles.len()).collect();
    fn root(parents: &mut [usize], mut i: usize) -> usize {
        while parents[i] != i {
            parents[i] = parents[parents[i]];
            i = parents[i];
        }
        i
    }
    let mut edges = HashMap::new();
    for (triangle, indices) in triangles.iter().enumerate() {
        for i in 0..3 {
            let mut edge = [
                vertices[indices[i] as usize],
                vertices[indices[(i + 1) % 3] as usize],
            ];
            edge.sort_unstable();
            if edge[0] == edge[1] {
                continue;
            }
            let owner = *edges.entry(edge).or_insert(triangle);
            let a = root(&mut parents, owner);
            let b = root(&mut parents, triangle);
            parents[a.max(b)] = a.min(b);
        }
    }
    (0..triangles.len())
        .map(|i| root(&mut parents, i) as u32 + 1)
        .collect()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Triangle {
    position: [[f32; 4]; 3],
    normal: [[f32; 4]; 3],
    tangent: [[f32; 4]; 3],
    uv: [[f32; 4]; 3],
    id: [f32; 4],
    curvature: [f32; 4],
    vertex_curvature: [f32; 4],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(super) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

pub(super) fn unit(a: [f32; 3]) -> [f32; 3] {
    let inv_len = 1.0 / length(a).max(f32::MIN_POSITIVE);
    a.map(|v| v * inv_len)
}

fn vec4(p: [f32; 3], w: f32) -> [f32; 4] {
    [p[0], p[1], p[2], w]
}

fn id_colour(part: u32) -> [f32; 4] {
    // Multiplication by an odd integer permutes the low 24 bits. The importer
    // caps the part count below 2^24, so no two parts have the same RGB code.
    let code = part.wrapping_add(1).wrapping_mul(0x009e_3779);
    [code as u8, (code >> 8) as u8, (code >> 16) as u8, 255].map(|byte| f32::from(byte) / 255.0)
}

pub(super) fn triangles(geometry: &ModelGeometry) -> Result<Vec<Triangle>, GpuError> {
    crate::compare::validate_mesh(&geometry.mesh)?;
    let mesh = &geometry.mesh;
    let indices = mesh.indices.as_chunks::<3>().0;
    if indices.len() != geometry.triangle_parts.len()
        || mesh
            .vertices
            .iter()
            .any(|v| v.position.iter().any(|x| x.abs() > 1.0001))
    {
        return Err(GpuError("invalid UV bake geometry".into()));
    }
    let mut welded = HashMap::new();
    let mut next = 0usize;
    let vertex_ids: Vec<_> = mesh
        .vertices
        .iter()
        .map(|v| {
            *welded
                .entry(
                    v.position
                        .map(|coord| if coord == 0.0 { 0 } else { coord.to_bits() }),
                )
                .or_insert_with(|| {
                    let id = next;
                    next += 1;
                    id
                })
        })
        .collect();

    let mut data = Vec::with_capacity(indices.len());
    let island_ids = islands(mesh);
    let mut adjacent = HashMap::<_, [(usize, usize); 2]>::new();
    let mut faces = Vec::with_capacity(indices.len());
    for (i, index) in indices.iter().enumerate() {
        let v = index.map(|j| mesh.vertices[j as usize]);
        let p = v.map(|v| v.position);
        let face = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        faces.push(unit(face));
        let area = length(face);
        let uv = std::array::from_fn(|j| {
            let a = (j + 1) % 3;
            let b = (j + 2) % 3;
            let mut edge = [vertex_ids[index[a] as usize], vertex_ids[index[b] as usize]];
            edge.sort_unstable();
            adjacent
                .entry(edge)
                .and_modify(|owners| {
                    // Three or more faces at a welded edge do not define a dihedral.
                    if owners[1].0 == usize::MAX {
                        owners[1] = (i, j);
                    } else {
                        owners[0].0 = usize::MAX;
                    }
                })
                .or_insert([(i, j), (usize::MAX, 0)]);
            let altitude = area / length(sub(p[b], p[a])).max(f32::MIN_POSITIVE);
            [v[j].uv[0], v[j].uv[1], altitude, island_ids[i] as f32]
        });
        data.push(Triangle {
            position: p.map(|p| vec4(p, 1.0)),
            normal: v.map(|v| vec4(v.normal, 0.)),
            tangent: v.map(|v| v.tangent),
            uv,
            id: id_colour(geometry.triangle_parts[i]),
            curvature: [0.; 4],
            vertex_curvature: [0.; 4],
        });
    }
    let mut corners = vec![[0.0_f32; 2]; next];
    for (vertices, [(a, edge_a), (b, edge_b)]) in adjacent {
        if a == usize::MAX || b == usize::MAX {
            continue;
        }
        let p = |tri: usize, corner: usize| mesh.vertices[indices[tri][corner] as usize].position;
        let sign = -dot(faces[b], sub(p(a, edge_a), p(a, (edge_a + 1) % 3))).signum();
        let bend = dot(faces[a], faces[b]).clamp(-1., 1.).acos() / std::f32::consts::FRAC_PI_2;
        data[a].curvature[edge_a] = sign * bend;
        data[b].curvature[edge_b] = sign * bend;
        for vertex in vertices {
            let channel = usize::from(sign < 0.);
            corners[vertex][channel] = corners[vertex][channel].max(bend);
        }
    }
    for (triangle, indices) in data.iter_mut().zip(indices) {
        for (corner, &vertex) in indices.iter().enumerate() {
            let [positive, negative] = corners[vertex_ids[vertex as usize]];
            triangle.vertex_curvature[corner] = positive - negative;
        }
    }
    Ok(data)
}
