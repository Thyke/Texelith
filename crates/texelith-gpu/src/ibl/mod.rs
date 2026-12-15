//! Deterministic, budgeted environment lighting (ADR 0008).
//! Cubes use six horizontal faces; specular mip rows are stacked vertically.
//! This keeps every byte in the existing 2D allocation ledger. Sampling
//! reprojects bilinear taps across face edges rather than clamping a face.
mod kernel;
use crate::{GpuError, pool::AllocationDesc};
pub use kernel::{IblKernel, PreparedIbl};
use std::sync::Arc;
use texelith_core::Extent;

pub const CUBE_SIZE: u32 = 256;
pub const DIFFUSE_SIZE: u32 = 32;
pub const SPECULAR_SIZE: u32 = 128;
pub const LUT_SIZE: u32 = 128;
pub const SPECULAR_SAMPLES: u32 = 128;
pub const DIFFUSE_SAMPLES: u32 = 64;
pub const MIP_COUNT: u32 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnvironmentPreset {
    #[default]
    Studio,
    Overcast,
    Indoors,
    Sunset,
    NightStreet,
    Fluorescent,
    Desert,
}

/// Validated immutable linear RGB pixels. Identity hashes canonical content,
/// dimensions and the fixed algorithm revision, never path or generation.
#[derive(Clone, Debug)]
pub struct Environment {
    extent: Extent,
    pixels: Arc<[[f32; 4]]>,
    key: [u64; 2],
    dominant_direction: Option<[f32; 3]>,
}
impl Environment {
    pub fn new(extent: Extent, rgb: &[[f32; 3]]) -> Result<Self, GpuError> {
        if extent.width == 0
            || extent.height == 0
            || extent.width > 2048
            || extent.height > 1024
            || rgb.len() != extent.width as usize * extent.height as usize
            || rgb
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || *v < 0.0 || *v > 65504.0)
        {
            return Err(GpuError(
                "environment requires bounded finite nonnegative linear HDR (<=65504)".into(),
            ));
        }
        let pixels: Arc<[[f32; 4]]> = rgb.iter().map(|p| [p[0], p[1], p[2], 1.0]).collect();
        let mut key = [0xcbf29ce484222325u64, 0x84222325cbf29ce4u64];
        for byte in extent
            .width
            .to_le_bytes()
            .into_iter()
            .chain(extent.height.to_le_bytes())
            .chain([1])
            .chain(pixels.iter().flat_map(|p| {
                p.iter()
                    .flat_map(|v| (if *v == 0.0 { 0.0 } else { *v }).to_bits().to_le_bytes())
            }))
        {
            key[0] = (key[0] ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            key[1] = (key[1] ^ u64::from(byte)).wrapping_mul(0x9e3779b185ebca87);
        }
        Ok(Self {
            extent,
            pixels,
            key,
            dominant_direction: dominant_direction(extent, rgb),
        })
    }
    pub fn extent(&self) -> Extent {
        self.extent
    }
    pub fn key(&self) -> [u64; 2] {
        self.key
    }
    pub fn pixels(&self) -> &[[f32; 4]] {
        &self.pixels
    }

    /// Direction to the brightest HDRI lobe in world space after environment yaw.
    /// Built-in presets retain the existing editable preview key light.
    pub(crate) fn shadow_direction(&self, yaw: f32) -> Option<[f32; 3]> {
        let [x, y, z] = self.dominant_direction?;
        let (s, c) = yaw.sin_cos();
        Some([c * x - s * z, y, s * x + c * z])
    }
    pub fn procedural() -> Self {
        Self::preset(EnvironmentPreset::Studio)
    }

