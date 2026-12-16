use super::viewport_runtime::RenderedPreview;
use super::*;
use crate::pbr::{displacement, mesh_index, primitive, shadow};
use crate::viewport_resources::ViewportTargetPlan;
use crate::viewport_shared::{
    MATERIAL_MAPS, PbrPasses, PreviewContent, ViewportBindings, ViewportRenderer,
};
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
    bounds: shadow::Bounds,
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
    shadow: Option<ShadowMap>,
}

impl MeshCache {
    pub(super) fn evict_oldest(&mut self) -> bool {
        self.shadow.take().is_some() || self.entries.pop_front().is_some()
    }
}

type GeometryMaterial = (Weak<CompletedMaterial>, [[f32; 4]; 3]);

#[derive(Clone)]
struct ShadowMap {
    buffers: [Lease; 2], // depth texture, light projection uniform
    mesh: (MeshSource, Option<DisplacementQuality>),
    uniform: [[f32; 4]; 5],
    displaced: Option<GeometryMaterial>,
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
        let bounds = shadow::Bounds::of(&mesh);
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
            bounds,
        };
        if bytes <= CACHE_BYTES {
            self.preview_meshes.entries.push_back(cached.clone());
        }
        Ok(cached)
    }

    fn prepare_shadow_map(
        &mut self,
        resolution: u32,
        mesh: &CachedMesh,
        uniform: [[f32; 4]; 5],
        displaced: Option<GeometryMaterial>,
    ) -> Result<Option<(ShadowMap, Option<Lease>)>> {
        if let Some(old) = &self.preview_meshes.shadow
            && old.mesh == mesh.key
            && old.buffers[0].texture().width() == resolution
            && old.uniform == uniform
            && match (&old.displaced, &displaced) {
                (None, None) => true,
                (Some((old_bundle, old_material)), Some((new_bundle, new_material))) => {
                    old_bundle.ptr_eq(new_bundle) && old_material == new_material
                }
                _ => false,
            }
        {
            return Ok(Some((old.clone(), None)));
        }
        self.preview_meshes.shadow = None;
        let allocated = self.allocate(&[
            AllocationDesc::Texture {
                extent: Extent {
                    width: resolution,
                    height: resolution,
                },
                format: shadow::FORMAT,
                usage: shadow::USAGE,
            },
            AllocationDesc::Buffer {
                bytes: shadow::UNIFORM_BYTES,
            },
            AllocationDesc::Staging {
                bytes: shadow::UNIFORM_BYTES,
            },
        ]);
        let [depth, buffer, staging] = match allocated {
            Ok(leases) => leases
                .try_into()
                .unwrap_or_else(|_| unreachable!("three shadow leases")),
            Err(Failure::Pool(PoolError::BudgetExceeded { .. })) => return Ok(None),
            Err(error) => return Err(error),
        };
        self.queue
            .write_buffer(buffer.buffer(), 0, bytemuck::cast_slice(&uniform));
        Ok(Some((
            ShadowMap {
                buffers: [depth, buffer],
                mesh: mesh.key,
                uniform,
                displaced,
            },
            Some(staging),
        )))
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
        let hdr_direction = environment.as_ref().and_then(|env| {
            env.shadow_direction(
                settings
                    .environment_rotation
                    .rem_euclid(std::f32::consts::TAU),
            )
        });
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
        // The Plane preview follows the project's plane size and the
        // document's aspect; imported models and other shapes keep their own
        // scale. The UV repeat grows with the plane size only, so a strip
        // keeps square texels.
        let (plane_scale, object_scale) = if matches!(request.content, PreviewContent::Mesh { .. })
        {
            (1.0, [1.0; 3])
        } else {
            (
                request.view.plane_scale(),
                request.view.preview_scale(request.material.extent),
            )
        };
        // Compile before taking the shared resource pool lock.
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
        let resolution = settings.shadow_resolution.pixels();
        let light_dir = hdr_direction.unwrap_or([scene[2][0], scene[2][1], scene[2][2]]);
        let shadow = if request.view.mode == texelith_core::ViewMode::ThreeD
            && settings.inspect.is_none()
            && !settings.checker
            && scene[2][3] > 0.0
            && settings.shadow_strength > 0.0
            && shadow::supported(&self.device, resolution, environment.is_some())
        {
            let relief = if quality.is_some() {
                match self.preview_height_range(work, &maps[5]) {
                    Ok([lo, hi]) if lo.is_finite() && hi.is_finite() => Some(
                        displacement.strength
                            * (lo - displacement.midlevel)
                                .abs()
                                .max((hi - displacement.midlevel).abs()),
                    ),
                    Ok(_) | Err(Failure::Pool(PoolError::BudgetExceeded { .. })) => None,
                    Err(error) => return Err(error),
                }
            } else {
                Some(0.0)
            };
            if let Some(mut uniform) = relief.and_then(|relief| {
                mesh.bounds
                    .shadow_uniform(light_dir, object_scale, relief, resolution)
            }) {
                uniform[4][2] = settings.shadow_strength;
                let displaced = quality.map(|_| {
                    let geometry = [
                        [material[1][2], material[1][3], 0.0, 0.0],
                        material[2],
                        material[3],
                    ];
                    (Arc::downgrade(&request.material), geometry)
                });
                self.prepare_shadow_map(resolution, &mesh, uniform, displaced)?
            } else {
                None
            }
        } else {
            None
        };
        let viewport = self.viewport.as_ref().expect("viewport");
        let prepared_shadow = shadow.as_ref().map(|(shadow, staging)| {
            scene[2][..3].copy_from_slice(&light_dir);
            scene[6][3] = settings.shadow_softness;
            let ground = light_dir[1] > 0.0
                && (request.view.mesh != PreviewMesh::Plane
                    || matches!(request.content, PreviewContent::Mesh { .. }));
            viewport.prepare_shadow(
                &self.device,
                shadow.buffers[0].view(),
                shadow.buffers[1].buffer(),
                crate::viewport_shared::ShadowDraw {
                    ibl: environment.is_some(),
                    double_sided: request.view.setup.double_sided,
                    ground,
                    update: staging.is_some(),
                },
            )
        });
        let two_sided = (prepared_shadow.is_none() && request.view.setup.double_sided).then(|| {
            if environment.is_some() {
                viewport.two_sided_ibl_pipeline(&self.device)
            } else {
                viewport.two_sided_pipeline(&self.device)
            }
        });
        let passes = PbrPasses {
            render: prepared_shadow
                .as_ref()
                .map(|shadow| &shadow.render)
                .or(two_sided),
            shadow: prepared_shadow.as_ref(),
        };
        self.queue
            .write_buffer(leases[3].buffer(), 0, bytemuck::cast_slice(&scene));
        self.queue
            .write_buffer(leases[4].buffer(), 0, bytemuck::cast_slice(&material));
        // Scale the plane across its surface only: displacement keeps its
        // real-world height.
        let object: [f32; 16] = [
            object_scale[0],
            0.,
            0.,
            0.,
            0.,
            object_scale[1],
            0.,
            0.,
            0.,
            0.,
            object_scale[2],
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
                passes,
            );
        } else {
            self.pool.lock().unwrap().backing.pbr_bindings[&key].encode_with(
                &mut encoder,
                mesh.weld_count,
                passes,
            );
        }
        if let Some(env) = environment {
            leases.extend(env);
        }
        leases.extend(maps);
        leases.extend(mesh.buffers);
        if let Some((shadow, staging)) = &shadow {
            leases.extend(shadow.buffers.iter().cloned());
            leases.extend(staging.iter().cloned());
        }
        let (_, done, _) = self.submit(encoder, &leases)?;
        self.shared.lock().unwrap().compute_submissions += 1;
        self.wait(&done)?;
        if let Some((shadow, Some(_))) = shadow {
            self.preview_meshes.shadow = Some(shadow);
        }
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
