use super::*;
use crate::paint_mask::Segment;
use texelith_core::{BrushStroke, MaskMode, MeshData, ProjectedFootprint, ProjectionCamera};

const SEGMENTS_PER_BATCH: usize = 64;
const NEAR: f64 = 0.01;
const FAR: f64 = 2_000_000.;
const DEPTH_SCALE: f32 = (FAR / (FAR - NEAR)) as f32;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

/// Matches the perspective and clip planes in the PBR vertex shader.
pub fn projection_camera(camera: texelith_core::Camera, viewport: Extent) -> ProjectionCamera {
    projection_camera_with_fov(camera, viewport, 45.)
}

/// Projection used by the rendered viewport and its screen-space tools.
pub fn projection_camera_with_fov(
    camera: texelith_core::Camera,
    viewport: Extent,
    vertical_fov: f32,
) -> ProjectionCamera {
    let (s, c) = camera.yaw.sin_cos();
    let (t, u) = camera.pitch.clamp(-1.56, 1.56).sin_cos();
    let back = [s * u, t, c * u];
    let right = [c, 0., -s];
    let up = geometry::cross(back, right);
    let eye = std::array::from_fn(|i| {
        camera.target[i].clamp(-1e6, 1e6) + back[i] * camera.distance.clamp(0.01, 1e6)
    });
    let row = |axis: [f32; 3], scale: f32, offset: f32| {
        let [x, y, z] = axis.map(|v| v * scale);
        [x, y, z, offset - dot([x, y, z], eye)]
    };
    let aspect = viewport.width as f32 / viewport.height as f32;
    let fov = 1.0 / (vertical_fov.to_radians() * 0.5).tan();
    let forward = back.map(|v| -v);
    ProjectionCamera {
        clip_rows: [
            row(right, fov / aspect, 0.),
            row(up, fov, 0.),
            row(forward, DEPTH_SCALE, -(NEAR as f32) * DEPTH_SCALE),
            row(forward, 1., 0.),
        ],
        eye,
        viewport,
    }
}

/// Convert a sample of the visible depth buffer into a world-space surface point.
pub(crate) fn point_at_depth(
    camera: ProjectionCamera,
    uv: [f32; 2],
    depth: f32,
) -> Option<[f32; 3]> {
    if !(0.0..1.0).contains(&depth) {
        return None;
    }
    // Perspective depth = far/(far-near) * (1 - near/view_z).
    let distance = (NEAR as f32 * DEPTH_SCALE) / (DEPTH_SCALE - depth);
    let direction = pointer_ray(camera, uv);
    Some(std::array::from_fn(|i| {
        camera.eye[i] + distance * direction[i]
    }))
}

fn pointer_ray(camera: ProjectionCamera, uv: [f32; 2]) -> [f32; 3] {
    let [x, y, _, forward] = camera.clip_rows.map(|[x, y, z, _]| [x, y, z]);
    std::array::from_fn(|i| {
        forward[i] + x[i] * (2. * uv[0] - 1.) / dot(x, x) + y[i] * (1. - 2. * uv[1]) / dot(y, y)
    })
}

/// One label per triangle, in mesh index order. Geometry must pass mesh validation.
pub fn island_ids(mesh: &MeshData) -> Vec<u32> {
    geometry::islands(mesh)
}

/// Picks the closest front-facing island in the perspective Model viewport.
pub fn pick_island(
    mesh: &MeshData,
    islands: &[u32],
    camera: ProjectionCamera,
    uv: [f32; 2],
) -> Option<u32> {
    let (triangle, _) = pick_triangle(mesh, camera, uv)?;
    islands.get(triangle).copied()
}

/// Material coordinates at the nearest source-mesh hit in the rendered camera.
pub fn pick_surface_uv(
    mesh: &MeshData,
    camera: ProjectionCamera,
    uv: [f32; 2],
) -> Option<[f32; 2]> {
    let (triangle, [u, v]) = pick_triangle(mesh, camera, uv)?;
    let [a, b, c] = mesh.indices.as_chunks::<3>().0[triangle].map(|i| mesh.vertices[i as usize].uv);
    Some(std::array::from_fn(|i| {
        a[i] * (1.0 - u - v) + b[i] * u + c[i] * v
    }))
}

