//! Shared scalar mask kernels for fused smart masks and individual stack stages.
use crate::{NodeUniform, executor::common_layout_with_uniform};
use bytemuck::{Pod, Zeroable};
use texelith_core::{Extent, GradientStop, MaskSource, MaterialNodeParams};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct MaskUniform {
    pub node: NodeUniform,
    // Each vec4 packs two (position, value) pairs at WGSL uniform alignment.
    stops: [[f32; 4]; GradientStop::MAX_COUNT / 2],
}

pub(crate) const UNIFORM_BYTES: u64 = std::mem::size_of::<MaskUniform>() as u64;

pub(crate) fn uniform(
    extent: Extent,
    source_extent: Extent,
    params: &MaterialNodeParams,
) -> MaskUniform {
    let mut stops_uniform = [[0.0; 4]; GradientStop::MAX_COUNT / 2];
    if let MaterialNodeParams::MaskStage { kernel, .. } = params {
        use texelith_core::{MaskComponent as C, MaskKernel as K, MaskModifier as M};
        let mut u = NodeUniform::new(extent, source_extent);
        u.flags[0] = match *kernel {
            K::Mesh { ref source, .. } => match *source {
                C::MeshCurvature { mode } => {
                    u.flags[1] = u32::from(mode == texelith_core::CurvatureMode::Cavities);
                    16
                }
                C::MeshAo => 17,
                C::MeshNormalDirection {
                    direction,
                    threshold,
                    softness,
                } => {
                    u.parameters = [direction[0], direction[1], direction[2], threshold];
                    u.reserved[0] = softness.to_bits();
                    18
                }
                C::MeshPositionGradient {
                    axis,
                    offset,
                    softness,
                } => {
                    u.flags[1] = axis as u32;
                    u.parameters = [offset, softness, 0., 0.];
                    19
                }
                C::MeshId { colour, tolerance } => {
                    u.parameters = [colour[0], colour[1], colour[2], tolerance];
                    20
                }
                C::MeshNoise {
                    scale,
                    octaves,
                    seed,
                } => {
                    // The noise stage over the baked position (mask.wgsl,
                    // `filtered_noise`): value noise on a 1024-period lattice.
                    u.flags = [2, 0, 1024, seed];
                    u.reserved[0] = octaves;
                    u.reserved[1] = 1;
                    u.parameters[0] = scale as f32;
                    2
                }
                _ => unreachable!("validated mesh mask"),
            },
            K::Generate(C::Height | C::Curvature { .. } | C::Paint { white: false }) => 0,
            // A white Paint component's raster holds what its strokes hid.
            K::Generate(C::Paint { white: true }) => 6,
            K::Generate(C::AmbientOcclusion { detail }) => {
                u.parameters[3] = (1.0 - detail) * 5.0;
                1
            }
            K::Generate(C::Noise {
                kind,
                scale,
                octaves,
                seed,
            }) => {
                u.flags = [2, kind as u32, scale, seed];
                u.reserved[0] = octaves;
                2
            }
            K::Generate(C::Solid { value }) => {
                u.parameters[0] = value;
                3
            }
            K::Generate(C::PositionGradient {
                angle,
                offset,
                softness,
                mirror,
            }) => {
                let (sin, cos) = angle.to_radians().sin_cos();
                u.parameters = [cos, -sin, offset, softness];
                u.flags[1] = u32::from(mirror);
                14
            }
            K::Generate(C::NormalDirection {
                angle,
                tilt,
                softness,
            }) => {
                let (sin, cos) = angle.to_radians().sin_cos();
                u.parameters = [
                    cos,
                    sin,
                    tilt.to_radians(),
                    softness * std::f32::consts::FRAC_PI_2,
                ];
                15
            }
            K::Generate(C::Layer { channel, .. } | C::BaseMap { channel, .. }) => {
                if channel == texelith_core::LayerMaskChannel::AlbedoLuminance {
                    9
                } else {
                    0
                }
            }
            K::Generate(C::TextureMap {
                ref image,
                channel,
                tiling,
                offset,
                ..
            }) => {
                u.flags[1] = channel as u32;
                u.flags[2] = tiling;
                u.flags[3] = u32::from(
                    image.source.interpretation == texelith_core::InputInterpretation::SrgbPhoto,
                );
                u.parameters[..2].copy_from_slice(&offset.map(|v| v.rem_euclid(1.0)));
                10
            }
            K::Generate(C::Pattern {
                kind,
                scale,
                angle,
                width,
                softness,
                offset_x,
                offset_y,
                seed,
            }) => {
                let (sin, cos) = angle.to_radians().sin_cos();
                u.flags = [21, kind as u32, scale, seed];
                u.parameters = [cos, -sin, width, softness];
                u.reserved[0] = offset_x.to_bits();
                u.reserved[1] = offset_y.to_bits();
                21
            }
            K::Generate(_) => unreachable!("mesh components use a bound mesh stage"),
            K::Normalize | K::Modify(M::Normalize) => {
                unreachable!("normalize uses the min/max reduction")
            }
            K::Combine { op, opacity } => {
                u.flags[1] = op as u32;
                u.parameters[0] = opacity;
                4
            }
            K::Modify(M::Levels { low, high }) => {
                u.parameters = [low, high, 0.0, 0.0];
                5
            }
            K::Modify(M::Invert) => 6,
            K::Modify(M::Projection {
                scale,
                offset,
                rotation,
            }) => {
                u = crate::material_layer::placement_uniform(
                    extent,
                    texelith_core::Placement {
                        scale,
                        offset,
                        rotation,
                        ..Default::default()
                    },
                );
                11
            }
            K::Modify(M::Blur { radius_px }) => {
                u.parameters[0] = radius_px;
                7
            }
            K::Modify(M::Clamp { min, max }) => {
                u.parameters = [min, max, 0.0, 0.0];
                8
            }
            K::Modify(M::GradientRemap { ref stops }) => {
                u.flags[1] = stops.len() as u32;
                let (pairs, _) = stops_uniform.as_flattened_mut().as_chunks_mut::<2>();
                for (stop, pair) in stops.iter().zip(pairs) {
                    *pair = [stop.position, stop.value];
                }
                12
            }
            K::Modify(M::Distort {
                strength,
                scale,
                seed,
                kind,
            }) => {
                u.parameters[0] = strength;
                u.flags = [13, kind as u32, scale, seed];
                13
            }
        };
        return MaskUniform {
            node: u,
            stops: stops_uniform,
        };
    }
    let MaterialNodeParams::SmartMask {
        source,
        detail,
        invert,
        low,
        high,
        breakup,
        noise_scale,
        seed,
        ..
    } = *params
    else {
        unreachable!("registered smart mask")
    };
    let mut uniform = NodeUniform::new(extent, source_extent);
    uniform.reserved[0] = u32::from(params.bypass_mask_levels());
    uniform.parameters = [low, high, breakup, (1.0 - detail) * 5.0];
    uniform.flags = [
        match source {
            MaskSource::Edges | MaskSource::Cavities | MaskSource::Height => 0,
            MaskSource::AmbientOcclusion => 1,
            MaskSource::Noise => 2,
        },
        u32::from(invert),
        noise_scale,
        seed,
    ];
    MaskUniform {
        node: uniform,
        stops: stops_uniform,
    }
}

pub(crate) fn pipeline(device: &wgpu::Device, expanded: bool) -> wgpu::ComputePipeline {
    let label = Some("smart mask");
    let common = common_layout_with_uniform(device, wgpu::TextureFormat::R32Float, UNIFORM_BYTES);
    let field = expanded.then(|| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mask component field"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        })
    });
    let mut layouts = vec![Some(&common)];
    if let Some(field) = &field {
        layouts.push(Some(field));
    }
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label,
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../material_layer/placement.wgsl"),
                include_str!("noise.wgsl"),
                include_str!("mask.wgsl")
            )
            .into(),
        ),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: Some(&layout),
        module: &shader,
        entry_point: Some(if expanded { "stack_main" } else { "main" }),
        compilation_options: Default::default(),
        cache: None,
    })
}
