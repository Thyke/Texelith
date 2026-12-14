//! Height blend settings of a material layer and the detail-derivation helpers.

use crate::{MaskSource, MaterialNodeParams as P};
use serde::{Deserialize, Serialize};

/// How a material layer covers the stack below by height (K22, F-1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeightBlend {
    pub enabled: bool,
    pub offset: f32,
    pub softness: f32,
    pub cover_from_above: bool,
    pub scale: f32,
    /// How much the layer's height conforms to the stack below, `0..=1`.
    #[serde(default, skip_serializing_if = "crate::material::is_zero")]
    pub wrap: f32,
    /// How much of the stack's fine height relief stays visible, `0..=1`.
    #[serde(default, skip_serializing_if = "crate::material::is_zero")]
    pub preserve_details: f32,
    #[serde(default, skip_serializing_if = "crate::material::is_zero")]
    pub blur_underlying: f32,
    #[serde(
        default = "crate::material::default_frequency_radius",
        skip_serializing_if = "crate::material::is_default_frequency_radius"
    )]
    pub frequency_radius: f32,
    #[serde(
        default = "crate::material::default_one",
        skip_serializing_if = "crate::material::is_one"
    )]
    pub frequency_low: f32,
    #[serde(
        default = "crate::material::default_one",
        skip_serializing_if = "crate::material::is_one"
    )]
    pub frequency_high: f32,
}

pub(crate) const fn default_detail() -> f32 {
    0.25
}

pub(crate) fn default_levels(source: MaskSource) -> [f32; 2] {
    match source {
        MaskSource::AmbientOcclusion => [0.72, 0.97],
        _ => [0.2, 0.6],
    }
}

/// The private settings a smart mask's Detail control drives.
pub(crate) fn derive_detail(detail: f32, params: &mut crate::MaterialNodeParams) {
    match params {
        P::NormalFromHeight { scale_weights, .. } => {
            // Blend adjacent Gaussian pyramid levels while scrubbing the control.
            let level = 5.0 * (1.0 - detail);
            let lower = level.floor() as usize;
            scale_weights.clear();
            scale_weights.resize(level.ceil() as usize + 1, 0.0);
            scale_weights[lower] = 1.0 - level.fract();
            if level.fract() != 0.0 {
                scale_weights[lower + 1] = level.fract();
            }
        }
        P::Curvature {
            edge_scale,
            cavity_scale,
            ..
        } => {
            // UV-space derivatives can be much larger than the mask's unit range.
            *edge_scale = 0.04 * 8.0_f32.powf(detail);
            *cavity_scale = 0.033 * 10.0_f32.powf(detail);
        }
        P::HorizonAo {
            radius_source_px, ..
        } => {
            *radius_source_px = 128.0 * 0.0625_f32.powf(detail);
        }
        _ => {}
    }
}
