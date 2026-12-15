//! The typed parameters of every material node kind, with their validation and accessors.

use super::{
    Boundary, LayerBlend, MaskKernel, MaskMode, MaskSource, NormalConvention, NormalFilter,
    OutputPort, SeamlessMethod, WHITE_BALANCE_RANGE, bands, default_frequency_radius, default_one,
    default_softness, default_true, finite, invalid, is_default_frequency_radius, is_one,
    is_paint_default, is_zero, paint_boundary, positive, range,
};
use crate::{
    CoreError, Extent, InputInterpretation, NodeId, NodeParams, ParameterId, SourceDescriptor,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum MaterialNodeParams {
    SolidSource {
        values: crate::SolidValues,
        extent: Extent,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        placeholder: bool,
    },
    /// A compiled scalar mask operation. The output stage also records the
    /// authored items so graph snapshots retain disabled items and their IDs.
    MaskStage {
        kernel: MaskKernel,
        extent: Extent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Box<crate::MaskStack>>,
    },
    SmartMask {
        source: MaskSource,
        #[serde(default = "crate::document::default_detail")]
        detail: f32,
        invert: bool,
        low: f32,
        high: f32,
        breakup: f32,
        noise_scale: u32,
        seed: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Box<crate::MaskStack>>,
    },
    /// Schema-1 luminance/linear-red source, never promoted to color implicitly.
    LegacySource(SourceDescriptor),
    ColorSource(SourceDescriptor),
    /// A photo colour source with a per-channel white-balance gain on its
    /// linear colour, applied before any map derives from it. A gain of one
    /// is always stored as plain `ColorSource`, so existing graphs are unchanged.
    BalancedColorSource {
        source: SourceDescriptor,
        gain: [f32; 3],
    },
    HeightSource(SourceDescriptor),
    /// Linear image data with a typed scalar output for a PBR surface.
    ScalarSource {
        source: SourceDescriptor,
        channel: OutputPort,
    },
    NormalSource {
        source: SourceDescriptor,
        convention: NormalConvention,
    },
    HeightFromAlbedo {
        band_weights: Vec<f32>,
        coarse_weight: f32,
        remove_coarse: bool,
        boundary: Boundary,
    },
    /// Explicit global min/max remap to [0, 1]; constant input becomes 0.5.
    /// Numeric height imports keep their original range unless this is requested.
    NormalizeHeight {},
    NormalFromHeight {
        strength: f32,
        filter: NormalFilter,
        scale_weights: Vec<f32>,
        boundary: Boundary,
        convention: NormalConvention,
    },
    HeightFromNormal {
        boundary: Boundary,
        v_cycles: u32,
        pre_smooth: u32,
        post_smooth: u32,
        coarsest_iterations: u32,
        relative_tolerance: f32,
        absolute_tolerance: f32,
    },
    HorizonAo {
        directions: u32,
        steps: u32,
        radius_source_px: f32,
        bias: f32,
        boundary: Boundary,
    },
    Curvature {
        edge_scale: f32,
        cavity_scale: f32,
        boundary: Boundary,
    },
    Roughness {
        curve: Vec<[f32; 2]>,
        base: f32,
        invert: bool,
    },
    Metallic {
        picked_color: [f32; 3],
        radius: f32,
        threshold: f32,
        feather: f32,
        mask_mode: MaskMode,
    },
    GroupLayer {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        /// Colour (albedo) blend of the group's composited result over the
        /// stack below it; the other channels mix normally.
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        extent: Extent,
        children: Vec<NodeId>,
    },
    MaterialLayer {
        /// Colour (albedo) blend mode. The other channels' modes live in
        /// `channels` (B-2).
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        /// The first material of a mix backed by a preview placeholder.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        full_coverage: bool,
        #[serde(default, skip_serializing_if = "crate::Placement::is_identity")]
        placement: crate::Placement,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        box_maps: Option<crate::MeshMapKey>,
        #[serde(default, skip_serializing_if = "crate::LayerChannels::is_identity")]
        channels: crate::LayerChannels,
        #[serde(default, skip_serializing_if = "crate::SurfaceBinding::is_generated")]
        surface: crate::SurfaceBinding,
        ordinal: u32,
        opacity: f32,
        visible: bool,
        extent: Extent,
        #[serde(default = "default_true")]
        height_blend: bool,
        #[serde(default)]
        offset: f32,
        #[serde(default = "default_softness")]
        softness: f32,
        #[serde(default)]
        cover_from_above: bool,
        #[serde(default = "default_one")]
        height_scale: f32,
        /// How much the layer's height conforms to the stack height below it,
        /// in `0..=1`. See the height blend in `material_layer/blend.wgsl`.
        #[serde(default, skip_serializing_if = "is_zero")]
        wrap: f32,
        /// How much of the stack height's fine relief stays visible through
        /// the covered area, in `0..=1`. The added high-pass is
        /// `w * (1 - wrap) * preserve_details * (base_h - lowpass(base_h))`:
        /// a fully wrapped layer already takes the underlying relief.
        #[serde(default, skip_serializing_if = "is_zero")]
        preserve_details: f32,
        #[serde(default, skip_serializing_if = "is_zero")]
        blur_underlying: f32,
        #[serde(
            default = "default_frequency_radius",
            skip_serializing_if = "is_default_frequency_radius"
        )]
        frequency_radius: f32,
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        frequency_low: f32,
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        frequency_high: f32,
    },
    DecalLayer {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        extent: Extent,
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        #[serde(default = "default_true")]
        wrap: bool,
        roughness: Option<f32>,
        metallic: Option<f32>,
        height: Option<f32>,
    },
    PaintLayer {
        ordinal: u32,
        opacity: f32,
        visible: bool,
        #[serde(default, skip_serializing_if = "LayerBlend::is_normal")]
        blend: LayerBlend,
        boundary: Boundary,
        extent: Extent,
        stroke_digest: [u8; 32],
        strokes: Vec<crate::PaintStroke>,
    },
    PaintMask {
        #[serde(default = "paint_boundary", skip_serializing_if = "is_paint_default")]
        boundary: Boundary,
        extent: Extent,
        stroke_digest: [u8; 32],
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        strokes: Vec<crate::BrushStroke>,
    },
    Levels {
        black: f32,
        white: f32,
        gamma: f32,
        boundary: Boundary,
    },
    Blur {
        sigma_source_px: f32,
        boundary: Boundary,
    },
    Seamless {
        method: SeamlessMethod,
        boundary: Boundary,
    },
}