    pub fn preset(preset: EnvironmentPreset) -> Self {
        use EnvironmentPreset::*;
        let (horizon, zenith, floor, warmth, elevation, longitude_of_light, power, sharpness) =
            match preset {
                Studio => (
                    [0.72, 0.70, 0.62],
                    [0.035, 0.17, 0.52],
                    [0.09, 0.12, 0.16],
                    [1., 0.68, 0.34],
                    -0.12,
                    -1.98,
                    7.,
                    4000.,
                ),
                Overcast => (
                    [0.62, 0.67, 0.73],
                    [0.76, 0.83, 0.97],
                    [0.28, 0.32, 0.36],
                    [0.85, 0.92, 1.],
                    0.8,
                    -2.,
                    0.35,
                    6.,
                ),
                Indoors => (
                    [0.26, 0.20, 0.15],
                    [0.18, 0.23, 0.30],
                    [0.12, 0.08, 0.05],
                    [1., 0.78, 0.46],
                    0.2,
                    -0.8,
                    4.5,
                    42.,
                ),
                Sunset => (
                    [1.08, 0.33, 0.09],
                    [0.14, 0.1, 0.35],
                    [0.09, 0.045, 0.03],
                    [1., 0.39, 0.12],
                    0.06,
                    1.5,
                    11.,
                    1100.,
                ),
                NightStreet => (
                    [0.045, 0.08, 0.20],
                    [0.012, 0.028, 0.11],
                    [0.025, 0.016, 0.022],
                    [1., 0.48, 0.13],
                    0.42,
                    -1.5,
                    8.,
                    220.,
                ),
                Fluorescent => (
                    [0.17, 0.23, 0.19],
                    [0.37, 0.56, 0.48],
                    [0.13, 0.15, 0.14],
                    [0.73, 1., 0.88],
                    0.85,
                    1.2,
                    5.5,
                    75.,
                ),
                Desert => (
                    [1.02, 0.75, 0.48],
                    [0.09, 0.36, 0.92],
                    [0.38, 0.20, 0.09],
                    [1., 0.89, 0.62],
                    0.68,
                    2.4,
                    10.,
                    2000.,
                ),
            };
        let sun_elevation: f32 = elevation;
        let extent = Extent {
            width: 256,
            height: 128,
        };
        let pixels = (0..128)
            .flat_map(|y| {
                (0..256).map(move |x| {
                    let elevation = ((y as f32 + 0.5) / 128.0 * std::f32::consts::PI).cos();
                    // Extend the soft studio horizon below eye level so the default
                    // downward inspection camera still sees blue atmosphere.
                    let atmosphere = ((elevation + 0.65) / 1.1).clamp(0., 1.).sqrt();
                    let ground = ((-elevation - 0.65) / 0.35).clamp(0., 1.);
                    let longitude =
                        (x as f32 + 0.5) / 256. * std::f32::consts::TAU - std::f32::consts::PI;
                    let horizontal = (1. - elevation * elevation).max(0.).sqrt();
                    let alignment = (horizontal
                        * (1. - sun_elevation * sun_elevation).sqrt()
                        * (longitude - longitude_of_light).cos()
                        + elevation * sun_elevation)
                        .max(0.);
                    let sun = power * (alignment.powf(sharpness) + 0.05 * alignment.powf(48.));
                    std::array::from_fn(|channel| {
                        let sky =
                            horizon[channel] * (1. - atmosphere) + zenith[channel] * atmosphere;
                        sky * (1. - ground) + floor[channel] * ground + sun * warmth[channel]
                    })
                })
            })
            .collect::<Vec<_>>();
        let mut environment = Self::new(extent, &pixels).expect("finite procedural sky");
        environment.dominant_direction = None;
        environment
    }
}

fn dominant_direction(extent: Extent, rgb: &[[f32; 3]]) -> Option<[f32; 3]> {
    let luma = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let mut peak = 0.0;
    let mut peak_index = 0;
    let mut sum = 0.0;
    for (index, &color) in rgb.iter().enumerate() {
        let value = luma(color);
        sum += value;
        if value > peak {
            peak = value;
            peak_index = index;
        }
    }
    if peak <= 1.05 * sum / rgb.len() as f32 {
        return None;
    }
    // Use the source texel center and the same equirectangular convention as IBL.
    let width = extent.width as usize;
    let u = (peak_index % width) as f32 + 0.5;
    let v = (peak_index / width) as f32 + 0.5;
    let azimuth = (u / extent.width as f32 - 0.5) * std::f32::consts::TAU;
    let polar = v / extent.height as f32 * std::f32::consts::PI;
    let (sin_azimuth, cos_azimuth) = azimuth.sin_cos();
    let (sin_polar, cos_polar) = polar.sin_cos();
    Some([sin_polar * cos_azimuth, cos_polar, sin_polar * sin_azimuth])
}

/// Output order: converted cube, irradiance E/pi, specular chain, RG BRDF LUT.
/// Irradiance is divided by pi so a unit environment remains exactly unit.
pub fn output_allocations() -> [AllocationDesc; 4] {
    [(1536, 256), (192, 32), (768, 255), (128, 128)].map(|(width, height)| {
        AllocationDesc::Texture {
            extent: Extent { width, height },
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        }
    })
}
/// Fixed, cancellable work units: conversion faces, diffuse faces, specular
/// face/mips, LUT. One completed submission per item before publication.
pub fn passes() -> impl Iterator<Item = (u32, u32, u32, u32)> {
    (0..6)
        .map(|f| (0, f, 0, 256))
        .chain((0..6).map(|f| (1, f, 0, 32)))
        .chain((0..8).flat_map(|m| (0..6).map(move |f| (2, f, m, 128 >> m))))
        .chain(std::iter::once((3, 0, 0, 128)))
}

/// Sampling pair used for fractional roughness, with no integer mip snapping.
pub fn roughness_lod(roughness: f32) -> (u32, u32, f32) {
    let lod = if roughness.is_finite() {
        roughness.clamp(0.0, 1.0) * 7.0
    } else {
        0.0
    };
    (
        lod.floor() as u32,
        (lod.floor() as u32 + 1).min(7),
        lod.fract(),
    )
}

#[cfg(test)]
mod shadow_tests {
    use super::*;

    #[test]
    fn hdr_shadow_direction_rotates_with_environment() {
        let extent = Extent::new(3, 3).unwrap();
        let mut pixels = [[1.0; 3]; 9];
        assert!(
            Environment::new(extent, &pixels)
                .unwrap()
                .shadow_direction(0.0)
                .is_none()
        );
        pixels[4] = [16.0; 3];
        let environment = Environment::new(extent, &pixels).unwrap();
        let direction = environment.shadow_direction(0.0).unwrap();
        assert!((direction[0] - 1.0).abs() < 1e-6);
        let rotated = environment
            .shadow_direction(std::f32::consts::FRAC_PI_2)
            .unwrap();
        assert!(rotated[0].abs() < 1e-6);
        assert!((rotated[2] - 1.0).abs() < 1e-6);
    }
}
