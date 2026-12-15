use super::*;

type MaterialKey = std::sync::Weak<CompletedMaterial>;
type FilteredMaterial = (MaterialKey, [Lease; 6]);

#[derive(Default)]
pub(super) struct State {
    pub(super) cached: Option<FilteredMaterial>,
    pipelines: Option<[wgpu::ComputePipeline; 2]>,
    height_range: Option<(MaterialKey, [f32; 2])>,
    range_pipelines: Option<[wgpu::ComputePipeline; 2]>,
}

fn mip_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::ComputePipeline {
    let source = include_str!("../../shaders/viewport_shared/mips.wgsl");
    let source = if format == wgpu::TextureFormat::R32Float {
        source.replace("rgba16float", "r32float").into()
    } else {
        source.into()
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("viewport mip ABI"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("viewport mip pipeline"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("viewport area mip filter"),
        source: wgpu::ShaderSource::Wgsl(source),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("viewport area mip filter"),
        layout: Some(&layout),
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl Runtime {
    /// Read just the extrema of the canonical height map. All geometry mips
    /// and welded seam samples are averages bounded by this range.
    pub(super) fn preview_height_range(&mut self, work: &Work, height: &Lease) -> Result<[f32; 2]> {
        let key = Arc::downgrade(&work.preview.as_ref().expect("preview").material);
        if let Some((old, range)) = &self.preview_mips.height_range
            && old.ptr_eq(&key)
        {
            return Ok(*range);
        }
        use wgpu::TextureUsages as U;
        let texture = height.texture();
        let mut extent = Extent {
            width: texture.width(),
            height: texture.height(),
        };
        let mut allocations = Vec::new();
        loop {
            extent.width = extent.width.div_ceil(8);
            extent.height = extent.height.div_ceil(8);
            allocations.push(AllocationDesc::Texture {
                extent,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: U::TEXTURE_BINDING | U::STORAGE_BINDING | U::COPY_SRC,
            });
            if extent.width == 1 && extent.height == 1 {
                break;
            }
        }
        allocations.push(AllocationDesc::Readback {
            extent,
            bytes_per_pixel: 16,
        });
        let mut leases = self.allocate(&allocations)?;
        let pipelines = self.preview_mips.range_pipelines.get_or_insert_with(|| {
            let bindings = self
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("viewport height bounds"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::StorageTexture {
                                access: wgpu::StorageTextureAccess::WriteOnly,
                                format: wgpu::TextureFormat::Rgba32Float,
                                view_dimension: wgpu::TextureViewDimension::D2,
                            },
                            count: None,
                        },
                    ],
                });
            let layout = self
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("viewport height bounds"),
                    bind_group_layouts: &[Some(&bindings)],
                    immediate_size: 0,
                });
            let module = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("viewport height bounds"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!("../../shaders/viewport_shared/shadow_bounds.wgsl").into(),
                    ),
                });
            ["from_height", "from_range"].map(|entry| {
                self.device
                    .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some("viewport height bounds"),
                        layout: Some(&layout),
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        cache: None,
                    })
            })
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let (readback, levels) = leases.split_last().expect("height range and readback");
        let input = texture.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(1),
            ..Default::default()
        });
        let mut source = &input;
        for (index, level) in levels.iter().enumerate() {
            let pipeline = &pipelines[usize::from(index > 0)];
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("viewport height bounds"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(level.view()),
                    },
                ],
            });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            let target = level.texture();
            pass.dispatch_workgroups(target.width(), target.height(), 1);
            source = level.view();
        }
        let buffer = readback.buffer().clone();
        encoder.copy_texture_to_buffer(
            levels.last().unwrap().texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout::default(),
            },
            size(extent),
        );
        leases.push(height.clone());
        let (_, done, _) = self.submit(encoder, &leases)?;
        self.shared.lock().unwrap().compute_submissions += 1;
        self.wait(&done)?;
        if !self.current(work) {
            return Err(Failure::Cancelled);
        }
        let (tx, rx) = bounded(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.try_send(result);
            });
        self.wait(&rx)?
            .map_err(|error| GpuError(error.to_string()))?;
        let range = buffer
            .slice(..)
            .get_mapped_range()
            .map(|bytes| bytemuck::pod_read_unaligned(&bytes[..8]));
        buffer.unmap();
        let range = range.map_err(|error| GpuError(error.to_string()))?;
        self.preview_mips.height_range = Some((key, range));
        Ok(range)
    }

    pub(super) fn filtered_material(
        &mut self,
        work: &Work,
        maps: [Lease; 6],
    ) -> Result<[Lease; 6]> {
        // Pool allocation IDs and per-document request counters can both be
        // reused. Weak bundle identity cannot alias a replacement allocation.
        let key = Arc::downgrade(&work.preview.as_ref().expect("preview").material);
        if let Some((old, filtered)) = &self.preview_mips.cached
            && old.ptr_eq(&key)
        {
            return Ok(filtered.clone());
        }
        // The previous cache stays visible to admission/eviction until allocation.
        use wgpu::TextureFormat::{R32Float, Rgba16Float};
        // Geometry and seam welds use the full-precision height chain. In
        // particular, an arbitrary constant midlevel must remain identity.
        let descriptions: [_; 6] = std::array::from_fn(|i| {
            let texture = maps[i].texture();
            let extent = Extent {
                width: texture.width(),
                height: texture.height(),
            };
            if i == 5 {
                AllocationDesc::ScalarMipTexture { extent }
            } else {
                AllocationDesc::MipTexture { extent }
            }
        });
        let filtered = self.allocate(&descriptions)?;
        let pipelines = self.preview_mips.pipelines.get_or_insert_with(|| {
            [Rgba16Float, R32Float].map(|format| mip_pipeline(&self.device, format))
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (source, target) in maps.iter().zip(&filtered) {
            let pipeline = &pipelines[usize::from(target.texture().format() == R32Float)];
            for level in 0..target.texture().mip_level_count() {
                let view = |texture: &wgpu::Texture, mip| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: mip,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                };
                let input = if level == 0 {
                    view(source.texture(), 0)
                } else {
                    view(target.texture(), level - 1)
                };
                let output = view(target.texture(), level);
                let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("viewport mip level"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&input),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&output),
                        },
                    ],
                });
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(
                    (target.texture().width() >> level).max(1).div_ceil(8),
                    (target.texture().height() >> level).max(1).div_ceil(8),
                    1,
                );
            }
        }
        let mut leases = filtered.clone();
        leases.extend(maps);
        let (_, done, _) = self.submit(encoder, &leases)?;
        self.shared.lock().unwrap().compute_submissions += 1;
        self.wait(&done)?;
        if !self.current(work) {
            return Err(Failure::Cancelled);
        }
        let filtered: [Lease; 6] = filtered
            .try_into()
            .unwrap_or_else(|_| unreachable!("six maps"));
        self.preview_mips.cached = Some((key, filtered.clone()));
        Ok(filtered)
    }
}
