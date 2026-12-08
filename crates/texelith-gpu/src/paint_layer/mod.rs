//! Premultiplied paint accumulation and per-channel layer compositing.
use crate::{NodeUniform, executor::common_layout};
use std::sync::atomic::{AtomicU64, Ordering};

static PREFIX_HITS: AtomicU64 = AtomicU64::new(0);
static STROKES_RASTERIZED: AtomicU64 = AtomicU64::new(0);

/// Process-wide (prefix checkpoint hits, strokes rasterized) for verification.
pub fn diagnostics() -> (u64, u64) {
    (
        PREFIX_HITS.load(Ordering::Relaxed),
        STROKES_RASTERIZED.load(Ordering::Relaxed),
    )
}

pub(crate) fn prefix_hit() {
    PREFIX_HITS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn rasterized() {
    STROKES_RASTERIZED.fetch_add(1, Ordering::Relaxed);
}

pub(crate) struct Kernels {
    pub accumulate: wgpu::ComputePipeline,
    pub color: wgpu::ComputePipeline,
    pub scalar: wgpu::ComputePipeline,
}

impl Kernels {
    pub fn new(device: &wgpu::Device) -> Self {
        let pipeline = |format, entry: &str, binding, ty| {
            let extra = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("layer input"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty,
                    count: None,
                }],
            });
            let common = common_layout(device, format);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: &[Some(&common), Some(&extra)],
                immediate_size: 0,
            });
            let storage = match format {
                wgpu::TextureFormat::R32Float => "r32float",
                wgpu::TextureFormat::Rgba16Float => "rgba16float",
                _ => unreachable!("layer storage format"),
            };
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(entry),
                source: wgpu::ShaderSource::Wgsl(
                    include_str!("blend.wgsl")
                        .replace("OUTPUT_FORMAT", storage)
                        .into(),
                ),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        Self {
            accumulate: pipeline(
                wgpu::TextureFormat::Rgba16Float,
                "accumulate",
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            color: pipeline(wgpu::TextureFormat::Rgba16Float, "composite", 1, texture),
            scalar: pipeline(wgpu::TextureFormat::R32Float, "composite", 1, texture),
        }
    }
}

pub(crate) struct Blend<'a> {
    pub pipeline: &'a wgpu::ComputePipeline,
    pub input: &'a wgpu::TextureView,
    pub output: &'a wgpu::TextureView,
    pub uniform: &'a wgpu::Buffer,
    pub extra: wgpu::BindGroupEntry<'a>,
}

impl Blend<'_> {
    pub fn encode(
        self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: NodeUniform,
    ) {
        queue.write_buffer(self.uniform, 0, bytemuck::bytes_of(&params));
        let common = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("layer common"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(self.input),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(self.output),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });
        let extra = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("layer extra"),
            layout: &self.pipeline.get_bind_group_layout(1),
            entries: &[self.extra],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &common, &[]);
        pass.set_bind_group(1, &extra, &[]);
        pass.dispatch_workgroups(
            params.dimensions[0].div_ceil(8),
            params.dimensions[1].div_ceil(8),
            1,
        );
    }
}
