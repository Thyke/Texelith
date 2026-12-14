//! Seamless-tiling plans: base, method and their validation.

use super::{Boundary, range, splat};
use crate::CoreError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SeamlessBase {
    OffsetBlend { overlap: f32 },
    Splat { seed: u32, grid: u32, overlap: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SeamlessMethod {
    OffsetBlend { overlap: f32 },
    Splat { seed: u32, grid: u32, overlap: f32 },
    Histogram { base: SeamlessBase, strength: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamlessPlan {
    pub method: SeamlessMethod,
    pub boundary: Boundary,
}

impl SeamlessBase {
    pub fn validate(&self) -> Result<(), CoreError> {
        match *self {
            Self::OffsetBlend { overlap } => range(overlap, 0.1, 0.5),
            Self::Splat { grid, overlap, .. } => splat(grid, overlap),
        }
    }
}

impl SeamlessMethod {
    pub fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::OffsetBlend { overlap } => range(*overlap, 0.1, 0.5),
            Self::Splat { grid, overlap, .. } => splat(*grid, *overlap),
            Self::Histogram { base, strength } => {
                base.validate()?;
                range(*strength, 0.0, 1.0)
            }
        }
    }
}
