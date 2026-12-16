use texelith_core::MeshData;

pub(crate) const UNIFORM_BYTES: u64 = 80;
pub(crate) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const USAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::RENDER_ATTACHMENT.union(wgpu::TextureUsages::TEXTURE_BINDING);

#[derive(Clone, Copy)]
pub(crate) struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

impl Bounds {
    pub(crate) fn of(mesh: &MeshData) -> Self {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for vertex in mesh.indices.iter().map(|&i| &mesh.vertices[i as usize]) {
            for axis in 0..3 {
                min[axis] = min[axis].min(vertex.position[axis]);
                max[axis] = max[axis].max(vertex.position[axis]);
            }
        }
        Self { min, max }
    }

    /// Camera-independent light projection. Leave room for the full displacement
    /// range so camera motion and texture edits cannot crop a caster's relief.
    pub(crate) fn shadow_uniform(
        self,
        light: [f32; 3],
        scale: [f32; 3],
        relief: f32,
        resolution: u32,
    ) -> Option<[[f32; 4]; 5]> {
        let min: [f32; 3] = std::array::from_fn(|i| self.min[i] * scale[i]);
        let max: [f32; 3] = std::array::from_fn(|i| self.max[i] * scale[i]);
        let center: [f32; 3] = std::array::from_fn(|i| 0.5 * min[i] + 0.5 * max[i]);
        let half: [f32; 3] = std::array::from_fn(|i| 0.5 * max[i] - 0.5 * min[i]);
        let span = half.into_iter().fold(0.0, f32::max).max(relief).max(1e-4);
        let up = if light[1].abs() > 0.95 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = cross(up, light);
        let inv_len = dot(right, right).sqrt().recip();
        let right = right.map(|v| v * inv_len);
        let up = cross(light, right);
        let axes = [right, up, light.map(|v| -v)];
        let padding = 0.025 * span;
        let rows: [[f32; 4]; 3] = std::array::from_fn(|axis| {
            let direction = axes[axis];
            let scaled_axis = std::array::from_fn(|i| direction[i] * scale[i]);
            // Project the displacement interval after the object's nonuniform scale.
            let offset_radius = relief * dot(scaled_axis, scaled_axis).sqrt();
            let radius = dot(half, direction.map(f32::abs)) + offset_radius + padding;
            let factor = if axis == 2 { 0.5 } else { 1.0 } / radius;
            let [x, y, z] = direction.map(|v| v * factor);
            [x, y, z, f32::from(axis == 2) * 0.5 - dot([x, y, z], center)]
        });

        // Bound the receiver by the projected caster footprint. Cap the quad
        // at very low sun angles and fade its coverage as the light reaches the horizon.
        let ground = min[1] - 0.001 * span;
        let reach = ((max[1] + relief - ground) / light[1].max(0.05)).min(12.0 * span);
        let dx = -light[0] * reach;
        let dz = -light[2] * reach;
        let margin = relief * scale[0].max(scale[2]) + 0.1 * span;
        let row_length = |[x, y, z, _]: [f32; 4]| (x * x + y * y + z * z).sqrt();
        let texel = 2.0 / (resolution as f32 * row_length(rows[0]).max(row_length(rows[1])));
        let uniform = [
            rows[0],
            rows[1],
            rows[2],
            [
                min[0] + dx.min(0.0) - margin,
                min[2] + dz.min(0.0) - margin,
                max[0] + dx.max(0.0) + margin,
                max[2] + dz.max(0.0) + margin,
            ],
            [ground, light[1], 0.0, texel],
        ];
        uniform
            .iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(uniform)
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

pub(crate) fn supported(device: &wgpu::Device, resolution: u32, ibl: bool) -> bool {
    let limits = device.limits();
    resolution > 0
        && limits.max_texture_dimension_2d >= resolution
        && limits.max_bind_groups >= 4
        && limits.max_sampled_textures_per_shader_stage >= if ibl { 10 } else { 7 }
        && limits.max_uniform_buffers_per_shader_stage >= 4
        && limits.max_samplers_per_shader_stage >= 1
}

#[cfg(test)]
mod tests {
    use super::{Bounds, dot};
    use crate::{
        CompletedMaterial, GpuWorker,
        ibl::Environment,
        pbr::{PbrSettings, ShadowResolution, primitive},
        viewport_shared::PreviewContent,
    };
    use std::sync::Arc;
    use texelith_core::{Camera, Extent, Light, MeshData, PreviewMesh, ViewMode, ViewState};

    #[allow(dead_code)]
    mod support {
        use crate as texelith_gpu;
        include!("../../examples/mvp_support/t067/support.rs");
    }

    const SHADOWED_X: usize = 62;
    const LIT_X: usize = 194;

    struct Probe {
        gpu: support::Gpu,
        worker: GpuWorker,
        material: Arc<CompletedMaterial>,
        mesh: Arc<MeshData>,
        request_id: u64,
    }

    impl Probe {
        fn new() -> Option<Self> {
            if crate::gpu_availability::skip_if_no_gpu() {
                return None;
            }
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = if cfg!(windows) {
                wgpu::Backends::DX12
            } else {
                wgpu::Backends::PRIMARY
            };
            let instance = wgpu::Instance::new(descriptor);
            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    ..Default::default()
                }))
                .unwrap();
            let (device, queue) =
                pollster::block_on(adapter.request_device(&Default::default())).unwrap();
            let gpu = support::Gpu {
                device: Arc::new(device),
                queue: Arc::new(queue),
            };
            let worker = gpu.worker(support::BUDGET).unwrap();
            let material = support::material(&worker).unwrap();
            let mut mesh = primitive(&PreviewMesh::Plane).unwrap();
            for vertex in &mut mesh.vertices {
                vertex.position = vertex.position.map(|value| 2.0 * value);
            }
            let block = primitive(&PreviewMesh::Cube).unwrap();
            let offset = mesh.vertices.len() as u32;
            mesh.indices
                .extend(block.indices.into_iter().map(|i| offset + i));
            mesh.vertices
                .extend(block.vertices.into_iter().map(|mut vertex| {
                    vertex.position = vertex.position.map(|value| value * 0.35 * 3.0_f32.sqrt());
                    vertex.position[1] += 0.6;
                    vertex
                }));
            Some(Self {
                gpu,
                worker,
                material,
                mesh: Arc::new(mesh),
                request_id: 1,
            })
        }

