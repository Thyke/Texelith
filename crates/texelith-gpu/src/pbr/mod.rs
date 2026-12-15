//! Direct, neutral metallic/roughness inspection shading (ADR 0008).
//! All GPU payloads are supplied by the shared worker's admission ledger.
pub mod albedo_range;
pub(crate) mod displacement;
mod mesh;
mod renderer;
pub(crate) mod shadow;
pub use mesh::primitive;
pub(crate) use renderer::{MESH_VERTEX_LAYOUT, pipeline_with_source};
pub(crate) use renderer::{display_pipeline, pipeline};
use texelith_core::{Camera, Extent, Light, NormalConvention};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Background {
    #[default]
    Environment,
    Gradient,
    Flat,
}

/// Display curve for lit viewport pixels and the environment sky. Exported
/// maps and unlit inspection never pass through it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ToneMapping {
    /// The original fixed rational fit; frames are unchanged from earlier versions.
    #[default]
    Standard,
    /// The common fitted ACES curve, with its colour matrices.
    AcesFilmic,
    /// A filmic curve on the brightest channel that keeps hue.
    Neutral,
}

impl ToneMapping {
    pub const ALL: [Self; 3] = [Self::Standard, Self::AcesFilmic, Self::Neutral];

    fn index(self) -> f32 {
        match self {
            Self::Standard => 0.0,
            Self::AcesFilmic => 1.0,
            Self::Neutral => 2.0,
        }
    }

    /// CPU reference of the shader curve in `shaders/viewport_shared/tone.wgsl`,
    /// for linear radiance already scaled by the display exposure.
    pub fn apply(self, rgb: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Standard => rgb.map(tone_map),
            Self::AcesFilmic => aces_filmic(rgb),
            Self::Neutral => neutral(rgb),
        }
    }
}

/// Mid grey (0.18) under ACES Filmic lands on about the same display value as
/// under Standard after this one-stop gain, so switching curves changes
/// highlight and colour handling, not overall brightness.
pub const ACES_EXPOSURE_GAIN: f32 = 2.0;
/// Linear sRGB to the ACES working space with the reference saturation step.
const ACES_INPUT: [[f32; 3]; 3] = [
    [0.59719, 0.35458, 0.04823],
    [0.07600, 0.90834, 0.01566],
    [0.02840, 0.13383, 0.83777],
];
/// The ACES working space back to linear sRGB.
const ACES_OUTPUT: [[f32; 3]; 3] = [
    [1.60475, -0.53108, -0.07367],
    [-0.10208, 1.10813, -0.00605],
    [-0.00327, -0.07276, 1.07602],
];

fn mat3(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// Rational fit of the ACES reference tone scale (RRT and display transform).
fn aces_curve(v: f32) -> f32 {
    let a = v * (v + 0.0245786) - 0.000090537;
    let b = v * (0.983729 * v + 0.432951) + 0.238081;
    a / b
}

fn aces_filmic(rgb: [f32; 3]) -> [f32; 3] {
    let v = mat3(
        ACES_INPUT,
        rgb.map(|c| c.clamp(0.0, 65504.0) * ACES_EXPOSURE_GAIN),
    );
    mat3(ACES_OUTPUT, v.map(aces_curve)).map(|c| c.clamp(0.0, 1.0))
}

/// Our neutral curve `x (x + b) / (x² + c x + d)`: monotonic, rises to 1,
/// a short toe, 0.18 maps to 0.267 like Standard and 1.0 maps to 0.80.
pub fn neutral_curve(x: f32) -> f32 {
    let x = x.max(0.0);
    if x > 1.0 {
        (1.0 + 0.0192 / x) / (1.0 + 0.21 / x + 0.0641 / (x * x))
    } else {
        x * (x + 0.0192) / (x * (x + 0.21) + 0.0641)
    }
}

/// Maps the brightest channel through [`neutral_curve`] and scales all three
/// by the same ratio, so hue and channel ratios survive. Close to white, the
/// colour eases towards grey of the same value, which keeps the hue.
fn neutral(rgb: [f32; 3]) -> [f32; 3] {
    let rgb = rgb.map(|c| c.clamp(0.0, 65504.0));
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    if peak <= 0.0 {
        return [0.0; 3];
    }
    let mapped = neutral_curve(peak);
    let t = ((mapped - 0.8) / 0.2).clamp(0.0, 1.0);
    let towards_white = t * t * 0.5;
    rgb.map(|c| {
        let scaled = c * (mapped / peak);
        (scaled + (mapped - scaled) * towards_white).clamp(0.0, 1.0)
    })
}

pub(crate) const SCENE_BYTES: u64 = 112;

/// Depth-map size for directional shadows in the 3D viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShadowResolution {
    Off,
    K1,
    #[default]
    K2,
    K4,
}

