//! UV0 rasterization, directional visibility, and island padding.
mod geometry;
pub(crate) mod projection;
pub(crate) use projection::point_at_depth;
pub use projection::{
    island_ids, pick_island, pick_surface_uv, projection_camera, projection_camera_with_fov,
};

use crate::GpuError;
use bytemuck::{Pod, Zeroable};
use std::{sync::Arc, time::Duration};
use texelith_core::{Extent, MeshMapKey, ModelGeometry};
use wgpu::util::DeviceExt;
use wgpu::*;

const FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const LAYERS: u32 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshMap {
    Position,
    Normal,
    Tangent,
    Curvature,
    Ao,
    Id,
    Coverage,
    GeometricNormal,
    /// Original coverage only. R stores low 10 bits plus one, G the high bits.
    Island,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BakeProgress {
    pub completed: u32,
    pub total: u32,
    pub cache_hit: bool,
}

#[derive(Clone, Debug)]
pub enum ModelBakeStatus {
    Baking(BakeProgress),
    Ready { elapsed: Duration, cache_hit: bool },
    Failed(String),
    Cancelled,
}

pub(crate) struct BakeRequest {
    pub key: MeshMapKey,
    pub geometry: Arc<ModelGeometry>,
    pub imports: Arc<ImportedMeshMaps>,
    pub serial: u64,
}

pub struct BakedMeshMaps {
    texture: Texture,
    triangles: Buffer,
    count: u32,
}

impl BakedMeshMaps {
    pub fn texture(&self) -> &Texture {
        &self.texture
    }

    pub fn view(&self, map: MeshMap) -> TextureView {
        view_layer(&self.texture, map as u32)
    }
}

#[derive(Default)]
pub struct MeshBakeCache {
    entry: Option<(MeshMapKey, Arc<BakedMeshMaps>)>,
}

impl MeshBakeCache {
    pub(crate) fn paint_mesh(&self, hash: [u8; 32]) -> Option<Arc<BakedMeshMaps>> {
        let (key, maps) = self.entry.as_ref()?;
        (key.mesh_hash == hash).then(|| maps.clone())
    }

    pub fn get(&self, key: MeshMapKey) -> Option<Arc<BakedMeshMaps>> {
        let (cached, maps) = self.entry.as_ref()?;
        (*cached == key).then(|| Arc::clone(maps))
    }

    pub fn clear(&mut self) {
        self.entry = None;
    }

    /// Blocks the calling GPU worker, reporting progress at submission fences.
    /// Returning false from the callback cancels without publishing the result.
    pub fn bake(
        &mut self,
        device: &Device,
        queue: &Queue,
        key: MeshMapKey,
        geometry: &ModelGeometry,
        imports: &ImportedMeshMaps,
        mut progress: impl FnMut(BakeProgress) -> bool,
    ) -> Result<Arc<BakedMeshMaps>, GpuError> {
        key.validate()?;
        imports.validate(key)?;
        if geometry.content_hash() != key.mesh_hash {
            return Err(GpuError("mesh geometry differs from bake key".into()));
        }
        if let Some(maps) = self.get(key) {
            if progress(BakeProgress {
                completed: 1,
                total: 1,
                cache_hit: true,
            }) {
                return Ok(maps);
            }
            return Err(cancelled());
        }
        let maps = Arc::new(bake(device, queue, key, geometry, imports, &mut progress)?);
        self.entry = Some((key, Arc::clone(&maps)));
        Ok(maps)
    }
}

/// Imported planes are linear RGBA8 at the authored extent. Object-space
/// normals use RGB map encoding. Curvature uses red for edges, green for cavities.
#[derive(Clone, Default, Debug)]
pub struct ImportedMeshMaps {
    pub normal: Option<texelith_core::MeshMapImage>,
    pub curvature: Option<texelith_core::MeshMapImage>,
    pub ao: Option<texelith_core::MeshMapImage>,
    pub id: Option<texelith_core::MeshMapImage>,
}

impl ImportedMeshMaps {
    fn planes(&self) -> [(MeshMap, Option<&texelith_core::MeshMapImage>); 4] {
        [
            (MeshMap::Normal, self.normal.as_ref()),
            (MeshMap::Curvature, self.curvature.as_ref()),
            (MeshMap::Ao, self.ao.as_ref()),
            (MeshMap::Id, self.id.as_ref()),
        ]
    }

    fn validate(&self, key: MeshMapKey) -> Result<(), GpuError> {
        for ((_, plane), hash) in self.planes().into_iter().zip(key.imports) {
            if plane.map(|plane| plane.content_hash) != hash
                || plane.is_some_and(|plane| {
                    plane.extent != key.extent
                        || plane.rgba8.len()
                            != 4 * key.extent.width as usize * key.extent.height as usize
                })
            {
                return Err(GpuError("mesh map differs from bake key".into()));
            }
        }
        Ok(())
    }
}

fn cancelled() -> GpuError {
    GpuError("Mesh map bake cancelled".into())
}

fn report(
    progress: &mut impl FnMut(BakeProgress) -> bool,
    completed: u32,
    total: u32,
) -> Result<(), GpuError> {
    if progress(BakeProgress {
        completed,
        total,
        cache_hit: false,
    }) {
        Ok(())
    } else {
        Err(cancelled())
    }
}

/// Peak texture and buffer payloads, including uploads used during the bake.
pub fn bake_bytes(key: MeshMapKey, triangles: usize) -> u64 {
    let pixels = u64::from(key.extent.width) * u64::from(key.extent.height);
    let shadow_pixels = u64::from(key.settings.shadow_size).pow(2);
    let geometry_bytes = triangles as u64 * std::mem::size_of::<geometry::Triangle>() as u64;
    pixels * (32 + 4 + 8 + 8 * u64::from(LAYERS) + 8)
        + shadow_pixels * 4 * u64::from(key.settings.ao_samples)
        + 2 * geometry_bytes
        + 32 * 1024
}

pub(crate) fn retained_bytes(extent: Extent, triangles: usize) -> u64 {
    u64::from(extent.width) * u64::from(extent.height) * 8 * u64::from(LAYERS)
        + triangles as u64 * std::mem::size_of::<geometry::Triangle>() as u64
}

fn size(extent: Extent, depth_or_array_layers: u32) -> Extent3d {
    Extent3d {
        width: extent.width,
        height: extent.height,
        depth_or_array_layers,
    }
}

fn texture(
    device: &Device,
    label: &'static str,
    extent: Extent,
    layers: u32,
    format: TextureFormat,
    usage: TextureUsages,
) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: size(extent, layers),
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn view_layer(texture: &Texture, layer: u32) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2),
        base_array_layer: layer,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