        fn render(
            &mut self,
            settings: PbrSettings,
            light: Light,
            environment: Option<Arc<Environment>>,
        ) -> Vec<u8> {
            self.request_id += 1;
            let frame = support::render(
                &self.worker,
                crate::PreviewRequest {
                    job_id: self.material.job_id,
                    generation: self.material.generation,
                    request_id: self.request_id,
                    material: self.material.clone(),
                    extent: Extent::new(256, 256).unwrap(),
                    view: ViewState {
                        mode: ViewMode::ThreeD,
                        camera: Camera {
                            pitch: 1.56,
                            distance: 4.0,
                            ..Camera::default()
                        },
                        light,
                        ..Default::default()
                    },
                    content: PreviewContent::Mesh {
                        mesh: self.mesh.clone(),
                        settings,
                        environment,
                        exposure: 0.0,
                    },
                },
            )
            .unwrap();
            self.gpu.read(frame.lease.texture(), 4).unwrap()
        }
    }

    fn light(x: f32) -> Light {
        Light {
            direction: [x, 1.0, 0.0],
            ..Light::default()
        }
    }

    fn pixel(image: &[u8], x: usize) -> [u8; 3] {
        // World x=±0.85 on the plane projects to x=128±66.
        let offset = (128 * 256 + x) * 4;
        image[offset..offset + 3].try_into().unwrap()
    }

    #[test]
    fn raised_block_shadows_the_plane_away_from_the_light() {
        let Some(mut probe) = Probe::new() else {
            return;
        };
        let settings = PbrSettings::default();
        let on = PbrSettings {
            shadow_resolution: ShadowResolution::K1,
            ..settings
        };
        let off = probe.render(settings, light(1.0), None);
        let right_lit = probe.render(on, light(1.0), None);
        let left_lit = probe.render(on, light(-1.0), None);
        let off_again = probe.render(settings, light(1.0), None);
        assert_eq!(off, off_again);
        assert!(pixel(&right_lit, SHADOWED_X)[0] + 20 < pixel(&off, SHADOWED_X)[0]);
        assert_eq!(pixel(&right_lit, LIT_X), pixel(&off, LIT_X));
        assert!(pixel(&left_lit, LIT_X)[0] + 20 < pixel(&off, LIT_X)[0]);
        assert_eq!(pixel(&left_lit, SHADOWED_X), pixel(&off, SHADOWED_X));
    }

    #[test]
    fn fully_shadowed_texel_keeps_environment_diffuse_and_specular() {
        let Some(mut probe) = Probe::new() else {
            return;
        };
        let environment =
            Arc::new(Environment::new(Extent::new(8, 4).unwrap(), &[[0.2, 0.3, 0.4]; 32]).unwrap());
        let luma = |image: &[u8], x| dot(pixel(image, x).map(f32::from), [0.2126, 0.7152, 0.0722]);
        let direct = Light {
            intensity: 5.0,
            ..light(1.0)
        };
        let mut ambient_only = direct.clone();
        ambient_only.intensity = 0.0;
        for metallic in [0.0, 1.0] {
            let off = PbrSettings {
                metallic: Some(metallic),
                roughness: Some(0.65),
                ..Default::default()
            };
            let full = PbrSettings {
                shadow_resolution: ShadowResolution::K1,
                shadow_strength: 1.0,
                ..off
            };
            let ambient = probe.render(off, ambient_only.clone(), Some(environment.clone()));
            let lit = probe.render(off, direct.clone(), Some(environment.clone()));
            let shadowed = probe.render(full, direct.clone(), Some(environment.clone()));
            let partial = probe.render(
                PbrSettings {
                    shadow_strength: 0.35,
                    ..full
                },
                direct.clone(),
                Some(environment.clone()),
            );
            let zero = probe.render(
                PbrSettings {
                    shadow_strength: 0.0,
                    ..full
                },
                direct.clone(),
                Some(environment.clone()),
            );
            let reference = luma(&ambient, SHADOWED_X);
            let in_shadow = luma(&shadowed, SHADOWED_X);
            let partly_shadowed = luma(&partial, SHADOWED_X);
            assert!(reference > 10.0 && in_shadow > 0.9 * reference);
            assert!((in_shadow - reference).abs() < 1.1);
            assert!((in_shadow + 1.0..luma(&lit, SHADOWED_X)).contains(&partly_shadowed));
            assert_eq!(pixel(&shadowed, LIT_X), pixel(&lit, LIT_X));
            assert_eq!(zero, lit);
        }
    }

    #[test]
    fn frustum_contains_signed_relief_on_a_scaled_plane() {
        let mesh = primitive(&PreviewMesh::Plane).unwrap();
        let bounds = Bounds::of(&mesh);
        let light = [0.8, 0.28, 0.53];
        let len = dot(light, light).sqrt();
        let light = light.map(|axis| axis / len);
        // Square, a 4:1 strip and a tall 1:8 strip at different plane sizes.
        for scale in [[4.0, 1.0, 4.0], [2.0, 1.0, 0.5], [0.125, 1.0, 1.0]] {
            let relief = 0.65;
            let uniform = bounds.shadow_uniform(light, scale, relief, 2048).unwrap();
            for (index, row) in uniform.into_iter().take(3).enumerate() {
                let [x, y, z, origin] = row;
                let axis = [x, y, z];
                let scaled_axis = std::array::from_fn(|i| axis[i] * scale[i]);
                let length = dot(scaled_axis, scaled_axis).sqrt();
                let radius = relief * length;
                for vertex in &mesh.vertices {
                    let center = dot(vertex.position, scaled_axis) + origin;
                    let (min, max) = if index == 2 { (0.0, 1.0) } else { (-1.0, 1.0) };
                    assert!(center - radius > min && center + radius < max);
                }
            }
            // The receiver quad covers the whole scaled plane.
            let [x0, z0, x1, z1] = uniform[3];
            let half = texelith_core::PreviewMesh::PLANE_HALF_EXTENT;
            assert!(x0 < -half * scale[0] && x1 > half * scale[0], "{scale:?}");
            assert!(z0 < -half * scale[2] && z1 > half * scale[2], "{scale:?}");
        }
    }

    #[test]
    fn a_strip_plane_spends_the_light_frustum_on_its_long_side() {
        let bounds = Bounds::of(&primitive(&PreviewMesh::Plane).unwrap());
        let light = [0.0, 1.0, 0.0];
        let square = bounds.shadow_uniform(light, [1.0; 3], 0.0, 2048).unwrap();
        let strip = bounds
            .shadow_uniform(light, [1.0, 1.0, 0.25], 0.0, 2048)
            .unwrap();
        // Straight down, rows 0 and 1 span world x and z: the short axis gets
        // a tighter projection, so its shadow texels stay sharp.
        let length = |row: [f32; 4]| dot([row[0], row[1], row[2]], [row[0], row[1], row[2]]).sqrt();
        assert_eq!(length(strip[0]), length(square[0]));
        assert!(length(strip[1]) > 3.0 * length(square[1]));
    }
}
