//! Mask sources, modes and the kernel parameters of mask-producing nodes.

use super::{OutputPort, invalid, range};
use crate::{CoreError, InputInterpretation};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMode {
    Replace,
    Add,
    Subtract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskSource {
    Edges,
    Cavities,
    AmbientOcclusion,
    Height,
    Noise,
}

impl MaskSource {
    pub(crate) fn input(self) -> Option<OutputPort> {
        match self {
            Self::Edges => Some(OutputPort::Edge),
            Self::Cavities => Some(OutputPort::Cavity),
            Self::AmbientOcclusion => Some(OutputPort::Ao),
            Self::Height => Some(OutputPort::Height),
            Self::Noise => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MaskKernel {
    Generate(crate::MaskComponent),
    Mesh {
        source: crate::MaskComponent,
        maps: crate::MeshMapKey,
    },
    Combine {
        op: crate::MaskOp,
        opacity: f32,
    },
    Modify(crate::MaskModifier),
    Normalize,
}

impl MaskKernel {
    pub(crate) fn validate(&self) -> Result<(), CoreError> {
        use crate::{MaskComponent as C, MaskModifier as M};
        if let Self::Generate(source) = self
            && let Some(adjust) = source.texture_adjustments()
        {
            range(adjust.min, 0.0, 1.0)?;
            range(adjust.max, adjust.min, 1.0)?;
        }
        match *self {
            Self::Mesh { ref source, maps } => {
                if !source.is_mesh_component() {
                    return Err(invalid("a mesh mask needs a mesh component"));
                }
                maps.validate()?;
                Self::Generate(source.clone()).validate()
            }
            Self::Generate(C::MeshNormalDirection {
                direction,
                threshold,
                softness,
            }) => {
                for value in direction {
                    range(value, -1.0, 1.0)?;
                }
                if direction.iter().map(|v| v * v).sum::<f32>() < 1e-8 {
                    return Err(invalid("mesh mask direction must be nonzero"));
                }
                range(threshold, -1.0, 1.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::MeshPositionGradient {
                offset, softness, ..
            }) => {
                range(offset, 0.0, 1.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::MeshNoise { scale, octaves, .. })
                if !(1..=64).contains(&scale) || !(1..=8).contains(&octaves) =>
            {
                Err(invalid("invalid mesh noise scale or octaves"))
            }
            Self::Generate(C::MeshId { colour, tolerance }) => {
                for value in colour {
                    range(value, 0.0, 1.0)?;
                }
                range(tolerance, 0.0, 1.0)
            }
            Self::Generate(C::Curvature { detail, .. } | C::AmbientOcclusion { detail }) => {
                range(detail, 0.0, 1.0)
            }
            Self::Generate(C::Solid { value }) => range(value, 0.0, 1.0),
            Self::Generate(C::PositionGradient {
                angle,
                offset,
                softness,
                ..
            }) => {
                range(angle, 0.0, 360.0)?;
                range(offset, -1.0, 1.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::NormalDirection {
                angle,
                tilt,
                softness,
            }) => {
                range(angle, 0.0, 360.0)?;
                range(tilt, 0.0, 90.0)?;
                range(softness, 0.0, 1.0)
            }
            Self::Generate(C::Noise { scale, octaves, .. })
                if !(1..=64).contains(&scale) || !(1..=8).contains(&octaves) =>
            {
                Err(invalid("invalid mask noise scale or octaves"))
            }
            Self::Generate(C::TextureMap {
                ref image,
                tiling,
                offset,
                ..
            }) => {
                if !(1..=16).contains(&tiling)
                    || !offset.into_iter().all(f32::is_finite)
                    || image.source.interpretation == InputInterpretation::LinearNormal
                {
                    return Err(invalid("invalid mask texture parameters"));
                }
                image.source.extent.validate()
            }
            Self::Generate(C::Pattern {
                scale,
                angle,
                width,
                softness,
                offset_x,
                offset_y,
                ..
            }) => {
                if !(1..=64).contains(&scale) {
                    return Err(invalid("invalid mask pattern scale"));
                }
                range(angle, 0.0, 360.0)?;
                range(width, 0.0, 1.0)?;
                range(softness, 0.0, 1.0)?;
                range(offset_x, -1.0, 1.0)?;
                range(offset_y, -1.0, 1.0)
            }
            Self::Generate(C::BaseMap {
                channel: crate::LayerMaskChannel::Coverage,
                ..
            }) => Err(invalid("base map requires a material channel")),
            Self::Combine { opacity, .. } => range(opacity, 0.0, 1.0),
            Self::Modify(M::Levels { low, high }) => {
                range(low, 0.0, 1.0)?;
                range(high, 0.0, 1.0)?;
                if low >= high {
                    return Err(invalid("invalid mask levels"));
                }
                Ok(())
            }
            Self::Modify(M::Clamp { min, max }) => {
                range(min, 0.0, 1.0)?;
                range(max, min, 1.0)
            }
            Self::Modify(M::Blur { radius_px }) => range(radius_px, 0.0, 2048.0),
            // A stack's Normalize item compiles to the dedicated reduction stage.
            Self::Modify(M::Normalize) => Err(invalid("normalize is its own mask stage")),
            Self::Modify(M::GradientRemap { ref stops }) => {
                if !(1..=crate::GradientStop::MAX_COUNT).contains(&stops.len())
                    || stops
                        .windows(2)
                        .any(|pair| pair[0].position > pair[1].position)
                {
                    return Err(invalid("mask remap requires 1..=8 sorted stops"));
                }
                for stop in stops {
                    range(stop.position, 0.0, 1.0)?;
                    range(stop.value, 0.0, 1.0)?;
                }
                Ok(())
            }
            Self::Modify(M::Distort {
                strength,
                scale,
                kind,
                ..
            }) => {
                if !(1..=64).contains(&scale) || kind == crate::NoiseKind::Worley {
                    return Err(invalid("invalid mask distort noise"));
                }
                range(strength, 0.0, 0.25)
            }
            Self::Modify(M::Projection {
                scale,
                offset,
                rotation,
            }) => crate::Placement {
                scale,
                offset,
                rotation,
                ..Default::default()
            }
            .validate(),
            _ => Ok(()),
        }
    }
}