fn view_array(texture: &Texture) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

fn buffer<T: Pod>(device: &Device, values: &[T], usage: BufferUsages) -> Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh map bake"),
        contents: bytemuck::cast_slice(values),
        usage,
    })
}

fn shader(device: &Device, source: &'static str) -> ShaderModule {
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some("mesh map bake"),
        source: ShaderSource::Wgsl(source.into()),
    })
}

fn render_pipeline(device: &Device, shader: &ShaderModule, entry: &'static str) -> RenderPipeline {
    let uv = entry == "uv_vertex";
    let targets = [const {
        Some(ColorTargetState {
            format: FORMAT,
            blend: None,
            write_mask: ColorWrites::ALL,
        })
    }; 4];
    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some(if uv {
            "mesh UV raster"
        } else {
            "mesh directional depth"
        }),
        layout: None,
        vertex: VertexState {
            module: shader,
            entry_point: Some(entry),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: uv.then_some(FragmentState {
            module: shader,
            entry_point: Some("uv_fragment"),
            targets: &targets,
            compilation_options: Default::default(),
        }),
        primitive: PrimitiveState {
            cull_mode: (entry == "projection_vertex").then_some(Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn compute_pipeline(
    device: &Device,
    shader: &ShaderModule,
    entry_point: &'static str,
) -> ComputePipeline {
    device.create_compute_pipeline(&ComputePipelineDescriptor {
        label: Some(entry_point),
        layout: None,
        module: shader,
        entry_point: Some(entry_point),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn bind(
    device: &Device,
    layout: &BindGroupLayout,
    entries: &[(u32, BindingResource<'_>)],
) -> BindGroup {
    let entries: Vec<_> = entries
        .iter()
        .map(|(binding, resource)| BindGroupEntry {
            binding: *binding,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("mesh map bake"),
        layout,
        entries: &entries,
    })
}

fn draw(
    encoder: &mut CommandEncoder,
    pipeline: &RenderPipeline,
    group: &BindGroup,
    attachments: &[Option<RenderPassColorAttachment<'_>>],
    depth: &TextureView,
    vertices: u32,
) {
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        color_attachments: attachments,
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(1.),
                store: StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..vertices, 0..1);
}

fn dispatch(
    encoder: &mut CommandEncoder,
    pipeline: &ComputePipeline,
    group: &BindGroup,
    extent: Extent,
) {
    let mut pass = encoder.begin_compute_pass(&Default::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(extent.width.div_ceil(8), extent.height.div_ceil(8), 1);
}

fn submit(device: &Device, queue: &Queue, encoder: CommandEncoder) -> Result<(), GpuError> {
    let index = queue.submit([encoder.finish()]);
    device
        .poll(PollType::Wait {
            submission_index: Some(index),
            timeout: Some(Duration::from_secs(30)),
        })
        .map_err(|error| GpuError(error.to_string()))?;
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Camera {
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
}

fn directions(samples: u32) -> Vec<Camera> {
    let angular_step = std::f32::consts::PI * (3. - 5.0_f32.sqrt());
    (0..samples)
        .map(|i| {
            let y = 1. - 2. * (i as f32 + 0.5) / samples as f32;
            let r = (1. - y * y).sqrt();
            let (sin, cos) = (i as f32 * angular_step).sin_cos();
            let toward_light = [cos * r, y, sin * r];
            let right = geometry::unit(geometry::cross([0., 1., 0.], toward_light));
            let up = geometry::cross(toward_light, right);
            // The importer fits all positions in [-1, 1] on the longest axis.
            let fit = 0.56;
            let axis = |v: [f32; 3]| [v[0] * fit, v[1] * fit, v[2] * fit, 0.];
            Camera {
                right: axis(right),
                up: axis(up),
                forward: [
                    toward_light[0] * -fit * 0.5,
                    y * -fit * 0.5,
                    toward_light[2] * -fit * 0.5,
                    0.5,
                ],
            }
        })
        .collect()
}

fn encode_uv(
    device: &Device,
    encoder: &mut CommandEncoder,
    uv_pipeline: &RenderPipeline,
    triangles: &Buffer,
    count: u32,
    extent: Extent,
) -> [TextureView; 4] {
    let target: [Texture; 4] = std::array::from_fn(|_| {
        texture(
            device,
            "UV geometry",
            extent,
            1,
            FORMAT,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        )
    });
    let uv_depth = texture(
        device,
        "UV overlap depth",
        extent,
        1,
        DEPTH,
        TextureUsages::RENDER_ATTACHMENT,
    );
    let target = target.map(|tex| tex.create_view(&Default::default()));
    let uv_size = Camera {
        right: [extent.width as f32, extent.height as f32, 0., 0.],
        ..Camera::zeroed()
    };
    let uv_size = buffer(device, &[uv_size], BufferUsages::UNIFORM);
    let uv_bindings = bind(
        device,
        &uv_pipeline.get_bind_group_layout(0),
        &[
            (0, triangles.as_entire_binding()),
            (1, uv_size.as_entire_binding()),
        ],
    );
    let attachments = target.each_ref().map(|view| {
        Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            },
        })
    });
    draw(
        encoder,
        uv_pipeline,
        &uv_bindings,
        &attachments,
        &uv_depth.create_view(&Default::default()),
        count * 6,
    );
    target
}

fn bake(
    device: &Device,
    queue: &Queue,
    key: MeshMapKey,
    geometry: &ModelGeometry,
    imports: &ImportedMeshMaps,
    progress: &mut impl FnMut(BakeProgress) -> bool,
) -> Result<BakedMeshMaps, GpuError> {
    let extent = key.extent;
    let settings = key.settings;
    let total = settings.ao_samples + 2;
    report(progress, 0, total)?;
    let triangles = geometry::triangles(geometry)?;
    let count = triangles.len() as u32;
    let triangles = buffer(device, &triangles, BufferUsages::STORAGE);
    let raster = shader(device, include_str!("raster.wgsl"));
    let uv_pipeline = render_pipeline(device, &raster, "uv_vertex");
    let shadow_pipeline = render_pipeline(device, &raster, "depth_vertex");
    let mut encoder = device.create_command_encoder(&Default::default());
    let target = encode_uv(
        device,
        &mut encoder,
        &uv_pipeline,
        &triangles,
        count,
        extent,
    );
    submit(device, queue, encoder)?;
    report(progress, 1, total)?;

    let cameras = directions(settings.ao_samples);
    let shadow_extent = Extent {
        width: settings.shadow_size,
        height: settings.shadow_size,
    };
    let shadows = texture(
        device,
        "mesh directional depth array",
        shadow_extent,
        settings.ao_samples,
        DEPTH,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
    );
    let shadow_layout = shadow_pipeline.get_bind_group_layout(0);
    for (batch, directions) in cameras.chunks(8).enumerate() {
        let mut encoder = device.create_command_encoder(&Default::default());
        for (offset, camera) in directions.iter().enumerate() {
            let layer = (batch * 8 + offset) as u32;
            let camera = buffer(device, &[*camera], BufferUsages::UNIFORM);
            let bindings = bind(
                device,
                &shadow_layout,
                &[
                    (0, triangles.as_entire_binding()),
                    (1, camera.as_entire_binding()),
                ],
            );
            draw(
                &mut encoder,
                &shadow_pipeline,
                &bindings,
                &[],
                &view_layer(&shadows, layer),
                count * 3,
            );
        }
        submit(device, queue, encoder)?;
        report(progress, 1 + (batch * 8 + directions.len()) as u32, total)?;
    }
    let mut encoder = device.create_command_encoder(&Default::default());
    let seeds = padding(device, &mut encoder, &target[0], extent, settings.padding);
    let camera_storage = buffer(device, &cameras, BufferUsages::STORAGE);
    let maps = texture(
        device,
        "UV mesh maps",
        extent,
        LAYERS,
        FORMAT,
        TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC,
    );
    let shader = shader(device, include_str!("maps.wgsl"));
    let assemble = compute_pipeline(device, &shader, "main");
    let group = bind(
        device,
        &assemble.get_bind_group_layout(0),
        &[
            (0, BindingResource::TextureView(&target[0])),
            (1, BindingResource::TextureView(&target[1])),
            (2, BindingResource::TextureView(&target[2])),
            (3, BindingResource::TextureView(&target[3])),
            (4, BindingResource::TextureView(&seeds)),
            (5, BindingResource::TextureView(&view_array(&shadows))),
            (6, camera_storage.as_entire_binding()),
            (7, BindingResource::TextureView(&view_array(&maps))),
        ],
    );
    dispatch(&mut encoder, &assemble, &group, extent);
    submit(device, queue, encoder)?;
    for (map, plane) in imports.planes() {
        if let Some(plane) = plane {
            let mut encoder = device.create_command_encoder(&Default::default());
            import_plane(device, queue, &mut encoder, plane, map, &seeds, &maps);
            submit(device, queue, encoder)?;
        }
    }
    report(progress, total, total)?;
    Ok(BakedMeshMaps {
        texture: maps,
        triangles,
        count,
    })
}

fn padding(
    device: &Device,
    encoder: &mut CommandEncoder,
    positions: &TextureView,
    extent: Extent,
    radius: u32,
) -> TextureView {
    let shader = shader(device, include_str!("padding.wgsl"));
    let seed = compute_pipeline(device, &shader, "seed");
    let propagate = compute_pipeline(device, &shader, "propagate");
    let buffers: [TextureView; 2] = std::array::from_fn(|_| {
        texture(
            device,
            "UV padding seeds",
            extent,
            1,
            TextureFormat::R32Uint,
            TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default())
    });
    let group = bind(
        device,
        &seed.get_bind_group_layout(0),
        &[
            (0, BindingResource::TextureView(positions)),
            (2, BindingResource::TextureView(&buffers[0])),
        ],
    );
    dispatch(encoder, &seed, &group, extent);
    let mut from = 0usize;
    if radius > 0 {
        let mut stride = 1 << radius.ilog2();
        loop {
            let params = buffer(device, &[[stride, radius, 0, 0]], BufferUsages::UNIFORM);
            let group = bind(
                device,
                &propagate.get_bind_group_layout(0),
                &[
                    (1, BindingResource::TextureView(&buffers[from])),
                    (2, BindingResource::TextureView(&buffers[1 - from])),
                    (3, params.as_entire_binding()),
                ],
            );
            dispatch(encoder, &propagate, &group, extent);
            from = 1 - from;
            if stride == 1 {
                break;
            }
            stride /= 2;
        }
    }
    buffers[from].clone()
}

fn import_plane(
    device: &Device,
    queue: &Queue,
    encoder: &mut CommandEncoder,
    plane: &texelith_core::MeshMapImage,
    map: MeshMap,
    seeds: &TextureView,
    maps: &Texture,
) {
    let source = texture(
        device,
        "imported mesh map",
        plane.extent,
        1,
        TextureFormat::Rgba8Unorm,
        TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
    );
    queue.write_texture(
        TexelCopyTextureInfo {
            texture: &source,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        &plane.rgba8,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(plane.extent.width * 4),
            rows_per_image: Some(plane.extent.height),
        },
        size(plane.extent, 1),
    );
    let shader = shader(device, include_str!("import.wgsl"));
    let pipeline = compute_pipeline(device, &shader, "main");
    let params = buffer(
        device,
        &[[u32::from(map == MeshMap::Normal), 0, 0, 0]],
        BufferUsages::UNIFORM,
    );
    let bindings = bind(
        device,
        &pipeline.get_bind_group_layout(0),
        &[
            (
                0,
                BindingResource::TextureView(&source.create_view(&Default::default())),
            ),
            (1, BindingResource::TextureView(seeds)),
            (
                2,
                BindingResource::TextureView(&view_layer(maps, map as u32)),
            ),
            (3, params.as_entire_binding()),
        ],
    );
    dispatch(encoder, &pipeline, &bindings, plane.extent);
}
