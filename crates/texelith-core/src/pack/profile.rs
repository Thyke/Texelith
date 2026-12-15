//! The output profile: engine target, channel layouts, formats, naming and size.
use crate::{Component, NormalConvention};
use serde::{Deserialize, Serialize};

/// Bumped when a saved `*.texelith-pack.json` changes incompatibly.
pub const PACK_PROFILE_VERSION: u32 = 1;
/// Largest output edge. Inputs above it are reduced to fit.
pub const PACK_MAX_AXIS: u32 = 8192;
/// Choices for the "max size" resize policy.
pub const PACK_MAX_SIZES: [u32; 5] = [512, 1024, 2048, 4096, 8192];
pub const PACK_PROFILE_EXTENSION: &str = "texelith-pack.json";

/// A source map of a texture set, whatever its file was called.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PackMap {
    BaseColor,
    Normal,
    Roughness,
    Metallic,
    Ao,
    Height,
    Opacity,
    Emissive,
}

impl PackMap {
    pub const ALL: [Self; 8] = [
        Self::BaseColor,
        Self::Normal,
        Self::Roughness,
        Self::Metallic,
        Self::Ao,
        Self::Height,
        Self::Opacity,
        Self::Emissive,
    ];

    /// Value used when a set lacks this map: white AO and opacity, neutral
    /// height, a flat normal, mid-grey colour and roughness, no metal or glow.
    pub const fn default_value(self, component: Component) -> f32 {
        match (self, component) {
            (_, Component::A) => 1.0,
            (Self::Normal, Component::R | Component::G) => 0.5,
            (Self::Normal, Component::B) => 1.0,
            (Self::Ao | Self::Opacity, _) => 1.0,
            (Self::BaseColor | Self::Roughness | Self::Height, _) => 0.5,
            (Self::Metallic | Self::Emissive, _) => 0.0,
        }
    }

    /// Colour maps carry sRGB-encoded values; everything else is linear data.
    pub const fn is_color(self) -> bool {
        matches!(self, Self::BaseColor | Self::Emissive)
    }
}

/// How far colour bleeds outward from covered texels before mips are built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Padding {
    Off,
    Px4,
    Px8,
    #[default]
    Px16,
    Px32,
    /// Every uncovered texel takes its nearest covered colour.
    Infinite,
}

impl Padding {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Px4,
        Self::Px8,
        Self::Px16,
        Self::Px32,
        Self::Infinite,
    ];

    /// Rings to grow: None for no padding, `u32::MAX` for infinite.
    pub const fn rings(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Px4 => Some(4),
            Self::Px8 => Some(8),
            Self::Px16 => Some(16),
            Self::Px32 => Some(32),
            Self::Infinite => Some(u32::MAX),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "0",
            Self::Px4 => "4",
            Self::Px8 => "8",
            Self::Px16 => "16",
            Self::Px32 => "32",
            Self::Infinite => "∞",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PackSource {
    Map(PackMap, Component),
    Constant(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackChannel {
    pub source: PackSource,
    /// Applied after gloss conversion and the normal Y flip: `1 - value`.
    #[serde(default)]
    pub invert: bool,
}

impl PackChannel {
    pub const fn map(map: PackMap, component: Component) -> Self {
        Self {
            source: PackSource::Map(map, component),
            invert: false,
        }
    }
    pub const fn constant(value: f32) -> Self {
        Self {
            source: PackSource::Constant(value),
            invert: false,
        }
    }
    pub const fn inverted(mut self) -> Self {
        self.invert = true;
        self
    }
}

/// Output file formats supported by Pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PackFormat {
    Png8,
    Png16,
    Tga8,
    Tiff8,
    Tiff16,
    Exr32,
    /// DX10 DDS, uncompressed R8G8B8A8; fewer channels are expanded.
    DdsRgba8,
    DdsBc1,
    DdsBc3,
    DdsBc4,
    DdsBc5,
    DdsBc7,
    /// KTX2, uncompressed R8, R8G8 or R8G8B8A8 by channel count.
    Ktx2,
    Ktx2Bc1,
    Ktx2Bc3,
    Ktx2Bc4,
    Ktx2Bc5,
    Ktx2Bc7,
    Ktx2Astc4x4,
    Ktx2Astc6x6,
    Ktx2Astc8x8,
}

/// The compression shared by formats with different containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockFormat {
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
    Astc4x4,
    Astc6x6,
    Astc8x8,
}

impl BlockFormat {
    /// Square block edge in texels and size in bytes.
    pub const fn layout(self) -> (u32, u32) {
        match self {
            Self::Bc1 | Self::Bc4 => (4, 8),
            Self::Bc3 | Self::Bc5 | Self::Bc7 | Self::Astc4x4 => (4, 16),
            Self::Astc6x6 => (6, 16),
            Self::Astc8x8 => (8, 16),
        }
    }
}

/// Compression effort for BC1, BC3, BC7 and ASTC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackQuality {
    Fast,
    #[default]
    Normal,
    Best,
}

