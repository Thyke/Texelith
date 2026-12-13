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
    pub accumulate_scalar_clone: wgpu::ComputePipeline,
    pub color: wgpu::ComputePipeline,
    pub scalar: wgpu::ComputePipeline,
    pub resample: [wgpu::ComputePipeline; 2],
    pub blur: [wgpu::ComputePipeline; 2],
}

impl Kernels {
    pub fn new(device: &wgpu::Device) -> Self {
        let pipeline = |format, entry: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            let extra = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("layer input"),
                entries,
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
                wgpu::TextureFormat::Rgba32Float => "rgba32float",
                _ => unreachable!("layer storage format"),
            };
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(entry),
                source: wgpu::ShaderSource::Wgsl(if entry == "main" {
                    include_str!("../../shaders/blur.wgsl")
                        .replace(
                            "texture_storage_2d<r32float",
                            &format!("texture_storage_2d<{storage}"),
                        )
                        .into()
                } else {
                    concat!(
                        include_str!("../layer_blend_ops.wgsl"),
                        include_str!("blend.wgsl")
                    )
                    .replace("OUTPUT_FORMAT", storage)
                    .into()
                }),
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
        let binding = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let formats = [
            wgpu::TextureFormat::R32Float,
            wgpu::TextureFormat::Rgba16Float,
        ];
        let accumulation = [
            binding(
                0,
                buffer(wgpu::BufferBindingType::Storage { read_only: true }),
            ),
            binding(2, texture),
            binding(3, texture),
        ];
        Self {
            accumulate: pipeline(formats[1], "accumulate", &accumulation),
            accumulate_scalar_clone: pipeline(
                wgpu::TextureFormat::Rgba32Float,
                "accumulate",
                &accumulation,
            ),
            color: pipeline(
                formats[1],
                "composite",
                &[binding(1, texture), binding(4, texture)],
            ),
            scalar: pipeline(
                formats[0],
                "composite",
                &[binding(1, texture), binding(4, texture)],
            ),
            resample: formats.map(|format| pipeline(format, "resample", &[])),
            blur: formats.map(|format| {
                pipeline(
                    format,
                    "main",
                    &[binding(0, buffer(wgpu::BufferBindingType::Uniform))],
                )
            }),
        }
    }
}

pub(crate) struct Blend<'a> {
    pub pipeline: &'a wgpu::ComputePipeline,
    pub input: &'a wgpu::TextureView,
    pub output: &'a wgpu::TextureView,
    pub uniform: &'a wgpu::Buffer,
    pub extra: &'a [wgpu::BindGroupEntry<'a>],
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
            entries: self.extra,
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
