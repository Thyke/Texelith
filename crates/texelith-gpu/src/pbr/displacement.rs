use std::collections::HashMap;
use texelith_core::{DisplacementQuality, MeshData, PreviewMesh, Vertex};

use super::{PackedMesh, mesh};

pub(crate) fn grid(quality: DisplacementQuality) -> u32 {
    match quality {
        DisplacementQuality::Low => 64,
        DisplacementQuality::Medium => 256,
        DisplacementQuality::High => 512,
        DisplacementQuality::Ultra => 1024,
    }
}

/// Mean largest UV edge span on the tessellated mesh. This follows the actual
/// preview density, including capped subdivisions and differently sized charts.
pub(crate) fn uv_spacing(mesh: &MeshData) -> f32 {
    let triangles = mesh.indices.as_chunks::<3>().0;
    let sum = triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| mesh.vertices[i as usize].uv);
            let span = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).abs().max((p[1] - q[1]).abs());
            f64::from(span(a, b).max(span(b, c)).max(span(c, a)))
        })
        .sum::<f64>();
    ((sum / triangles.len().max(1) as f64) as f32).min(1.)
}

pub(crate) fn primitive(kind: &PreviewMesh, quality: DisplacementQuality) -> MeshData {
    mesh::primitive_with_grid(kind, Some(grid(quality))).expect("built-in preview shape")
}

pub(crate) fn subdivide(source: &MeshData, quality: DisplacementQuality) -> MeshData {
    let target = (grid(quality) as usize).pow(2) * 2;
    let mut mesh = source.clone();
    // Split every triangle in a pass. This preserves matching edge segments
    // across UV islands even when the source uses separate edge indices.
    while mesh.indices.len() / 3 <= target / 4 {
        let mut midpoints = HashMap::new();
        let mut indices = Vec::with_capacity(mesh.indices.len() * 4);
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let mut midpoint = |a: u32, b: u32| {
                let edge = (a.min(b), a.max(b));
                *midpoints.entry(edge).or_insert_with(|| {
                    let a = mesh.vertices[edge.0 as usize];
                    let b = mesh.vertices[edge.1 as usize];
                    let index = mesh.vertices.len() as u32;
                    mesh.vertices.push(Vertex {
                        position: midpoint_of(a.position, b.position),
                        normal: unit_or(midpoint_of(a.normal, b.normal), a.normal),
                        uv: midpoint_of(a.uv, b.uv),
                        tangent: [
                            (a.tangent[0] + b.tangent[0]) * 0.5,
                            (a.tangent[1] + b.tangent[1]) * 0.5,
                            (a.tangent[2] + b.tangent[2]) * 0.5,
                            a.tangent[3],
                        ],
                    });
                    index
                })
            };
            let (ab, bc, ca) = (midpoint(a, b), midpoint(b, c), midpoint(c, a));
            indices.extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
        }
        mesh.indices = indices;
    }
    mesh
}

fn midpoint_of<const N: usize>(a: [f32; N], b: [f32; N]) -> [f32; N] {
    std::array::from_fn(|i| a[i] * 0.5 + b[i] * 0.5)
}

fn unit_or(vector: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let length = vector.iter().map(|n| n * n).sum::<f32>().sqrt();
    if length > 1e-6 {
        vector.map(|n| n / length)
    } else {
        fallback
    }
}

/// The header counts welds. Each vertex row points to a weld (0 for unique
/// vertices). The same rows' second lane indexes welds for the compute pass.
/// Each weld holds a sample count, mean height, common normal and its UVs.
pub(crate) fn pack(mesh: MeshData, weld: bool) -> PackedMesh {
    let mut seams = vec![[0; 2]];
    if weld {
        let position_key = |i: u32| {
            mesh.vertices[i as usize]
                .position
                .map(|x| if x == 0. { 0 } else { x.to_bits() })
        };
        let mut order: Vec<_> = (0..mesh.vertices.len() as u32).collect();
        order.sort_unstable_by_key(|&i| (position_key(i), i));
        for group in order.chunk_by(|&a, &b| position_key(a) == position_key(b)) {
            if group.len() == 1 {
                continue;
            }
            if seams.len() == 1 {
                seams.resize(1 + mesh.vertices.len(), [0; 2]);
            }
            let offset = seams.len() as u32;
            let directory_row = 1 + seams[0][0] as usize;
            seams[0][0] += 1;
            seams[directory_row][1] = offset;
            let first = mesh.vertices[group[0] as usize];
            let mut normal = [0.; 3];
            for &i in group {
                seams[1 + i as usize][0] = offset;
                for (sum, component) in normal.iter_mut().zip(mesh.vertices[i as usize].normal) {
                    *sum += component;
                }
            }
            let [x, y, z] = unit_or(normal, first.normal).map(f32::to_bits);
            seams.extend([[group.len() as u32, 0], [x, y], [z, 0]]);
            seams.extend(
                group
                    .iter()
                    .map(|&i| mesh.vertices[i as usize].uv.map(f32::to_bits)),
            );
        }
    }
    PackedMesh::new(mesh, seams)
}