impl PackFormat {
    pub const ALL: [Self; 21] = [
        Self::Png8,
        Self::Png16,
        Self::Tga8,
        Self::Tiff8,
        Self::Tiff16,
        Self::Exr32,
        Self::DdsRgba8,
        Self::DdsBc1,
        Self::DdsBc3,
        Self::DdsBc4,
        Self::DdsBc5,
        Self::DdsBc7,
        Self::Ktx2,
        Self::Ktx2Bc1,
        Self::Ktx2Bc3,
        Self::Ktx2Bc4,
        Self::Ktx2Bc5,
        Self::Ktx2Bc7,
        Self::Ktx2Astc4x4,
        Self::Ktx2Astc6x6,
        Self::Ktx2Astc8x8,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Png8 => "PNG 8",
            Self::Png16 => "PNG 16",
            Self::Tga8 => "TGA 8",
            Self::Tiff8 => "TIFF 8",
            Self::Tiff16 => "TIFF 16",
            Self::Exr32 => "EXR 32F",
            Self::DdsRgba8 => "DDS RGBA8",
            Self::DdsBc1 => "DDS BC1",
            Self::DdsBc3 => "DDS BC3",
            Self::DdsBc4 => "DDS BC4",
            Self::DdsBc5 => "DDS BC5",
            Self::DdsBc7 => "DDS BC7",
            Self::Ktx2 => "KTX2",
            Self::Ktx2Bc1 => "KTX2 BC1",
            Self::Ktx2Bc3 => "KTX2 BC3",
            Self::Ktx2Bc4 => "KTX2 BC4",
            Self::Ktx2Bc5 => "KTX2 BC5",
            Self::Ktx2Bc7 => "KTX2 BC7",
            Self::Ktx2Astc4x4 => "KTX2 ASTC 4×4",
            Self::Ktx2Astc6x6 => "KTX2 ASTC 6×6",
            Self::Ktx2Astc8x8 => "KTX2 ASTC 8×8",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png8 | Self::Png16 => "png",
            Self::Tga8 => "tga",
            Self::Tiff8 | Self::Tiff16 => "tiff",
            Self::Exr32 => "exr",
            Self::DdsRgba8
            | Self::DdsBc1
            | Self::DdsBc3
            | Self::DdsBc4
            | Self::DdsBc5
            | Self::DdsBc7 => "dds",
            _ => "ktx2",
        }
    }

    pub const fn allows_channels(self, count: usize) -> bool {
        match self.block_format() {
            Some(BlockFormat::Bc1) => count == 3,
            Some(BlockFormat::Bc3) => count == 4,
            Some(BlockFormat::Bc4) => count == 1,
            Some(BlockFormat::Bc5) => count == 2,
            Some(_) => matches!(count, 3 | 4),
            None if matches!(self, Self::DdsRgba8 | Self::Ktx2) => matches!(count, 1..=4),
            _ => matches!(count, 1 | 3 | 4),
        }
    }

    /// Whether the file can carry a mip chain.
    pub const fn has_mips(self) -> bool {
        self.is_block_compressed() || matches!(self, Self::DdsRgba8 | Self::Ktx2)
    }

    /// Block-compressed formats, previewed as their decoded result.
    pub const fn is_block_compressed(self) -> bool {
        self.block_format().is_some()
    }

    pub const fn block_format(self) -> Option<BlockFormat> {
        Some(match self {
            Self::DdsBc1 | Self::Ktx2Bc1 => BlockFormat::Bc1,
            Self::DdsBc3 | Self::Ktx2Bc3 => BlockFormat::Bc3,
            Self::DdsBc4 | Self::Ktx2Bc4 => BlockFormat::Bc4,
            Self::DdsBc5 | Self::Ktx2Bc5 => BlockFormat::Bc5,
            Self::DdsBc7 | Self::Ktx2Bc7 => BlockFormat::Bc7,
            Self::Ktx2Astc4x4 => BlockFormat::Astc4x4,
            Self::Ktx2Astc6x6 => BlockFormat::Astc6x6,
            Self::Ktx2Astc8x8 => BlockFormat::Astc8x8,
            _ => return None,
        })
    }

    /// Colour encodings can carry an sRGB transfer tag.
    pub const fn allows_srgb(self, count: usize) -> bool {
        match self {
            Self::Png8 | Self::Tga8 | Self::Tiff8 => count >= 3,
            Self::DdsRgba8 => true,
            Self::Ktx2 => count >= 3,
            _ => self.is_block_compressed() && count >= 3 && self.allows_channels(count),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackOutput {
    /// Shown in the list, e.g. "Base color" or "Mask map".
    pub label: String,
    /// The per-map suffix `{map}` expands to, e.g. `D`, `N` or `ORM`.
    pub suffix: String,
    /// Destination channels in RGBA order.
    pub channels: Vec<PackChannel>,
    pub format: PackFormat,
    #[serde(default)]
    pub srgb: bool,
    /// Convert normal sources to the profile's target convention.
    #[serde(default)]
    pub normal: bool,
    /// Store a mip chain in DDS/KTX2; other formats count engine-made mips.
    #[serde(default = "yes")]
    pub mips: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Skip the output, without a warning, when the set has none of its maps.
    #[serde(default)]
    pub optional: bool,
    /// Bleed covered texels outward by the profile's padding before mips,
    /// when the set has an opacity, alpha or UV coverage source.
    #[serde(default)]
    pub dilate: bool,
}

const fn yes() -> bool {
    true
}

impl PackOutput {
    pub fn maps(&self) -> impl Iterator<Item = PackMap> + '_ {
        self.channels
            .iter()
            .filter_map(|channel| match channel.source {
                PackSource::Map(map, _) => Some(map),
                PackSource::Constant(_) => None,
            })
    }

    /// Colour (sRGB) rather than data: the first channel reads a colour map.
    pub fn is_color(&self) -> bool {
        !self.normal
            && self
                .channels
                .first()
                .is_some_and(|c| matches!(c.source, PackSource::Map(map, _) if map.is_color()))
    }

    /// The sRGB tag actually written. Data outputs are always linear, even
    /// when the box was ticked.
    pub fn writes_srgb(&self) -> bool {
        self.srgb && self.is_color() && self.format.allows_srgb(self.channels.len())
    }

    /// The single data map an output holds, for messages ("Roughness is
    /// data"); None for colour outputs and outputs packing several maps.
    pub fn data_map(&self) -> Option<PackMap> {
        if self.is_color() {
            return None;
        }
        if self.normal {
            return Some(PackMap::Normal);
        }
        let mut maps = self.maps();
        let first = maps.next()?;
        maps.all(|map| map == first).then_some(first)
    }
}

/// Default padding: on for outputs that carry surface colour or detail
/// (base colour, normal, ORM), off for opacity and pure height.
fn default_dilate(channels: &[PackChannel]) -> bool {
    let maps: Vec<PackMap> = channels
        .iter()
        .filter_map(|c| match c.source {
            PackSource::Map(map, _) => Some(map),
            PackSource::Constant(_) => None,
        })
        .collect();
    !maps.is_empty()
        && !maps.contains(&PackMap::Opacity)
        && !maps.iter().all(|&map| map == PackMap::Height)
}

/// A colour-space mistake in one output, with a one-line reason in the UI.
/// Linear data in an untagged 8-bit file is normal and not an issue; the
/// import checklist says how the engine should read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorSpaceIssue {
    /// sRGB ticked on a data output; it is written linear anyway.
    DataTaggedSrgb,
}