fn pick_triangle(
    mesh: &MeshData,
    camera: ProjectionCamera,
    uv: [f32; 2],
) -> Option<(usize, [f32; 2])> {
    let direction = pointer_ray(camera, uv);
    let mut closest = FAR as f32;
    let mut hit = None;
    for (index, triangle) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let [a, b, c] = triangle.map(|i| mesh.vertices[i as usize].position);
        let ab = sub(b, a);
        let ac = sub(c, a);
        let cross = geometry::cross(direction, ac);
        let determinant = dot(ab, cross);
        if determinant <= 1e-10 {
            continue;
        }
        let offset = sub(camera.eye, a);
        let u = dot(offset, cross) / determinant;
        let q = geometry::cross(offset, ab);
        let v = dot(direction, q) / determinant;
        let depth = dot(ac, q) / determinant;
        if u >= 0. && v >= 0. && u + v <= 1. && depth >= NEAR as f32 && depth < closest {
            closest = depth;
            hit = Some((index, [u, v]));
        }
    }
    hit
}

#[derive(Clone)]
pub(crate) struct Kernels {
    paint: ComputePipeline,
    depth: RenderPipeline,
    uv: RenderPipeline,
}

impl Kernels {
    pub(crate) fn new(device: &Device) -> Self {
        let raster = shader(device, include_str!("raster.wgsl"));
        Self {
            paint: compute_pipeline(
                device,
                &shader(
                    device,
                    concat!(
                        include_str!("../../shaders/paint_mask/dab.wgsl"),
                        include_str!("projection.wgsl"),
                    ),
                ),
                "paint",
            ),
            depth: render_pipeline(device, &raster, "projection_vertex"),
            uv: render_pipeline(device, &raster, "uv_vertex"),
        }
    }
}

pub(crate) fn scratch(
    strokes: impl Iterator<Item = Option<Extent>>,
    resized: Option<Extent>,
) -> u64 {
    let mut depth = 0;
    let mut found = false;
    for camera in strokes {
        found = true;
        if let Some(size) = camera {
            depth = depth.max(u64::from(size.width) * u64::from(size.height) * 4);
        }
    }
    // The largest viewport depth, uploads, and worst-case UV reraster at export.
    if found {
        depth + 16 * 1024 + resized.map_or(0, |e| u64::from(e.width) * u64::from(e.height) * 36)
    } else {
        0
    }
}

