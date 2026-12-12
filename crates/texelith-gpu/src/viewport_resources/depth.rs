use crate::{DisplayLease, mesh_maps::point_at_depth};
use std::sync::mpsc::{Receiver, channel};
use texelith_core::ProjectionCamera;
use wgpu::util::DeviceExt;

/// Camera and depth texture from the same published image.
pub struct DepthFrame {
    pub(super) lease: DisplayLease,
    pub(super) projection: ProjectionCamera,
}

impl DepthFrame {
    pub(crate) fn new(lease: DisplayLease, projection: ProjectionCamera) -> Self {
        Self { lease, projection }
    }

    pub fn projection(&self) -> ProjectionCamera {
        self.projection
    }
}

/// A one-texel depth read submitted only when a viewport gesture starts.
pub struct DepthPicker(wgpu::ComputePipeline);
pub type DepthRead = Receiver<Option<[f32; 3]>>;

impl DepthPicker {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport depth pick"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../../shaders/viewport_shared/pick_depth.wgsl").into(),
            ),
        });
        Self(
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("viewport depth pick"),
                layout: None,
                module: &shader,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            }),
        )
    }

    pub fn sample(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &DepthFrame,
        uv: [f32; 2],
    ) -> DepthRead {
        use wgpu::BufferUsages as U;
        let projection = frame.projection;
        let axes = [projection.viewport.width, projection.viewport.height];
        let pixel =
            std::array::from_fn::<_, 2, _>(|i| ((uv[i] * axes[i] as f32) as u32).min(axes[i] - 1));
        let center = std::array::from_fn(|i| (pixel[i] as f32 + 0.5) / axes[i] as f32);
        let coord = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewport pick coordinates"),
            contents: bytemuck::bytes_of(&pixel),
            usage: U::UNIFORM,
        });
        let sample = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport pick sample"),
            size: 4,
            usage: U::STORAGE | U::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport pick readback"),
            size: 4,
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport depth pick"),
            layout: &self.0.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(frame.lease.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: coord.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: sample.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.0);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&sample, 0, &read, 0, 4);
        let lease = frame.lease.clone();
        encoder.on_submitted_work_done(move || lease.retire_after_submission());
        queue.submit([encoder.finish()]);
        let (send, receive) = channel();
        let mapped = read.clone();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let point = result.ok().and_then(|_| {
                    let data = mapped.slice(..).get_mapped_range().ok()?;
                    let depth = f32::from_le_bytes(data[..4].try_into().unwrap());
                    point_at_depth(projection, center, depth)
                });
                let _ = send.send(point);
            });
        receive
    }
}