/// One step of the per-engine import checklist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportStep {
    /// Colour output: keep sRGB on.
    SrgbOn,
    /// Data output: switch sRGB off.
    SrgbOff,
    /// Normal output: import it as a normal map.
    NormalMap,
    /// Normal output with data in alpha (Terrain3D): normal map compression
    /// would drop the alpha, so import it as a plain texture.
    NormalMapOff,
    /// Alpha holds data (smoothness, height, roughness), not transparency.
    AlphaIsData,
    /// The convention normals were written in.
    NormalGreen(NormalConvention),
}

/// The import checklist of `profile`: steps per enabled output (by index)
/// and the global normal convention (None).
pub fn import_checklist(profile: &PackProfile) -> Vec<(Option<usize>, ImportStep)> {
    let mut steps = Vec::new();
    let mut normals = false;
    for (index, output) in profile.outputs.iter().enumerate() {
        if !output.enabled {
            continue;
        }
        let alpha_data = output.channels.len() == 4
            && matches!(output.channels[3].source, PackSource::Map(map, _) if map != PackMap::Opacity);
        if output.normal {
            normals = true;
            steps.push((
                Some(index),
                if alpha_data {
                    ImportStep::NormalMapOff
                } else {
                    ImportStep::NormalMap
                },
            ));
        } else if output.is_color() {
            steps.push((Some(index), ImportStep::SrgbOn));
        } else {
            steps.push((Some(index), ImportStep::SrgbOff));
        }
        if alpha_data {
            steps.push((Some(index), ImportStep::AlphaIsData));
        }
    }
    if normals {
        steps.push((None, ImportStep::NormalGreen(profile.normal_convention())));
    }
    steps
}