impl ShadowResolution {
    pub const fn pixels(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::K1 => 1024,
            Self::K2 => 2048,
            Self::K4 => 4096,
        }
    }
}

pub const DEFAULT_SHADOW_SOFTNESS: f32 = 0.45;
pub const DEFAULT_SHADOW_STRENGTH: f32 = 0.85;

/// Material multipliers/overrides for inspection. Maps remain authoritative.
#[derive(Clone, Copy, Debug)]
pub struct PbrSettings {
    /// Stops, applied to material radiance before the fixed tone curve.
    pub exposure: f32,
    /// Display curve for the lit material and the environment sky.
    pub tone_mapping: ToneMapping,
    /// Display exposure in stops. Unlike `exposure`, it also scales the sky.
    pub display_exposure: f32,
    /// Marks albedo outside the recommended PBR range on the lit material.
    pub validate: bool,
    pub surface: crate::pom::SurfaceSettings,
    pub base_color: [f32; 3],
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
    /// Environment yaw in radians; rotates background and indirect lighting together.
    pub environment_rotation: f32,
    /// Show the environment instead of the neutral solid background.
    pub background_visible: bool,
    /// Background roughness, independent of the material's specular roughness.
    pub background_blur: f32,
    pub background: Background,
    /// Linear RGB for the flat background.
    pub background_color: [f32; 3],
    pub vertical_fov: f32,
    pub anti_aliasing: bool,
    pub grid: bool,
    pub checker: bool,
    pub pick_depth: bool,
    pub shadow_resolution: ShadowResolution,
    /// Filter radius between zero and one, independent of the depth-map size.
    pub shadow_softness: f32,
    /// Fraction of direct radiance removed in fully occluded areas.
    pub shadow_strength: f32,
    /// Unlit inspection of a material channel. A layer mask uses the AO slot.
    pub inspect: Option<texelith_core::MapKind>,
}
impl Default for PbrSettings {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            tone_mapping: ToneMapping::Standard,
            display_exposure: 0.0,
            validate: false,
            surface: Default::default(),
            base_color: [1.0; 3],
            roughness: None,
            metallic: None,
            environment_rotation: 0.0,
            background_visible: false,
            background_blur: 0.0,
            background: Background::Environment,
            background_color: [0.018; 3],
            vertical_fov: 45.,
            anti_aliasing: false,
            grid: false,
            checker: false,
            pick_depth: false,
            // The interactive viewport opts in through its display preferences.
            shadow_resolution: ShadowResolution::Off,
            shadow_softness: DEFAULT_SHADOW_SOFTNESS,
            shadow_strength: DEFAULT_SHADOW_STRENGTH,
            inspect: None,
        }
    }
}
impl PbrSettings {
    pub fn validate(self) -> Result<(), crate::GpuError> {
        self.surface.validate()?;
        if !self.exposure.is_finite()
            || !self.display_exposure.is_finite()
            || !(-20.0..=20.0).contains(&self.display_exposure)
            || !self.environment_rotation.is_finite()
            || !self.background_blur.is_finite()
            || !(0.0..=1.0).contains(&self.background_blur)
            || !(15.0..=100.0).contains(&self.vertical_fov)
            || !(0.0..=1.0).contains(&self.shadow_softness)
            || !(0.0..=1.0).contains(&self.shadow_strength)
            || self
                .background_color
                .iter()
                .any(|v| !(0.0..=1.0).contains(v))
            || !(-20.0..=20.0).contains(&self.exposure)
            || self
                .base_color
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || [self.roughness, self.metallic]
                .into_iter()
                .flatten()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
        {
            return Err(crate::GpuError(
                "invalid PBR exposure/material settings".into(),
            ));
        }
        Ok(())
    }
    /// Uniform payload for the shared PBR viewport pipelines.
    pub fn scene(self, camera: Camera, light: &Light, extent: Extent) -> [[f32; 4]; 7] {
        // Scale before normalizing: finite, very large light directions cannot overflow.
        let s = light
            .direction
            .into_iter()
            .map(f32::abs)
            .fold(0.0, f32::max);
        let mut l = if s > 0.0 {
            light.direction.map(|v| v / s)
        } else {
            [0.0, 0.0, 1.0]
        };
        let len = l.into_iter().map(|v| v * v).sum::<f32>().sqrt();
        l = l.map(|v| v / len);
        [
            [
                camera.yaw,
                camera.pitch.clamp(-1.56, 1.56),
                camera.distance.clamp(0.01, 1e6),
                extent.width as f32 / extent.height as f32,
            ],
            [
                camera.target[0].clamp(-1e6, 1e6),
                camera.target[1].clamp(-1e6, 1e6),
                camera.target[2].clamp(-1e6, 1e6),
                self.exposure,
            ],
            [l[0], l[1], l[2], light.intensity.min(65504.0)],
            [
                0.0,
                self.environment_rotation.rem_euclid(std::f32::consts::TAU),
                f32::from(self.background_visible && self.background == Background::Environment),
                self.background_blur,
            ],
            [
                1.0 / (self.vertical_fov.to_radians() * 0.5).tan(),
                f32::from(self.background == Background::Gradient),
                f32::from(self.grid),
                if self.checker {
                    -1.
                } else {
                    self.inspect.map_or(0., |map| {
                        if map == texelith_core::MapKind::Mask {
                            5.
                        } else {
                            crate::viewport_shared::MATERIAL_MAPS
                                .iter()
                                .position(|m| *m == map)
                                .map_or(0., |index| (index + 1) as f32)
                        }
                    })
                },
            ],
            [
                self.background_color[0],
                self.background_color[1],
                self.background_color[2],
                f32::from(self.anti_aliasing),
            ],
            [
                self.tone_mapping.index(),
                self.display_exposure,
                f32::from(self.validate),
                0.0,
            ],
        ]
    }
    pub(crate) fn material(self, convention: Option<NormalConvention>) -> [[f32; 4]; 4] {
        [
            [
                self.base_color[0],
                self.base_color[1],
                self.base_color[2],
                self.roughness.unwrap_or(-1.0),
            ],
            [
                self.metallic.unwrap_or(-1.0),
                if convention == Some(NormalConvention::DirectX) {
                    -1.0
                } else {
                    1.0
                },
                0.0,
                0.0,
            ],
            [0.0; 4],
            [0.0; 4],
        ]
    }
}

