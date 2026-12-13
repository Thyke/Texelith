use super::viewport_runtime::RenderedPreview;
use super::*;
use crate::pbr::{displacement, mesh_index, primitive};
use crate::viewport_resources::ViewportTargetPlan;
use crate::viewport_shared::{MATERIAL_MAPS, PreviewContent, ViewportBindings, ViewportRenderer};
use std::collections::VecDeque;
use std::sync::Weak;
use texelith_core::{DisplacementQuality, MapKind, MeshData, PreviewMesh};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MeshSource {
    BuiltIn(usize),
    Imported([u8; 32]),
}

#[derive(Clone)]
pub(super) struct CachedMesh {
    key: (MeshSource, Option<DisplacementQuality>),
    buffers: [Lease; 3],
    index_count: u32,
    pub(super) weld_count: u32,
    uv_spacing: f32,
    bytes: u64,
}

impl CachedMesh {
    pub(super) fn draw(&self) -> (&wgpu::Buffer, &wgpu::Buffer, u32) {
        (
            self.buffers[0].buffer(),
            self.buffers[1].buffer(),
            self.index_count,
        )
    }

    pub(super) fn welds(&self) -> Option<&wgpu::Buffer> {
        (self.weld_count > 0).then(|| self.buffers[2].buffer())
    }
}

#[derive(Default)]
pub(super) struct MeshCache {
    entries: VecDeque<CachedMesh>,
    imported: Option<(Weak<MeshData>, [u8; 32])>,
}

impl MeshCache {
    pub(super) fn evict_oldest(&mut self) -> bool {
        self.entries.pop_front().is_some()
    }
}

impl Runtime {
    fn prepare_preview_mesh(
        &mut self,
        work: &Work,
        quality: Option<DisplacementQuality>,
    ) -> Result<CachedMesh> {
        let request = work.preview.as_ref().expect("preview work");
        let imported = match &request.content {
            PreviewContent::Mesh { mesh, .. } => Some(mesh),
            _ => None,
        };
        let source = if let Some(mesh) = imported {
            let weak = Arc::downgrade(mesh);
            let hash = match &self.preview_meshes.imported {
                Some((previous, hash)) if previous.ptr_eq(&weak) => *hash,
                _ => mesh.content_hash(),
            };
            self.preview_meshes.imported = Some((weak, hash));
            MeshSource::Imported(hash)
        } else {
            MeshSource::BuiltIn(mesh_index(&request.view.mesh)?)
        };
        let key = (source, quality);
        if let Some(index) = self
            .preview_meshes
            .entries
            .iter()
            .position(|mesh| mesh.key == key)
        {
            let mesh = self
                .preview_meshes
                .entries
                .remove(index)
                .expect("cached mesh");
            self.preview_meshes.entries.push_back(mesh.clone());
            return Ok(mesh);
        }
        let mesh = match (imported, quality) {
            (Some(mesh), Some(quality)) => displacement::subdivide(mesh, quality),
            (Some(mesh), None) => (**mesh).clone(),
            (None, Some(quality)) => displacement::primitive(&request.view.mesh, quality),
            (None, None) => primitive(&request.view.mesh)?,
        };
        let weld =
            quality.is_some() && (imported.is_some() || request.view.mesh != PreviewMesh::Plane);
        let uv_spacing = quality.map_or(0., |_| displacement::uv_spacing(&mesh));
        let mesh = displacement::pack(mesh, weld);
        let data: [&[u8]; 3] = [
            bytemuck::cast_slice(&mesh.vertices),
            bytemuck::cast_slice(&mesh.indices),
            bytemuck::cast_slice(&mesh.seams),
        ];
        let bytes: u64 = data.iter().map(|bytes| bytes.len() as u64).sum();
        // Keep recent qualities/shapes without reserving all Ultra variants.
        const CACHE_BYTES: u64 = 160 * 1024 * 1024;
        let mut used = self
            .preview_meshes
            .entries
            .iter()
            .map(|mesh| mesh.bytes)
            .sum::<u64>();
        while bytes <= CACHE_BYTES && used + bytes > CACHE_BYTES {
            let Some(oldest) = self.preview_meshes.entries.pop_front() else {
                break;
            };
            used -= oldest.bytes;
        }
        let mut descriptions = data
            .map(|data| AllocationDesc::Buffer {
                bytes: data.len() as u64,
            })
            .to_vec();
        descriptions.push(AllocationDesc::Staging { bytes });
        let leases = self.allocate(&descriptions)?;
        if !self.current(work) {
            return Err(Failure::Cancelled);
        }
        for (lease, bytes) in leases.iter().zip(data) {
            self.queue.write_buffer(lease.buffer(), 0, bytes);
        }
        let encoder = self.device.create_command_encoder(&Default::default());
        let (_, done, _) = self.submit(encoder, &leases)?;
        self.wait(&done)?;
        let cached = CachedMesh {
            key,
            buffers: std::array::from_fn(|i| leases[i].clone()),
            index_count: mesh.indices.len() as u32,
            weld_count: mesh.seams[0][0],
            uv_spacing,
            bytes,
        };
        if bytes <= CACHE_BYTES {
            self.preview_meshes.entries.push_back(cached.clone());
        }
        Ok(cached)
    }