/// Colour-space mistakes of the enabled outputs, by output index. Sources
/// that look gamma-encoded are reported per set ([`super::SetWarning`]).
pub fn color_space_issues(profile: &PackProfile) -> Vec<(usize, ColorSpaceIssue)> {
    profile
        .outputs
        .iter()
        .enumerate()
        .filter(|(_, output)| output.enabled && output.srgb && !output.is_color())
        .map(|(index, _)| (index, ColorSpaceIssue::DataTaggedSrgb))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnginePreset {
    #[default]
    Unreal,
    UnityUrpHdrp,
    UnityBuiltIn,
    Godot,
    /// Terrain3D for Godot: albedo + height in alpha, normal + roughness in alpha.
    GodotTerrain3D,
    /// One file per map: splits packed ORM/MaskMap sources back apart.
    Separate,
    Custom,
}

impl EnginePreset {
    pub const ALL: [Self; 7] = [
        Self::Unreal,
        Self::UnityUrpHdrp,
        Self::UnityBuiltIn,
        Self::Godot,
        Self::GodotTerrain3D,
        Self::Separate,
        Self::Custom,
    ];

    pub const fn normal_convention(self) -> NormalConvention {
        match self {
            Self::Unreal => NormalConvention::DirectX,
            _ => NormalConvention::OpenGl,
        }
    }
}

/// The convention normals are written in. Auto follows the engine preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalTarget {
    #[default]
    Auto,
    DirectX,
    OpenGl,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizePolicy {
    #[default]
    Keep,
    /// Longest edge at most this many pixels, aspect kept.
    MaxSize(u32),
    /// Each edge to the nearest power of two (ties round up).
    NearestPowerOfTwo,
}

impl ResizePolicy {
    /// Output extent for a set whose largest map is `extent`.
    pub fn target(self, [width, height]: [u32; 2]) -> [u32; 2] {
        let fit = |[w, h]: [u32; 2], limit: u32| {
            let longest = w.max(h);
            if longest <= limit {
                [w, h]
            } else {
                let scale = |d: u32| {
                    ((u64::from(d) * u64::from(limit) + u64::from(longest) / 2)
                        / u64::from(longest))
                    .max(1) as u32
                };
                [scale(w), scale(h)]
            }
        };
        let source = fit([width.max(1), height.max(1)], PACK_MAX_AXIS);
        match self {
            Self::Keep => source,
            Self::MaxSize(limit) => fit(source, limit.clamp(1, PACK_MAX_AXIS)),
            Self::NearestPowerOfTwo => source.map(|d| {
                let below = 1u32 << (31 - d.leading_zeros());
                let above = below.saturating_mul(2).min(PACK_MAX_AXIS);
                if d - below >= above.saturating_sub(d) && above > below {
                    above
                } else {
                    below
                }
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackProfile {
    pub version: u32,
    pub preset: EnginePreset,
    #[serde(default)]
    pub normal: NormalTarget,
    #[serde(default)]
    pub resize: ResizePolicy,
    /// Tokens: `{name}`, `{map}` (the output's suffix) and `{res}`.
    pub naming: String,
    /// Read gloss maps as roughness (`1 - gloss`).
    #[serde(default = "yes")]
    pub convert_gloss: bool,
    pub outputs: Vec<PackOutput>,
    /// Edge padding for outputs with `dilate`, applied before mips.
    #[serde(default)]
    pub padding: Padding,
    #[serde(default)]
    pub quality: PackQuality,
    /// Write the engine import checklist as `IMPORT.txt` in each set folder.
    #[serde(default = "yes")]
    pub import_notes: bool,
}

impl Default for PackProfile {
    fn default() -> Self {
        Self::preset(EnginePreset::Unreal)
    }
}

/// Why a profile cannot export. The frontend shows its own label per variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    Version,
    NoOutputs,
    NamingTemplate,
    Suffix,
    DuplicateName,
    ChannelCount,
    Srgb,
    Constant,
    MaxSize,
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Version => "unsupported pack profile version",
            Self::NoOutputs => "enable at least one output",
            Self::NamingTemplate => "naming template has an invalid character or token",
            Self::Suffix => "an output suffix is empty or has an invalid character",
            Self::DuplicateName => "two outputs produce the same file name",
            Self::ChannelCount => "the format does not support this channel count",
            Self::Srgb => "sRGB is only available for 8-bit colour formats",
            Self::Constant => "channel constants must be between zero and one",
            Self::MaxSize => "max size must be between 1 and 8192",
        })
    }
}

impl std::error::Error for ProfileError {}

fn output(label: &str, suffix: &str, format: PackFormat, channels: Vec<PackChannel>) -> PackOutput {
    let color = channels
        .first()
        .is_some_and(|c| matches!(c.source, PackSource::Map(map, _) if map.is_color()));
    let normal = channels
        .first()
        .is_some_and(|c| matches!(c.source, PackSource::Map(PackMap::Normal, _)));
    PackOutput {
        label: label.into(),
        suffix: suffix.into(),
        srgb: color && format.allows_srgb(channels.len()),
        dilate: default_dilate(&channels),
        channels,
        format,
        normal,
        mips: true,
        enabled: true,
        optional: false,
    }
}

fn rgb(map: PackMap) -> Vec<PackChannel> {
    use Component::{B, G, R};
    vec![
        PackChannel::map(map, R),
        PackChannel::map(map, G),
        PackChannel::map(map, B),
    ]
}

fn gray(map: PackMap) -> Vec<PackChannel> {
    vec![PackChannel::map(map, Component::R)]
}

fn optional(mut output: PackOutput) -> PackOutput {
    output.optional = true;
    output
}

impl PackProfile {
    /// The engine's channel layouts and suffixes; Custom starts as Unreal's.
    pub fn preset(preset: EnginePreset) -> Self {
        use Component::R;
        use PackFormat::{Png8, Png16};
        use PackMap::*;
        let orm = || {
            vec![
                PackChannel::map(Ao, R),
                PackChannel::map(Roughness, R),
                PackChannel::map(Metallic, R),
            ]
        };
        let (naming, outputs) = match preset {
            EnginePreset::Unreal | EnginePreset::Custom => (
                "T_{name}_{map}",
                vec![
                    output("Base color", "D", Png8, rgb(BaseColor)),
                    output("Normal", "N", Png8, rgb(Normal)),
                    output("Occlusion/Roughness/Metallic", "ORM", Png8, orm()),
                    optional(output("Height", "H", Png16, gray(Height))),
                    optional(output("Opacity", "A", Png8, gray(Opacity))),
                    optional(output("Emissive", "E", Png8, rgb(Emissive))),
                ],
            ),
            EnginePreset::UnityUrpHdrp => (
                "{name}_{map}",
                vec![
                    output("Base map", "BaseMap", Png8, rgb(BaseColor)),
                    output("Normal", "Normal", Png8, rgb(Normal)),
                    output(
                        "Mask map",
                        "MaskMap",
                        Png8,
                        vec![
                            PackChannel::map(Metallic, R),
                            PackChannel::map(Ao, R),
                            PackChannel::constant(1.0),
                            PackChannel::map(Roughness, R).inverted(),
                        ],
                    ),
                    optional(output("Height", "Height", Png16, gray(Height))),
                    optional(output("Opacity", "Opacity", Png8, gray(Opacity))),
                    optional(output("Emission", "Emission", Png8, rgb(Emissive))),
                ],
            ),
            EnginePreset::UnityBuiltIn => (
                "{name}_{map}",
                vec![
                    output("Albedo", "Albedo", Png8, rgb(BaseColor)),
                    output("Normal", "Normal", Png8, rgb(Normal)),
                    output(
                        "Metallic/Smoothness",
                        "MetallicSmoothness",
                        Png8,
                        vec![
                            PackChannel::map(Metallic, R),
                            PackChannel::map(Metallic, R),
                            PackChannel::map(Metallic, R),
                            PackChannel::map(Roughness, R).inverted(),
                        ],
                    ),
                    output("Occlusion", "Occlusion", Png8, gray(Ao)),
                    optional(output("Height", "Height", Png16, gray(Height))),
                    optional(output("Opacity", "Opacity", Png8, gray(Opacity))),
                    optional(output("Emission", "Emission", Png8, rgb(Emissive))),
                ],
            ),
            EnginePreset::Godot => (
                "{name}_{map}",
                vec![
                    output("Albedo", "albedo", Png8, rgb(BaseColor)),
                    output("Normal", "normal", Png8, rgb(Normal)),
                    output("ORM", "orm", Png8, orm()),
                    optional(output("Height", "height", Png16, gray(Height))),
                    optional(output("Opacity", "opacity", Png8, gray(Opacity))),
                    optional(output("Emission", "emission", Png8, rgb(Emissive))),
                ],
            ),
            EnginePreset::GodotTerrain3D => {
                let mut albedo = rgb(BaseColor);
                albedo.push(PackChannel::map(Height, R));
                let mut normal = rgb(Normal);
                normal.push(PackChannel::map(Roughness, R));
                (
                    "{name}_{map}",
                    vec![
                        output("Albedo + height", "albedo_height", Png8, albedo),
                        output("Normal + roughness", "normal_roughness", Png8, normal),
                    ],
                )
            }
            EnginePreset::Separate => (
                "{name}_{map}",
                vec![
                    output("Base color", "basecolor", Png8, rgb(BaseColor)),
                    output("Normal", "normal", Png8, rgb(Normal)),
                    output("Roughness", "roughness", Png8, gray(Roughness)),
                    output("Metallic", "metallic", Png8, gray(Metallic)),
                    output("Occlusion", "ao", Png8, gray(Ao)),
                    optional(output("Height", "height", Png16, gray(Height))),
                    optional(output("Opacity", "opacity", Png8, gray(Opacity))),
                    optional(output("Emissive", "emissive", Png8, rgb(Emissive))),
                ],
            ),
        };
        Self {
            version: PACK_PROFILE_VERSION,
            preset,
            normal: NormalTarget::Auto,
            resize: ResizePolicy::Keep,
            naming: naming.into(),
            convert_gloss: true,
            outputs,
            padding: Padding::default(),
            quality: PackQuality::default(),
            import_notes: true,
        }
    }

    pub fn normal_convention(&self) -> NormalConvention {
        match self.normal {
            NormalTarget::Auto => self.preset.normal_convention(),
            NormalTarget::DirectX => NormalConvention::DirectX,
            NormalTarget::OpenGl => NormalConvention::OpenGl,
        }
    }

    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.version == 0 || self.version > PACK_PROFILE_VERSION {
            return Err(ProfileError::Version);
        }
        if let ResizePolicy::MaxSize(limit) = self.resize
            && !(1..=PACK_MAX_AXIS).contains(&limit)
        {
            return Err(ProfileError::MaxSize);
        }
        if !template_tokens_valid(&self.naming) {
            return Err(ProfileError::NamingTemplate);
        }
        let mut names = std::collections::BTreeSet::new();
        let mut any = false;
        for output in &self.outputs {
            if output.suffix.trim().is_empty() || !crate::export::valid_name(&output.suffix, false)
            {
                return Err(ProfileError::Suffix);
            }
            if !output.enabled {
                continue;
            }
            any = true;
            if !output.format.allows_channels(output.channels.len()) {
                return Err(ProfileError::ChannelCount);
            }
            if output.srgb && !output.format.allows_srgb(output.channels.len()) {
                return Err(ProfileError::Srgb);
            }
            if output.channels.iter().any(|channel| {
                matches!(channel.source, PackSource::Constant(v) if !v.is_finite() || !(0.0..=1.0).contains(&v))
            }) {
                return Err(ProfileError::Constant);
            }
            let name = expand_pack_name(&self.naming, "set", &output.suffix, "2K")?;
            if !names.insert(format!("{name}.{}", output.format.extension()).to_lowercase()) {
                return Err(ProfileError::DuplicateName);
            }
        }
        if any {
            Ok(())
        } else {
            Err(ProfileError::NoOutputs)
        }
    }
}

fn template_tokens_valid(template: &str) -> bool {
    let mut rest = template;
    while let Some(position) = rest.find(['{', '}']) {
        if rest.as_bytes()[position] != b'{' {
            return false;
        }
        let tail = &rest[position + 1..];
        let Some(end) = tail.find('}') else {
            return false;
        };
        if !matches!(&tail[..end], "name" | "map" | "res") {
            return false;
        }
        rest = &tail[end + 1..];
    }
    true
}

/// Expand `{name}`, `{map}` and `{res}`, then check the stem is a valid file name.
pub fn expand_pack_name(
    template: &str,
    name: &str,
    map: &str,
    res: &str,
) -> Result<String, ProfileError> {
    if !template_tokens_valid(template) {
        return Err(ProfileError::NamingTemplate);
    }
    let stem = template
        .replace("{name}", name)
        .replace("{map}", map)
        .replace("{res}", res);
    if crate::export::valid_name(&stem, false) && stem.len() <= 200 {
        Ok(stem)
    } else {
        Err(ProfileError::NamingTemplate)
    }
}

/// `{res}`: whole kibi-pixel edges as `2K`, anything else as the pixel count.
pub fn resolution_token([width, height]: [u32; 2]) -> String {
    let edge = width.max(height);
    if edge >= 1024 && edge.is_multiple_of(1024) {
        format!("{}K", edge / 1024)
    } else {
        edge.to_string()
    }
}