/// Original ACES-style rational fit: x(2.51x+.03)/(x(2.43x+.59)+.14).
/// Scaling by x for x>1 avoids overflow at high finite HDR inputs.
pub fn tone_map(x: f32) -> f32 {
    let x = x.max(0.0);
    if x > 1.0 {
        ((2.51 + 0.03 / x) / (2.43 + 0.59 / x + 0.14 / x / x)).clamp(0.0, 1.0)
    } else {
        (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
    }
}
pub fn linear_to_srgb(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// GGX BRDF times N.L, per unit white directional radiance. Cosines refer to
/// normalized shading vectors. AO deliberately has no place in direct lighting.
pub fn direct_brdf(
    albedo: [f32; 3],
    roughness: f32,
    metallic: f32,
    nv: f32,
    nl: f32,
    nh: f32,
    vh: f32,
) -> [f32; 3] {
    let (nv, nl, nh, vh) = (
        nv.clamp(0.0, 1.0),
        nl.clamp(0.0, 1.0),
        nh.clamp(0.0, 1.0),
        vh.clamp(0.0, 1.0),
    );
    if nv == 0.0 || nl == 0.0 {
        return [0.0; 3];
    }
    let alpha = roughness.clamp(0.0, 1.0).powi(2).max(0.0025);
    let a2 = alpha * alpha;
    let d = a2 / (std::f32::consts::PI * ((1.0 - nh * nh) + nh * nh * a2).powi(2)).max(1e-12);
    let visibility = 0.5
        / (nl * (nv * nv * (1.0 - a2) + a2).sqrt() + nv * (nl * nl * (1.0 - a2) + a2).sqrt())
            .max(1e-8);
    let m = metallic.clamp(0.0, 1.0);
    albedo.map(|c| {
        let c = c.clamp(0.0, 1.0);
        let f0 = 0.04 * (1.0 - m) + c * m;
        let f = f0 + (1.0 - f0) * (1.0 - vh).powi(5);
        ((1.0 - f) * (1.0 - m) * c / std::f32::consts::PI + d * visibility * f) * nl
    })
}

pub(crate) struct PackedMesh {
    pub vertices: Vec<[f32; 12]>,
    pub indices: Vec<u32>,
    pub seams: Vec<[u32; 2]>,
}
impl PackedMesh {
    fn new(mesh: texelith_core::MeshData, seams: Vec<[u32; 2]>) -> Self {
        Self {
            vertices: mesh
                .vertices
                .into_iter()
                .map(|v| {
                    let [x, y, z] = v.position;
                    let [nx, ny, nz] = v.normal;
                    let [u, w] = v.uv;
                    let [tx, ty, tz, sign] = v.tangent;
                    [x, y, z, nx, ny, nz, u, w, tx, ty, tz, sign]
                })
                .collect(),
            indices: mesh.indices,
            seams,
        }
    }
}
pub(crate) fn mesh_index(mesh: &texelith_core::PreviewMesh) -> Result<usize, crate::GpuError> {
    use texelith_core::PreviewMesh::*;
    match mesh {
        Plane => Ok(0),
        Cube => Ok(1),
        Sphere => Ok(2),
        Cylinder => Ok(3),
        PreviewBall => Ok(4),
        RoundedCube => Ok(5),
        Custom(_) => Err(crate::GpuError(
            "custom mesh bridge is not installed (T-069)".into(),
        )),
    }
}

#[cfg(test)]
mod tone_tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn standard_is_the_original_curve_bit_for_bit() {
        for i in 0..=4096 {
            let x = i as f32 / 256.0;
            let [r, _, _] = ToneMapping::Standard.apply([x; 3]);
            assert_eq!(r.to_bits(), tone_map(x).to_bits(), "{x}");
        }
        assert_eq!(PbrSettings::default().tone_mapping, ToneMapping::Standard);
        assert_eq!(PbrSettings::default().display_exposure, 0.0);
    }

    #[test]
    fn aces_filmic_maps_known_inputs() {
        let aces = |rgb| ToneMapping::AcesFilmic.apply(rgb);
        assert_eq!(aces([0.0; 3]), [0.0; 3]);
        assert!(close(aces([0.18; 3]), [0.2653; 3]), "{:?}", aces([0.18; 3]));
        assert!(close(aces([1.0; 3]), [0.8036; 3]), "{:?}", aces([1.0; 3]));
        assert_eq!(aces([100.0; 3]), [1.0; 3]);
        // Saturated colours bleed into the other channels, as the curve does.
        let red = aces([1.0, 0.0, 0.0]);
        assert!(close(red, [1.0, 0.0218, 0.0102]), "{red:?}");
        // Mid grey stays within a few codes of Standard (ACES_EXPOSURE_GAIN).
        let standard = ToneMapping::Standard.apply([0.18; 3])[0];
        assert!((aces([0.18; 3])[0] - standard).abs() < 0.005);
    }

    #[test]
    fn neutral_keeps_hue_and_rises_monotonically() {
        let hue = |[r, g, b]: [f32; 3]| {
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            (max - g) / (max - min)
        };
        for input in [[2.0, 1.0, 0.5], [0.3, 0.2, 0.05], [12.0, 6.0, 1.0]] {
            let output = ToneMapping::Neutral.apply(input);
            assert!(
                (hue(output) - hue(input)).abs() < 1e-4,
                "{input:?} -> {output:?}"
            );
        }
        assert!((neutral_curve(0.18) - 0.267).abs() < 0.001);
        assert!((neutral_curve(1.0) - 0.8).abs() < 0.001);
        // Strictly rising over the working range, never above 1 beyond it
        // (far out, neighbouring f32 results may round to the same value).
        let mut last = 0.0;
        for i in 1..=10_000 {
            let value = neutral_curve(i as f32 * 0.01);
            assert!(value < 1.0 && (value > last || (i > 1000 && value >= last)));
            last = value;
        }
    }

    #[test]
    fn scene_carries_tone_mapping_exposure_and_validation() {
        let settings = PbrSettings {
            tone_mapping: ToneMapping::Neutral,
            display_exposure: -1.5,
            validate: true,
            ..Default::default()
        };
        let scene = settings.scene(
            Camera::default(),
            &Light::default(),
            Extent::new(4, 4).unwrap(),
        );
        assert_eq!(scene[6], [2.0, -1.5, 1.0, 0.0]);
        assert_eq!(std::mem::size_of_val(&scene) as u64, SCENE_BYTES);
        assert!(
            PbrSettings {
                display_exposure: f32::NAN,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