pub(crate) fn camera_extent(stroke: &ProjectedFootprint) -> Option<Extent> {
    match stroke {
        ProjectedFootprint::Stamps { camera, .. } => Some(camera.viewport),
        ProjectedFootprint::Fill { .. } => None,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    clip: [[f32; 4]; 4],
    eye: [f32; 4],
    brush: [f32; 4],
    flags: [u32; 4],
    bounds: [f32; 4],
    dynamics: [f32; 4],
}

pub(crate) struct Replay {
    kernels: Kernels,
    extent: Extent,
    mesh: Arc<BakedMeshMaps>,
    hash: [u8; 32],
    uv: Option<[TextureView; 3]>,
    depth: Option<(ProjectionCamera, TextureView)>,
}

impl Replay {
    pub(crate) fn new(
        kernels: Kernels,
        extent: Extent,
        mesh: Arc<BakedMeshMaps>,
        hash: [u8; 32],
    ) -> Self {
        Self {
            kernels,
            extent,
            mesh,
            hash,
            uv: None,
            depth: None,
        }
    }

    pub(crate) fn batch(
        &mut self,
        device: &Device,
        encoder: &mut CommandEncoder,
        pixels: &Buffer,
        stroke: &BrushStroke,
        mode: MaskMode,
        start: usize,
    ) -> Result<usize, GpuError> {
        let projected = stroke.projected.as_ref().expect("projected replay");
        if projected.mesh_hash != self.hash {
            return Err(GpuError(
                "projected strokes reference different meshes".into(),
            ));
        }
        let footprint = &projected.footprint;
        let raw = self.mesh.texture.width() != self.extent.width
            || self.mesh.texture.height() != self.extent.height;
        let uv = self.uv.get_or_insert_with(|| {
            if raw {
                let [position, normal, _, _] = encode_uv(
                    device,
                    encoder,
                    &self.kernels.uv,
                    &self.mesh.triangles,
                    self.mesh.count,
                    self.extent,
                );
                [position.clone(), normal, position]
            } else {
                [MeshMap::Position, MeshMap::GeometricNormal, MeshMap::Island]
                    .map(|map| self.mesh.view(map))
            }
        });
        let mut params = Params::zeroed();
        params.flags[3] = u32::from(raw);
        params.brush[2] = stroke.brush.opacity;
        let mut samples = Vec::new();
        let mut end = 1;
        let mut done = true;
        let mut dummy = None;
        let depth = match footprint {
            ProjectedFootprint::Stamps {
                camera,
                stamps,
                facing,
            } => {
                let size = camera.viewport;
                if size.width.max(size.height) > device.limits().max_texture_dimension_2d {
                    return Err(GpuError(
                        "projected paint viewport exceeds GPU limits".into(),
                    ));
                }
                if self.depth.as_ref().is_none_or(|(last, _)| last != camera) {
                    self.depth = None;
                    let depth = depth_view(device, size);
                    let clip = buffer(device, &camera.clip_rows, BufferUsages::UNIFORM);
                    let group = bind(
                        device,
                        &self.kernels.depth.get_bind_group_layout(0),
                        &[
                            (0, self.mesh.triangles.as_entire_binding()),
                            (2, clip.as_entire_binding()),
                        ],
                    );
                    draw(
                        encoder,
                        &self.kernels.depth,
                        &group,
                        &[],
                        &depth,
                        self.mesh.count * 3,
                    );
                    self.depth = Some((*camera, depth));
                }
                let diameter_axis = size.width.max(size.height) as f32;
                let radius = stroke.brush.radius * diameter_axis;
                let dabs = stroke.brush.uses_dabs();
                end = (start + SEGMENTS_PER_BATCH + usize::from(!dabs && start == 0))
                    .min(stamps.len());
                let sample = |mut s: texelith_core::BrushSample| {
                    s.uv[0] *= size.width as f32;
                    s.uv[1] *= size.height as f32;
                    s
                };
                let first = if dabs { start } else { start.max(1) };
                for (i, stamp) in stamps.iter().enumerate().take(end).skip(first) {
                    let b = sample(*stamp);
                    samples.push(if dabs {
                        Segment::dab(b, stroke.brush.dab(stroke.id, i), diameter_axis)
                    } else {
                        Segment::new(sample(stamps[i - 1]), b)
                    });
                }
                if samples.is_empty() {
                    let s = sample(stamps[0]);
                    samples.push(Segment::new(s, s));
                }
                let mut bounds = [f32::INFINITY, f32::INFINITY, 0.0_f32, 0.0_f32];
                let bounds_start = if dabs { start } else { start.saturating_sub(1) };
                for s in &stamps[bounds_start..end] {
                    let [x, y] = sample(*s).uv;
                    bounds[0] = bounds[0].min(x - radius);
                    bounds[1] = bounds[1].min(y - radius);
                    bounds[2] = bounds[2].max(x + radius);
                    bounds[3] = bounds[3].max(y + radius);
                }
                params.clip = camera.clip_rows;
                params.eye[..3].copy_from_slice(&camera.eye);
                params.eye[3] = f32::from(*facing);
                params.brush[0] = radius;
                params.brush[1] = stroke.brush.hardness;
                params.flags[0] = samples.len() as u32;
                let dynamics = stroke.brush.dynamics;
                params.dynamics = [
                    f32::from(dabs),
                    dynamics.shape.tag() as f32,
                    dynamics.center_curve,
                    dynamics.base_curve,
                ];
                params.bounds = bounds;
                done = end == stamps.len();
                &self.depth.as_ref().expect("camera depth").1
            }
            ProjectedFootprint::Fill { island } => {
                params.flags[2] = *island;
                samples.push(Segment::zeroed());
                &*dummy.insert(depth_view(
                    device,
                    Extent {
                        width: 1,
                        height: 1,
                    },
                ))
            }
        };
        if done {
            params.flags[1] = match mode {
                MaskMode::Add => 1,
                MaskMode::Subtract => 2,
                MaskMode::Replace => 3,
            };
        }
        let uniform = buffer(device, &[params], BufferUsages::UNIFORM);
        let upload = buffer(device, &samples, BufferUsages::STORAGE);
        let group = bind(
            device,
            &self.kernels.paint.get_bind_group_layout(0),
            &[
                (0, uniform.as_entire_binding()),
                (1, BindingResource::TextureView(&uv[0])),
                (2, BindingResource::TextureView(&uv[1])),
                (3, BindingResource::TextureView(&uv[2])),
                (4, BindingResource::TextureView(depth)),
                (5, pixels.as_entire_binding()),
                (6, upload.as_entire_binding()),
            ],
        );
        dispatch(encoder, &self.kernels.paint, &group, self.extent);
        Ok(end)
    }
}

fn depth_view(device: &Device, extent: Extent) -> TextureView {
    texture(
        device,
        "projected paint depth",
        extent,
        1,
        DEPTH,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
    )
    .create_view(&Default::default())
}