impl MaterialNodeParams {
    pub fn maximum_stroke_id(&self) -> Option<u64> {
        match self {
            Self::PaintMask { strokes, .. } => strokes.iter().map(|s| s.id.0).max(),
            Self::PaintLayer { strokes, .. } => strokes.iter().map(|s| s.stroke.id.0).max(),
            _ => None,
        }
    }

    pub fn has_projected_strokes(&self, mesh_hash: [u8; 32]) -> bool {
        let uses_mesh = |s: &crate::BrushStroke| {
            s.projected
                .as_ref()
                .is_some_and(|p| p.mesh_hash == mesh_hash)
        };
        match self {
            Self::PaintMask { strokes, .. } => strokes.iter().any(uses_mesh),
            Self::PaintLayer { strokes, .. } => strokes.iter().any(|s| uses_mesh(&s.stroke)),
            _ => false,
        }
    }
    /// K25 always has Levels. A fused authored stack can omit the operation.
    pub fn bypass_mask_levels(&self) -> bool {
        matches!(self, Self::SmartMask { document: Some(stack), .. } if !stack.evaluated().any(|i|
            matches!(i.kind, crate::MaskItemKind::Modifier(crate::MaskModifier::Levels { .. }))))
    }
    pub fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::SolidSource { values, extent, .. } => {
                extent.validate()?;
                values.validate()
            }
            Self::LegacySource(source) => NodeParams::Source(source.clone()).validate(),
            Self::ScalarSource { source, channel } => {
                if !matches!(
                    channel,
                    OutputPort::Roughness | OutputPort::Metallic | OutputPort::Ao
                ) || source.interpretation != InputInterpretation::LinearHeight
                {
                    return Err(invalid("invalid scalar source interpretation or output"));
                }
                source.extent.validate()
            }
            Self::BalancedColorSource { source, gain } => {
                source.extent.validate()?;
                if source.interpretation != InputInterpretation::SrgbPhoto {
                    return Err(invalid(
                        "source interpretation does not match its semantic type",
                    ));
                }
                if !gain.iter().all(|g| WHITE_BALANCE_RANGE.contains(g)) {
                    return Err(invalid("white balance gain out of range"));
                }
                Ok(())
            }
            Self::ColorSource(source)
            | Self::HeightSource(source)
            | Self::NormalSource { source, .. } => {
                source.extent.validate()?;
                let expected = match self {
                    Self::ColorSource(_) => InputInterpretation::SrgbPhoto,
                    Self::HeightSource(_) => InputInterpretation::LinearHeight,
                    _ => InputInterpretation::LinearNormal,
                };
                if source.interpretation != expected {
                    return Err(invalid(
                        "source interpretation does not match its semantic type",
                    ));
                }
                Ok(())
            }
            Self::HeightFromAlbedo {
                band_weights,
                coarse_weight,
                ..
            } => {
                bands(band_weights)?;
                finite(*coarse_weight)
            }
            Self::NormalizeHeight {} => Ok(()),
            Self::MaskStage { kernel, extent, .. } => {
                extent.validate()?;
                if matches!(kernel, MaskKernel::Generate(source) if source.is_mesh_component()) {
                    return Err(invalid("mesh component requires a bound mesh mask stage"));
                }
                kernel.validate()
            }
            Self::SmartMask {
                detail,
                low,
                high,
                breakup,
                noise_scale,
                ..
            } => {
                range(*detail, 0.0, 1.0)?;
                range(*low, 0.0, 1.0)?;
                range(*high, 0.0, 1.0)?;
                if low >= high || !(1..=64).contains(noise_scale) {
                    return Err(invalid("invalid smart mask interval or noise scale"));
                }
                range(*breakup, 0.0, 1.0)
            }
            Self::NormalFromHeight {
                strength,
                scale_weights,
                ..
            } => {
                ParameterId::Strength.validate(*strength)?;
                bands(scale_weights)
            }
            Self::HeightFromNormal {
                v_cycles,
                pre_smooth,
                post_smooth,
                coarsest_iterations,
                relative_tolerance,
                absolute_tolerance,
                ..
            } => {
                if !(1..=16).contains(v_cycles)
                    || *pre_smooth == 0
                    || *post_smooth == 0
                    || *coarsest_iterations == 0
                {
                    return Err(invalid("invalid solver iteration budget"));
                }
                positive(*relative_tolerance)?;
                positive(*absolute_tolerance)
            }
            Self::HorizonAo {
                directions,
                steps,
                radius_source_px,
                bias,
                ..
            } => {
                if !(4..=32).contains(directions) || !(4..=32).contains(steps) {
                    return Err(invalid("AO directions and steps must be in 4..=32"));
                }
                range(*radius_source_px, 1.0, 512.0)?;
                range(*bias, 0.0, f32::MAX)
            }
            Self::Curvature {
                edge_scale,
                cavity_scale,
                ..
            } => {
                range(*edge_scale, 0.0, f32::MAX)?;
                range(*cavity_scale, 0.0, f32::MAX)
            }
            Self::Roughness { curve, base, .. } => {
                if !(2..=16).contains(&curve.len()) {
                    return Err(invalid("roughness curve requires 2..=16 knots"));
                }
                for [x, y] in curve {
                    range(*x, 0.0, 1.0)?;
                    range(*y, 0.0, 1.0)?;
                }
                if curve.windows(2).any(|pair| pair[0][0] >= pair[1][0]) {
                    return Err(invalid("roughness curve abscissas must strictly increase"));
                }
                range(*base, 0.0, 1.0)
            }
            Self::Metallic {
                picked_color,
                radius,
                threshold,
                feather,
                ..
            } => {
                for value in picked_color {
                    range(*value, 0.0, 1.0)?;
                }
                range(*radius, 0.0, 3.0_f32.sqrt())?;
                range(*threshold, 0.0, 1.0)?;
                range(*feather, 0.0, f32::MAX)
            }
            Self::GroupLayer {
                ordinal,
                opacity,
                extent,
                ..
            } => {
                if *ordinal == 0 {
                    return Err(invalid("group ordinals start at one"));
                }
                extent.validate()?;
                range(*opacity, 0.0, 1.0)
            }
            Self::MaterialLayer {
                ordinal,
                opacity,
                extent,
                height_blend,
                offset,
                softness,
                height_scale,
                wrap,
                preserve_details,
                blur_underlying,
                frequency_radius,
                frequency_low,
                frequency_high,
                surface,
                placement,
                box_maps,
                channels,
                ..
            } => {
                placement.validate()?;
                if let crate::PlacementMode::Strip(strip) = placement.mode {
                    strip.validate(*extent)?;
                }
                if let Some(maps) = box_maps {
                    maps.validate()?;
                    if placement.projection.is_uv() {
                        return Err(invalid("Box maps require Box projection"));
                    }
                }
                channels.validate()?;
                match surface {
                    crate::SurfaceBinding::Imported {
                        region: Some([u0, v0, u1, v1]),
                        ..
                    } if ![u0, v0, u1, v1]
                        .into_iter()
                        .all(|v| (0.0..=1.0).contains(v))
                        || u0 >= u1
                        || v0 >= v1 =>
                    {
                        return Err(invalid("invalid atlas region"));
                    }
                    crate::SurfaceBinding::Solid(v) => v.validate()?,
                    crate::SurfaceBinding::Noise(v) => v.validate()?,
                    crate::SurfaceBinding::Liquid(v) => {
                        v.validate()?;
                        if *height_blend {
                            return Err(invalid("liquid uses fill coverage"));
                        }
                    }
                    _ => {}
                }
                if *ordinal == 0 {
                    return Err(invalid("material layer ordinals start at one"));
                }
                extent.validate()?;
                range(*opacity, 0.0, 1.0)?;
                range(*offset, -1.0, 1.0)?;
                range(*softness, 0.0, 1.0)?;
                range(*height_scale, 0.0, 4.0)?;
                range(*wrap, 0.0, 1.0)?;
                range(*preserve_details, 0.0, 1.0)?;
                range(*blur_underlying, 0.0, 128.0)?;
                range(*frequency_radius, 0.0, 128.0)?;
                range(*frequency_low, 0.0, 2.0)?;
                range(*frequency_high, 0.0, 2.0)
            }
            Self::DecalLayer {
                ordinal,
                opacity,
                extent,
                center,
                size,
                rotation,
                roughness,
                metallic,
                height,
                ..
            } => {
                if *ordinal == 0
                    || !center.iter().all(|v| v.is_finite())
                    || !rotation.is_finite()
                    || !size.iter().all(|v| *v > 0.0 && *v <= 8.0)
                {
                    return Err(invalid("invalid decal ordinal or transform"));
                }
                for value in [Some(*opacity), *roughness, *metallic, *height]
                    .into_iter()
                    .flatten()
                {
                    range(value, 0.0, 1.0)?;
                }
                extent.validate()
            }
            Self::PaintLayer {
                ordinal,
                opacity,
                extent,
                stroke_digest,
                strokes,
                ..
            } => {
                if *ordinal == 0 {
                    return Err(invalid("paint ordinals start at one"));
                }
                range(*opacity, 0.0, 1.0)?;
                extent.validate()?;
                let mut ids = std::collections::BTreeSet::new();
                if strokes.iter().any(|s| !ids.insert(s.stroke.id.0)) {
                    return Err(invalid("duplicate stroke ID"));
                }
                if crate::paint_stroke_digest(strokes)? != *stroke_digest {
                    return Err(invalid("paint digest does not match vector data"));
                }
                Ok(())
            }
            Self::PaintMask {
                extent,
                stroke_digest,
                strokes,
                ..
            } => {
                extent.validate()?;
                let mut ids = std::collections::BTreeSet::new();
                for stroke in strokes {
                    if !ids.insert(stroke.id.0) {
                        return Err(invalid("duplicate stroke ID"));
                    }
                }
                // Digest-only schema-2 masks remain readable with their original
                // cache identity. Vector-bearing masks must prove their identity.
                if !strokes.is_empty() && crate::stroke_digest(strokes)? != *stroke_digest {
                    return Err(invalid("stroke digest does not match vector data"));
                }
                Ok(())
            }
            Self::Levels {
                black,
                white,
                gamma,
                ..
            } => NodeParams::Levels {
                black: *black,
                white: *white,
                gamma: *gamma,
            }
            .validate(),
            Self::Blur {
                sigma_source_px, ..
            } => ParameterId::SigmaSourcePx.validate(*sigma_source_px),
            Self::Seamless { method, .. } => method.validate(),
        }
    }

    /// Convention of a normal-valued output. Consumers resolve it from the source
    /// reference and canonicalize once; no convention is inferred from a filename.
    pub const fn normal_convention(&self) -> Option<NormalConvention> {
        match self {
            Self::NormalSource { convention, .. } | Self::NormalFromHeight { convention, .. } => {
                Some(*convention)
            }
            _ => None,
        }
    }

    /// Decoded source and convention of an imported normal map.
    pub fn normal_source(&self) -> Option<(&SourceDescriptor, NormalConvention)> {
        match self {
            Self::NormalSource { source, convention } => Some((source, *convention)),
            _ => None,
        }
    }

    /// The linked image descriptor on a source node, for project relinking.
    pub fn linked_source_mut(&mut self) -> Option<&mut SourceDescriptor> {
        match self {
            Self::LegacySource(source)
            | Self::ColorSource(source)
            | Self::BalancedColorSource { source, .. }
            | Self::HeightSource(source)
            | Self::ScalarSource { source, .. }
            | Self::NormalSource { source, .. } => Some(source),
            _ => None,
        }
    }

    /// The photo descriptor of a colour source, with or without white balance.
    pub fn color_source(&self) -> Option<&SourceDescriptor> {
        match self {
            Self::ColorSource(source) | Self::BalancedColorSource { source, .. } => Some(source),
            _ => None,
        }
    }

    /// The white-balance gain of a colour source; one for a plain source.
    pub fn white_balance(&self) -> Option<[f32; 3]> {
        match self {
            Self::ColorSource(_) => Some([1.0; 3]),
            Self::BalancedColorSource { gain, .. } => Some(*gain),
            _ => None,
        }
    }

    /// A colour source with `gain`, stored as plain `ColorSource` at identity.
    pub fn balanced_color_source(source: SourceDescriptor, gain: [f32; 3]) -> Self {
        if gain == [1.0; 3] {
            Self::ColorSource(source)
        } else {
            Self::BalancedColorSource { source, gain }
        }
    }

    pub(super) fn source_extent(&self) -> Option<Extent> {
        match self {
            Self::LegacySource(source)
            | Self::ColorSource(source)
            | Self::BalancedColorSource { source, .. }
            | Self::HeightSource(source)
            | Self::ScalarSource { source, .. }
            | Self::NormalSource { source, .. } => Some(source.extent),
            Self::PaintMask { extent, .. }
            | Self::SolidSource { extent, .. }
            | Self::MaskStage { extent, .. }
            | Self::GroupLayer { extent, .. }
            | Self::PaintLayer { extent, .. }
            | Self::MaterialLayer { extent, .. }
            | Self::DecalLayer { extent, .. } => Some(*extent),
            _ => None,
        }
    }
}
