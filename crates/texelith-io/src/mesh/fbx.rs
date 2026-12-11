use super::{MAX_DECODED, MeshError, RawMesh, RawVertex, counts, error};
use std::collections::HashMap;

pub(super) fn decode(bytes: &[u8]) -> Result<RawMesh, MeshError> {
    let allocator = || ufbx::AllocatorOpts {
        memory_limit: MAX_DECODED / 2,
        ..Default::default()
    };
    let scene = ufbx::load_memory(
        bytes,
        ufbx::LoadOpts {
            file_format: ufbx::FileFormat::Fbx,
            temp_allocator: allocator(),
            result_allocator: allocator(),
            ignore_embedded: true,
            load_external_files: false,
            target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
            target_unit_meters: 1.0,
            space_conversion: ufbx::SpaceConversion::ModifyGeometry,
            index_error_handling: ufbx::IndexErrorHandling::AbortLoading,
            generate_missing_normals: true,
            node_depth_limit: 512,
            ..Default::default()
        },
    )
    .map_err(|e| error(format!("Invalid FBX: {}", e.description)))?;
    if !scene.anim_curves.is_empty() {
        return Err(error("Animated FBX geometry is unsupported"));
    }
    let mut raw = RawMesh::default();
    for (mesh, node) in scene
        .meshes
        .iter()
        .flat_map(|mesh| mesh.element.instances.iter().map(move |node| (mesh, node)))
    {
        if !mesh.all_deformers.is_empty() {
            return Err(error("Deformed FBX geometry is unsupported"));
        }
        if !mesh.vertex_uv.exists {
            return Err(error("FBX mesh needs UV set 0"));
        }
        if !mesh.vertex_position.exists || !mesh.vertex_normal.exists {
            return Err(error("Invalid FBX mesh positions or normals"));
        }
        counts(mesh.num_vertices, mesh.num_indices)?;
        let indices = mesh
            .num_triangles
            .checked_mul(3)
            .and_then(|n| raw.indices.len().checked_add(n))
            .ok_or_else(|| error("FBX triangle count overflow"))?;
        counts(raw.vertices.len(), indices)?;
        let world = &node.geometry_to_world;
        let det = ufbx::matrix_determinant(world);
        if !det.is_finite() || det == 0.0 {
            return Err(error("Invalid FBX geometry transform"));
        }
        let normals = ufbx::matrix_for_normals(world);
        let mut vertices = HashMap::new();
        let mut corners = Vec::new();
        for &face in &mesh.faces {
            if face.num_indices < 3 {
                return Err(error("FBX mesh contains a point or line"));
            }
            let triangles = ufbx::triangulate_face_vec(&mut corners, mesh, face) as usize;
            for triangle in corners[..triangles * 3].as_chunks::<3>().0 {
                let mut indices = [0; 3];
                for (out, &corner) in indices.iter_mut().zip(triangle) {
                    let i = corner as usize;
                    let key = (
                        mesh.vertex_position.indices[i],
                        mesh.vertex_normal.indices[i],
                        mesh.vertex_uv.indices[i],
                    );
                    *out = match vertices.entry(key) {
                        std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            counts(raw.vertices.len() + 1, raw.indices.len())?;
                            let p = ufbx::transform_position(world, mesh.vertex_position[i]);
                            let n = ufbx::transform_direction(&normals, mesh.vertex_normal[i]);
                            let uv = mesh.vertex_uv[i];
                            let index = raw.vertices.len() as u32;
                            raw.vertices.push(RawVertex {
                                position: [p.x, p.y, p.z],
                                normal: Some([n.x, n.y, n.z]),
                                uv: [uv.x, 1.0 - uv.y],
                            });
                            *e.insert(index)
                        }
                    };
                }
                if det < 0.0 {
                    indices.swap(1, 2);
                }
                raw.indices.extend(indices);
            }
        }
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    #[test]
    fn fbx_converts_centimeters_before_shared_preview_normalization() {
        let raw = super::decode(include_bytes!("../../tests/mvp_t064/z_up_quad.fbx")).unwrap();
        for vertex in raw.vertices {
            let [x, y, z] = vertex.position;
            assert!((x.abs() - 1.0).abs() < 1e-9);
            assert!((y.abs() - 1.0).abs() < 1e-9);
            assert!(z.abs() < 1e-9);
        }
    }
}