#[cfg(test)]
mod tests {
    use super::*;
    use DisplacementQuality::*;

    #[test]
    fn subdivided_plane_vertex_counts() {
        for (quality, size) in [(Low, 64), (Medium, 256), (High, 512), (Ultra, 1024)] {
            let mesh = primitive(&PreviewMesh::Plane, quality);
            assert_eq!(mesh.vertices.len(), (size + 1) * (size + 1));
            assert_eq!(mesh.indices.len(), 6 * size * size);
        }
    }

    #[test]
    fn split_cube_edges_share_welds_but_keep_distinct_uv_samples() {
        let cube = mesh::primitive(&PreviewMesh::Cube).unwrap();
        let mesh = pack(subdivide(&cube, Low), true);
        assert_eq!(mesh.indices.len() / 3, 3072);
        let mut corner_positions = Vec::new();
        let mut shared_edges = 0;
        for (index, vertex) in mesh.vertices.iter().enumerate() {
            if vertex[0..3]
                .iter()
                .filter(|x| x.abs() == cube.vertices[0].position[0].abs())
                .count()
                == 2
            {
                assert!(mesh.seams[index + 1][0] > 0);
                shared_edges += 1;
            }
            if vertex[0..3] != cube.vertices[0].position {
                continue;
            }
            let offset = mesh.seams[index + 1][0] as usize;
            assert!(offset > 0);
            assert_eq!(mesh.seams[offset][0], 3);
            let uv = |i: usize| mesh.seams[offset + 3 + i].map(f32::from_bits);
            assert!((1..3).any(|i| uv(0) != uv(i)));
            assert_eq!(offset, mesh.seams[1][0] as usize);
            let h = (0..3).map(|i| uv(i)[0]).sum::<f32>() / 3.;
            let [nx, ny] = mesh.seams[offset + 1].map(f32::from_bits);
            let nz = f32::from_bits(mesh.seams[offset + 2][0]);
            let normal = [nx, ny, nz];
            corner_positions.push(std::array::from_fn::<_, 3, _>(|i| {
                vertex[i] + normal[i] * ((h - 0.5) * 0.4)
            }));
        }
        assert_eq!(corner_positions.len(), 3);
        assert_ne!(corner_positions[0], cube.vertices[0].position);
        assert!(corner_positions.windows(2).all(|pair| pair[0] == pair[1]));
        assert_eq!(shared_edges, 12 * (16 - 1) * 2);
    }

    #[test]
    #[ignore = "prints the admitted mesh payloads for the viewport benchmark"]
    fn displacement_mesh_memory() {
        let shapes = [
            PreviewMesh::Plane,
            PreviewMesh::Sphere,
            PreviewMesh::Cube,
            PreviewMesh::RoundedCube,
            PreviewMesh::Cylinder,
            PreviewMesh::PreviewBall,
        ];
        let imported = texelith_io::mesh::decode_mesh_path(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.crew/evidence/D-1/brick-block.obj"),
        )
        .ok()
        .map(|mesh| mesh.into_model_geometry().mesh);
        for quality in [Low, Medium, High, Ultra] {
            for shape in &shapes {
                let mesh = pack(primitive(shape, quality), *shape != PreviewMesh::Plane);
                println!(
                    "{shape:?} {quality:?}: {} bytes, {} vertices, {} triangles",
                    packed_bytes(&mesh),
                    mesh.vertices.len(),
                    mesh.indices.len() / 3
                );
            }
            if let Some(imported) = &imported {
                let mesh = pack(subdivide(imported, quality), true);
                println!(
                    "Brick block {quality:?}: {} bytes, {} vertices, {} triangles",
                    packed_bytes(&mesh),
                    mesh.vertices.len(),
                    mesh.indices.len() / 3
                );
            }
        }
    }

    fn packed_bytes(mesh: &PackedMesh) -> usize {
        std::mem::size_of_val(mesh.vertices.as_slice())
            + std::mem::size_of_val(mesh.indices.as_slice())
            + std::mem::size_of_val(mesh.seams.as_slice())
    }
}
