use super::*;
pub(super) struct LightingPipeline {
    pub(super) layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    /// Built on first use by a double-sided preview.
    two_sided: std::sync::OnceLock<wgpu::RenderPipeline>,
    background: wgpu::RenderPipeline,
}
impl LightingPipeline {
    pub(super) fn new(
        device: &wgpu::Device,
        material: &wgpu::BindGroupLayout,
        object: &wgpu::BindGroupLayout,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("T-067 scene environment"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                texture_entry(1, wgpu::ShaderStages::FRAGMENT),
                texture_entry(2, wgpu::ShaderStages::FRAGMENT),
                texture_entry(3, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let source = super::material_shader(true);
        let pipeline = crate::pbr::pipeline_with_source(
            device,
            &[Some(&layout), Some(material), Some(object)],
            &source,
            Some(wgpu::Face::Back),
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("environment background layout"),
            bind_group_layouts: &[Some(&layout), Some(material), Some(object)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("environment background"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let background = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("environment background"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("sky_vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("sky_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout,
            pipeline,
            two_sided: std::sync::OnceLock::new(),
            background,
        }
    }
}
impl ViewportRenderer {
    pub(crate) fn warm_ibl(&self, device: &wgpu::Device) {
        self.lighting_pipeline(device);
    }

    /// The environment-lit material pipeline without back-face culling.
    pub(crate) fn two_sided_ibl_pipeline(&self, device: &wgpu::Device) -> &wgpu::RenderPipeline {
        let lighting = self.lighting_pipeline(device);
        lighting.two_sided.get_or_init(|| {
            crate::pbr::pipeline_with_source(
                device,
                &[
                    Some(&lighting.layout),
                    Some(&self.material_layout),
                    Some(&self.object_layout),
                ],
                &super::material_shader(true),
                None,
            )
        })
    }

    pub(super) fn lighting_pipeline(&self, device: &wgpu::Device) -> &LightingPipeline {
        self.ibl.get_or_init(|| {
            LightingPipeline::new(device, &self.material_layout, &self.object_layout)
        })
    }

    /// Environment views are admitted irradiance, specular atlas and BRDF LUT.
    pub fn prepare_pbr_ibl(
        &self,
        device: &wgpu::Device,
        bindings: ViewportBindings<'_>,
        mesh: (&wgpu::Buffer, &wgpu::Buffer, u32),
        environment: [&wgpu::TextureView; 3],
    ) -> PreparedPreview {
        self.prepare_displaced_ibl(device, bindings, mesh, environment, None)
    }

    pub(crate) fn prepare_displaced_ibl(
        &self,
        device: &wgpu::Device,
        bindings: ViewportBindings<'_>,
        mesh: (&wgpu::Buffer, &wgpu::Buffer, u32),
        environment: [&wgpu::TextureView; 3],
        welds: Option<&wgpu::Buffer>,
    ) -> PreparedPreview {
        let lighting = self.lighting_pipeline(device);
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("T-067 lit environment"),
            layout: &lighting.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: bindings.scene_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(environment[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(environment[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(environment[2]),
                },
            ],
        });
        let mut prepared = self.prepare_with_welds(device, bindings, welds);
        prepared.render_pipeline = lighting.pipeline.clone();
        prepared.display_pipeline = self.pbr_display.clone();
        prepared.mesh = Some((mesh.0.clone(), mesh.1.clone(), mesh.2));
        prepared.scene = scene;
        prepared.background = Some(lighting.background.clone());
        prepared
    }
}
