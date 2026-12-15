use super::*;
use crate::pbr::{MESH_VERTEX_LAYOUT, shadow::FORMAT};
use std::sync::OnceLock;
use wgpu::ShaderStages as S;

pub(super) struct ShadowPipelines {
    caster: wgpu::RenderPipeline,
    caster_layout: wgpu::BindGroupLayout,
    receiver_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    materials: [[OnceLock<wgpu::RenderPipeline>; 2]; 2],
    ground: [OnceLock<wgpu::RenderPipeline>; 2],
}

impl ShadowPipelines {
    fn new(device: &wgpu::Device, renderer: &ViewportRenderer) -> Self {
        let caster_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport shadow caster"),
            entries: &[uniform_entry(0, S::VERTEX)],
        });
        let receiver_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport shadow receiver"),
            entries: &[
                uniform_entry(0, S::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: S::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: S::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viewport shadow PCF"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport shadow depth layout"),
            bind_group_layouts: &[
                None,
                Some(&renderer.material_layout),
                Some(&renderer.object_layout),
                Some(&caster_layout),
            ],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport shadow caster"),
            source: wgpu::ShaderSource::Wgsl(material_shader_with_shadow(false, true).into()),
        });
        let caster = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport shadow depth"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("shadow_vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(MESH_VERTEX_LAYOUT)],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 0.75,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        Self {
            caster,
            caster_layout,
            receiver_layout,
            sampler,
            materials: Default::default(),
            ground: Default::default(),
        }
    }
}

pub(crate) struct ShadowDraw {
    pub ibl: bool,
    pub double_sided: bool,
    pub ground: bool,
    pub update: bool,
}

impl ViewportRenderer {
    pub(crate) fn prepare_shadow(
        &self,
        device: &wgpu::Device,
        depth: &wgpu::TextureView,
        uniform: &wgpu::Buffer,
        draw: ShadowDraw,
    ) -> PreparedShadow {
        let ShadowDraw {
            ibl,
            double_sided,
            ground,
            update,
        } = draw;
        let pipelines = self
            .shadow
            .get_or_init(|| ShadowPipelines::new(device, self));
        let scene_layout = if ibl {
            &self.lighting_pipeline(device).layout
        } else {
            &self.scene_layout
        };
        let bindings = [
            Some(scene_layout),
            Some(&self.material_layout),
            Some(&self.object_layout),
            Some(&pipelines.receiver_layout),
        ];
        let render = pipelines.materials[usize::from(ibl)][usize::from(double_sided)]
            .get_or_init(|| {
                crate::pbr::pipeline_with_source(
                    device,
                    &bindings,
                    &material_shader_with_shadow(ibl, true),
                    (!double_sided).then_some(wgpu::Face::Back),
                )
            })
            .clone();
        let ground = ground.then(|| {
            pipelines.ground[usize::from(ibl)]
                .get_or_init(|| ground_pipeline(device, &bindings))
                .clone()
        });
        let caster = update.then(|| {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("viewport shadow caster uniform"),
                layout: &pipelines.caster_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
            (pipelines.caster.clone(), group, depth.clone())
        });
        let receiver = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport shadow receiver resources"),
            layout: &pipelines.receiver_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&pipelines.sampler),
                },
            ],
        });
        PreparedShadow {
            caster,
            receiver,
            render,
            ground,
        }
    }
}

fn ground_pipeline(
    device: &wgpu::Device,
    bindings: &[Option<&wgpu::BindGroupLayout>],
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("viewport ground shadow layout"),
        bind_group_layouts: bindings,
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("viewport shadow catcher"),
        source: wgpu::ShaderSource::Wgsl(material_shader_with_shadow(false, true).into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("viewport ground shadow"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("ground_vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("ground_fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: None,
                write_mask: wgpu::ColorWrites::ALPHA,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) struct PreparedShadow {
    caster: Option<(wgpu::RenderPipeline, wgpu::BindGroup, wgpu::TextureView)>,
    pub(super) receiver: wgpu::BindGroup,
    pub(crate) render: wgpu::RenderPipeline,
    pub(super) ground: Option<wgpu::RenderPipeline>,
}

impl PreparedShadow {
    pub(super) fn encode_depth(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        preview: &PreparedPreview,
    ) {
        let Some((pipeline, group, depth)) = &self.caster else {
            return;
        };
        let (vertices, indices, count) = preview.mesh.as_ref().expect("shadow caster mesh");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("viewport directional shadow map"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(1, &preview.material, &[]);
        pass.set_bind_group(2, &preview.object, &[]);
        pass.set_bind_group(3, group, &[]);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..*count, 0, 0..1);
    }
}