    pub(super) fn render_pbr(&mut self, work: &Work) -> Result<RenderedPreview> {
        let request = work.preview.as_ref().expect("preview work");
        let (settings, environment, environment_exposure) = match &request.content {
            PreviewContent::Pbr(settings) => (*settings, None, 0.0),
            PreviewContent::Ibl {
                settings,
                environment,
                exposure,
            } => (*settings, Some(environment.clone()), *exposure),
            PreviewContent::Mesh {
                settings,
                environment,
                exposure,
                ..
            } => (*settings, environment.clone(), *exposure),
            _ => unreachable!("lit request"),
        };
        let plan = ViewportTargetPlan::new(request.extent.width, request.extent.height)?;
        let displacement = request.view.displacement;
        let height = request.material.outputs.get(&MapKind::Height);
        let quality = (displacement.enabled && displacement.strength > 0.0 && height.is_some())
            .then_some(displacement.quality);
        self.viewport_reservation = None;
        self.viewport_bytes = 0;
        self.shared.lock().unwrap().viewport_reserved_bytes = 0;
        let environment = environment
            .map(|e| self.environment(work, &e))
            .transpose()?;
        self.device
            .poll(wgpu::PollType::Poll)
            .map_err(|e| GpuError(e.to_string()))?;
        let mesh = self.prepare_preview_mesh(work, quality)?;
        let mut descriptions = plan.allocations().to_vec();
        descriptions.extend([
            AllocationDesc::Buffer {
                bytes: crate::pbr::SCENE_BYTES,
            },
            AllocationDesc::Buffer { bytes: 64 },
            AllocationDesc::Buffer { bytes: 64 },
        ]);
        let mut map_indices = [None; 6];
        let mut staging_bytes = crate::pbr::SCENE_BYTES + 128;
        let mut material_maps = MATERIAL_MAPS;
        if settings.inspect == Some(MapKind::Mask) {
            material_maps[4] = MapKind::Mask;
        }
        for (i, kind) in material_maps.iter().enumerate() {
            if !request.material.outputs.contains_key(kind) {
                let desc = AllocationDesc::Texture {
                    extent: Extent {
                        width: 1,
                        height: 1,
                    },
                    format: if i < 2 {
                        wgpu::TextureFormat::Rgba16Float
                    } else {
                        wgpu::TextureFormat::R32Float
                    },
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                };
                staging_bytes += desc.byte_len()?;
                map_indices[i] = Some(descriptions.len());
                descriptions.push(desc);
            }
        }
        descriptions.push(AllocationDesc::Staging {
            bytes: staging_bytes,
        });
        let actual: u64 = descriptions
            .iter()
            .map(|d| d.byte_len())
            .collect::<std::result::Result<Vec<_>, _>>()?
            .iter()
            .sum::<u64>()
            + mesh.bytes;
        let reserved = self.shared.lock().unwrap().reservations.viewport_bytes;
        if reserved > actual {
            descriptions.push(AllocationDesc::Staging {
                bytes: reserved - actual,
            });
        }
        // Admit while every old resource remains reachable by normal pool eviction.
        let mut leases = self.allocate(&descriptions)?;
        if !self.current(work) {
            return Err(Failure::Cancelled);
        }
        let maps: [Lease; 6] = std::array::from_fn(|i| match map_indices[i] {
            Some(index) => leases[index].clone(),
            None => request.material.outputs[&material_maps[i]]
                .0
                .lease
                .as_ref()
                .expect("material lease")
                .clone(),
        });
        for (i, index) in map_indices.iter().enumerate() {
            if let Some(index) = index {
                let (bytes, count) = fallback(i);
                self.queue.write_texture(
                    leases[*index].texture().as_image_copy(),
                    &bytes[..count],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(count as u32),
                        rows_per_image: Some(1),
                    },
                    size(Extent {
                        width: 1,
                        height: 1,
                    }),
                );
            }
        }
        let maps = self.filtered_material(work, maps)?;
        if self.viewport.is_none() {
            self.viewport = Some(ViewportRenderer::new(&self.device));
        }
        let key = std::array::from_fn(|i| {
            if i < 6 {
                leases[i].0.id
            } else if i < 9 {
                mesh.buffers[i - 6].0.id
            } else {
                maps[i - 9].0.id
            }
        });
        // The Plane preview follows the project's plane size; imported models
        // and other shapes keep their own scale.
        let plane_scale = if matches!(request.content, PreviewContent::Mesh { .. }) {
            1.0
        } else {
            request.view.plane_scale()
        };
        // Compile before taking the shared resource pool lock.
        let two_sided = request.view.setup.double_sided.then(|| {
            let viewport = self.viewport.as_ref().expect("viewport");
            if environment.is_some() {
                viewport.two_sided_ibl_pipeline(&self.device).clone()
            } else {
                viewport.two_sided_pipeline(&self.device).clone()
            }
        });
        if environment.is_none() {
            let viewport = self.viewport.as_ref().expect("viewport");
            viewport.direct_pipeline(&self.device);
            self.pool
                .lock()
                .unwrap()
                .backing
                .pbr_bindings
                .entry(key)
                .or_insert_with(|| {
                    viewport.prepare_displaced_pbr(
                        &self.device,
                        ViewportBindings {
                            hdr: leases[0].view(),
                            depth: leases[1].view(),
                            display: leases[2].view(),
                            scene_uniform: leases[3].buffer(),
                            material_uniform: leases[4].buffer(),
                            object_uniform: leases[5].buffer(),
                            material: std::array::from_fn(|i| maps[i].view()),
                            extent: plan.extent,
                        },
                        mesh.draw(),
                        mesh.welds(),
                    )
                });
        }
        let mut scene = settings.scene(request.view.camera, &request.view.light, plan.extent);
        scene[3][0] = environment_exposure;
        self.queue
            .write_buffer(leases[3].buffer(), 0, bytemuck::cast_slice(&scene));
        let mut material = settings.material(request.material.normal_convention);
        material[3] = crate::compare::tile_uniform(request.view.tiles, plane_scale);
        let mut pom = request.view.pom;
        pom.enabled &= quality.is_none();
        material[2] = settings.surface.uniform(pom, height.is_some());
        if quality.is_some() {
            material[1][2] = displacement.strength;
            material[1][3] = displacement.midlevel;
            // POM is inactive. Use its midlevel lane for the geometry UV spacing.
            material[2][1] = mesh.uv_spacing;
            if request.view.mesh == PreviewMesh::Plane
                && !matches!(request.content, PreviewContent::Mesh { .. })
                && request.view.tiles.count == 1
                && !request.view.tiles.random_rotation
            {
                // A single plane ends here. Tiling previews keep periodic heights.
                material[2][3] = 0.02;
            }
        }
        self.queue
            .write_buffer(leases[4].buffer(), 0, bytemuck::cast_slice(&material));
        // Scale the plane across its surface only: displacement keeps its
        // real-world height.
        let object: [f32; 16] = [
            plane_scale,
            0.,
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            0.,
            plane_scale,
            0.,
            0.,
            0.,
            0.,
            1.,
        ];
        self.queue
            .write_buffer(leases[5].buffer(), 0, bytemuck::cast_slice(&object));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("T-065 shared-device PBR"),
            });
        if let Some(env) = &environment {
            self.encode_ibl(
                &mut encoder,
                (&leases, &maps, env),
                key,
                plan.extent,
                &mesh,
                two_sided.as_ref(),
            );
        } else {
            self.pool.lock().unwrap().backing.pbr_bindings[&key].encode_with(
                &mut encoder,
                mesh.weld_count,
                two_sided.as_ref(),
            );
        }
        if let Some(env) = environment {
            leases.extend(env);
        }
        leases.extend(maps);
        leases.extend(mesh.buffers);
        let (_, done, _) = self.submit(encoder, &leases)?;
        self.shared.lock().unwrap().compute_submissions += 1;
        self.wait(&done)?;
        if !self.current(work) {
            return Err(Failure::Cancelled);
        }
        let depth = settings.pick_depth.then(|| {
            (
                leases[1].clone(),
                crate::mesh_maps::projection_camera_with_fov(
                    request.view.camera,
                    plan.extent,
                    settings.vertical_fov,
                ),
            )
        });
        Ok(RenderedPreview {
            display: leases[2].clone(),
            depth,
        })
    }
}
fn fallback(index: usize) -> ([u8; 8], usize) {
    let mut bytes = [0; 8];
    if index < 2 {
        let rgba: [u16; 4] = if index == 0 {
            [0x3800, 0x3800, 0x3800, 0x3c00]
        } else {
            [0, 0, 0x3c00, 0x3c00]
        };
        for (out, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(rgba) {
            out.copy_from_slice(&value.to_le_bytes());
        }
        (bytes, 8)
    } else {
        let value: f32 = match index {
            2 | 4 => 1.0,
            3 => 0.0,
            _ => 0.5,
        };
        bytes[..4].copy_from_slice(&value.to_le_bytes());
        (bytes, 4)
    }
}
