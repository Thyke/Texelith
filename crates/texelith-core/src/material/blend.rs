//! Blend modes of layers and of their height, surface and normal channels.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerBlend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Add,
    SoftLight,
    Subtract,
    Darken,
    Lighten,
}

impl LayerBlend {
    pub const ALL: [Self; 9] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::SoftLight,
        Self::Add,
        Self::Subtract,
        Self::Darken,
        Self::Lighten,
    ];

    pub(crate) fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Stable operation tag shared by cache keys and the GPU composite shaders
    /// (`layer_blend_ops.wgsl`). Normal is 0 and the first four tags predate B-2.
    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Multiply => 1,
            Self::Screen => 2,
            Self::Overlay => 3,
            Self::Add => 4,
            Self::SoftLight => 5,
            Self::Subtract => 6,
            Self::Darken => 7,
            Self::Lighten => 8,
        }
    }
}

/// How a material layer's height combines with the stack height below.
/// Add and Subtract use the layer height relative to its mid level (0.5)
/// times the height scale, so a flat layer changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeightBlendMode {
    #[default]
    Normal,
    Add,
    Subtract,
    Max,
    Min,
}

impl HeightBlendMode {
    pub const ALL: [Self; 5] = [
        Self::Normal,
        Self::Add,
        Self::Subtract,
        Self::Max,
        Self::Min,
    ];

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Operation tag in the shared blend tag space (see [`LayerBlend::tag`]).
    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Add => LayerBlend::Add.tag(),
            Self::Subtract => LayerBlend::Subtract.tag(),
            Self::Min => LayerBlend::Darken.tag(),
            Self::Max => LayerBlend::Lighten.tag(),
        }
    }
}

/// How a material layer's roughness and metallic combine with the stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurfaceBlendMode {
    #[default]
    Normal,
    Multiply,
    Add,
    Subtract,
    Min,
    Max,
}

impl SurfaceBlendMode {
    pub const ALL: [Self; 6] = [
        Self::Normal,
        Self::Multiply,
        Self::Add,
        Self::Subtract,
        Self::Min,
        Self::Max,
    ];

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// Operation tag in the shared blend tag space (see [`LayerBlend::tag`]).
    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Multiply => LayerBlend::Multiply.tag(),
            Self::Add => LayerBlend::Add.tag(),
            Self::Subtract => LayerBlend::Subtract.tag(),
            Self::Min => LayerBlend::Darken.tag(),
            Self::Max => LayerBlend::Lighten.tag(),
        }
    }
}

/// How a material layer's normal combines with the stack normal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalBlendMode {
    /// Replace by coverage.
    #[default]
    Normal,
    /// Bend the layer's normal by the stack normal, as a detail normal.
    Combine,
}

impl NormalBlendMode {
    pub const ALL: [Self; 2] = [Self::Normal, Self::Combine];
    /// Shader tag of Combine, outside the colour tag range.
    pub const COMBINE_TAG: u8 = 9;

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Combine => Self::COMBINE_TAG,
        }
    }
}
