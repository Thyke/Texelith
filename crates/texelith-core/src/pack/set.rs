//! A texture set found on disk: its files, their roles and what is wrong with it.
use super::{PackMap, PackProfile, PackSource};
use crate::{Component, NormalConvention};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One input channel of a packed file: the map it holds and whether it is
/// stored inverted (smoothness for roughness).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PackTap {
    pub map: PackMap,
    pub invert: bool,
}

/// Input-side channel mapping of a packed file, in RGBA order. It is what
/// lets a packed ORM or MaskMap be split back into separate maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PackedLayout {
    pub channels: [Option<PackTap>; 4],
}

const fn tap(map: PackMap) -> Option<PackTap> {
    Some(PackTap { map, invert: false })
}

const fn inverted(map: PackMap) -> Option<PackTap> {
    Some(PackTap { map, invert: true })
}

impl PackedLayout {
    /// Unity HDRP/URP mask map: metallic, occlusion, detail mask, smoothness.
    pub const MASK_MAP: Self = Self {
        channels: [
            tap(PackMap::Metallic),
            tap(PackMap::Ao),
            None,
            inverted(PackMap::Roughness),
        ],
    };
    /// Unity Built-in metallic map: metallic in RGB, smoothness in alpha.
    pub const METALLIC_SMOOTHNESS: Self = Self {
        channels: [
            tap(PackMap::Metallic),
            None,
            None,
            inverted(PackMap::Roughness),
        ],
    };
    /// Terrain3D albedo: colour in RGB, height in alpha.
    pub const ALBEDO_HEIGHT: Self = Self {
        channels: [
            tap(PackMap::BaseColor),
            tap(PackMap::BaseColor),
            tap(PackMap::BaseColor),
            tap(PackMap::Height),
        ],
    };
    /// Terrain3D normal: normal in RGB, roughness in alpha.
    pub const NORMAL_ROUGHNESS: Self = Self {
        channels: [
            tap(PackMap::Normal),
            tap(PackMap::Normal),
            tap(PackMap::Normal),
            tap(PackMap::Roughness),
        ],
    };
    pub const PRESETS: [Self; 4] = [
        Self::MASK_MAP,
        Self::METALLIC_SMOOTHNESS,
        Self::ALBEDO_HEIGHT,
        Self::NORMAL_ROUGHNESS,
    ];

    /// The slot holding `map` at `component` (RGB maps keep their own
    /// component), or None.
    pub fn find(&self, map: PackMap, component: Component) -> Option<(Component, bool)> {
        const SLOTS: [Component; 4] = [Component::R, Component::G, Component::B, Component::A];
        let slots = || {
            self.channels
                .iter()
                .zip(SLOTS)
                .filter_map(|(slot, c)| slot.filter(|t| t.map == map).map(|t| (c, t.invert)))
        };
        let count = slots().count();
        if count == 0 {
            return None;
        }
        if count > 1 {
            // A colour map spread over several slots keeps its component.
            if let Some(found) = slots().find(|(c, _)| *c == component) {
                return Some(found);
            }
        }
        slots().next()
    }
}

/// What a file contributes to its set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FileRole {
    Map(PackMap),
    /// Glossiness, read as roughness `1 - gloss` when the profile converts it.
    Gloss,
    /// An already packed occlusion/roughness/metallic (or ARM) file.
    Orm,
    /// Any other packed file, read through its channel mapping.
    Packed(PackedLayout),
    /// A UV coverage mask: white where the mesh uses the texture. It drives
    /// edge padding and is never written.
    Coverage,
    Ignored,
}

impl FileRole {
    /// Every role a chip can be reassigned to, in menu order.
    pub const ALL: [Self; 16] = [
        Self::Map(PackMap::BaseColor),
        Self::Map(PackMap::Normal),
        Self::Map(PackMap::Roughness),
        Self::Gloss,
        Self::Map(PackMap::Metallic),
        Self::Map(PackMap::Ao),
        Self::Orm,
        Self::Packed(PackedLayout::MASK_MAP),
        Self::Packed(PackedLayout::METALLIC_SMOOTHNESS),
        Self::Packed(PackedLayout::ALBEDO_HEIGHT),
        Self::Packed(PackedLayout::NORMAL_ROUGHNESS),
        Self::Map(PackMap::Height),
        Self::Map(PackMap::Opacity),
        Self::Map(PackMap::Emissive),
        Self::Coverage,
        Self::Ignored,
    ];

    /// The input mapping of a packed role.
    pub const fn layout(self) -> Option<PackedLayout> {
        match self {
            Self::Orm => Some(PackedLayout {
                channels: [
                    tap(PackMap::Ao),
                    tap(PackMap::Roughness),
                    tap(PackMap::Metallic),
                    None,
                ],
            }),
            Self::Packed(layout) => Some(layout),
            _ => None,
        }
    }

    /// How this role supplies `map`, if it does.
    pub fn tap(self, map: PackMap) -> Option<SourceTap> {
        self.tap_component(map, Component::R)
    }

    /// How this role supplies `map` when `component` of it is asked for.
    pub fn tap_component(self, map: PackMap, component: Component) -> Option<SourceTap> {
        match (self, map) {
            (Self::Map(own), _) if own == map => Some(SourceTap::Direct),
            (Self::Gloss, PackMap::Roughness) => Some(SourceTap::Gloss),
            _ => {
                let (slot, invert) = self.layout()?.find(map, component)?;
                Some(if invert {
                    SourceTap::PackedInverted(slot)
                } else {
                    SourceTap::Packed(slot)
                })
            }
        }
    }

    pub const fn is_packed(self) -> bool {
        matches!(self, Self::Orm | Self::Packed(_))
    }
}

/// How a resolved source file is read for one map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceTap {
    /// The map's own file; the channel's component is read.
    Direct,
    /// Glossiness file standing in for roughness; the red channel is read.
    Gloss,
    /// One component of a packed file, whatever the channel asked for.
    Packed(Component),
    /// One component of a packed file stored as `1 - value` (smoothness).
    PackedInverted(Component),
}

/// Where edge padding learns which texels are covered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageSource {
    /// A UV coverage mask file (red channel).
    Mask(usize),
    /// The set's opacity map.
    Opacity(MapSource),
    /// The base colour file's alpha, when it has one.
    BaseAlpha(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSource {
    pub file: usize,
    pub tap: SourceTap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackSetFile {
    pub path: PathBuf,
    pub role: FileRole,
    /// Normal convention named by the file (`_gl`, `NormalDX`, ...).
    pub convention: Option<NormalConvention>,
    /// Lower wins when two files claim the same role (height before bump).
    pub priority: u8,
    /// Pixel size read from the header; None until probed or when unreadable.
    pub dimensions: Option<[u32; 2]>,
    /// Why the header could not be read.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackSet {
    pub name: String,
    pub files: Vec<PackSetFile>,
    /// The person's choice for the source normal convention, over file hints.
    #[serde(default)]
    pub normal_source: Option<NormalConvention>,
}

/// Problems shown under a set. They never stop an export by themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetWarning {
    /// An enabled output reads a map the set lacks; its default is used.
    MissingMap(PackMap),
    /// Maps of different pixel sizes; smaller ones are scaled up.
    MixedResolutions,
    /// Roughness comes from a gloss map (converted unless switched off).
    Gloss { converted: bool },
    /// A normal map with no convention hint; it is assumed to match the target.
    UnknownNormalConvention,
    /// More than one file claims a role; the extra file is not used.
    Duplicate(String),
    /// A file whose header could not be read.
    Unreadable(String),
    /// An 8-bit data map (roughness, AO, ...) saved as sRGB colour: its
    /// values are probably gamma-encoded. Found by IO from the file's tags.
    GammaEncoded { file: String, map: PackMap },
}

impl PackSet {
    fn file_name(&self, index: usize) -> String {
        self.files[index]
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The file used for each role: lowest priority, then first listed.
    pub fn active_file(&self, role: FileRole) -> Option<usize> {
        if role == FileRole::Ignored {
            return None;
        }
        self.files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.role == role)
            .min_by_key(|(index, file)| (file.priority, *index))
            .map(|(index, _)| index)
    }

    /// Files that claim a role already taken by another file.
    pub fn duplicates(&self) -> Vec<usize> {
        (0..self.files.len())
            .filter(|&index| {
                let role = self.files[index].role;
                role != FileRole::Ignored && self.active_file(role) != Some(index)
            })
            .collect()
    }

    /// The source of `map`: its own file before a gloss file before a packed
    /// file (ORM first, then other packed files in list order).
    pub fn resolve(&self, map: PackMap) -> Option<MapSource> {
        let mut packed: Vec<FileRole> = self
            .files
            .iter()
            .map(|file| file.role)
            .filter(|role| matches!(role, FileRole::Packed(_)))
            .collect();
        packed.dedup();
        [FileRole::Map(map), FileRole::Gloss, FileRole::Orm]
            .into_iter()
            .chain(packed)
            .filter_map(|role| {
                let tap = role.tap(map)?;
                Some(MapSource {
                    file: self.active_file(role)?,
                    tap,
                })
            })
            .next()
    }

    /// Where padding finds coverage: a UV mask, else the opacity map, else
    /// the base colour file (used only if it has an alpha channel).
    pub fn coverage(&self) -> Option<CoverageSource> {
        if let Some(file) = self.active_file(FileRole::Coverage) {
            return Some(CoverageSource::Mask(file));
        }
        if let Some(source) = self.resolve(PackMap::Opacity) {
            return Some(CoverageSource::Opacity(source));
        }
        self.active_file(FileRole::Map(PackMap::BaseColor))
            .map(CoverageSource::BaseAlpha)
    }

    /// Indices of the files any map resolves to.
    pub fn used_files(&self) -> Vec<usize> {
        let mut files: Vec<_> = PackMap::ALL
            .into_iter()
            .filter_map(|map| self.resolve(map).map(|source| source.file))
            .collect();
        files.sort_unstable();
        files.dedup();
        files
    }

    /// The largest pixel size among the files in use.
    pub fn extent(&self) -> Option<[u32; 2]> {
        self.used_files()
            .into_iter()
            .filter_map(|index| self.files[index].dimensions)
            .max_by_key(|[w, h]| u64::from(*w) * u64::from(*h))
    }

    /// The source normal convention: the person's choice, else the file hint.
    pub fn normal_convention(&self) -> Option<NormalConvention> {
        self.normal_source.or_else(|| {
            let source = self.resolve(PackMap::Normal)?;
            self.files[source.file].convention
        })
    }

    /// Whether `output` has nothing to read from this set and may be skipped.
    pub fn skips(&self, output: &super::PackOutput) -> bool {
        !output.enabled || (output.optional && output.maps().all(|map| self.resolve(map).is_none()))
    }

    pub fn warnings(&self, profile: &PackProfile) -> Vec<SetWarning> {
        let mut warnings = Vec::new();
        let mut missing: Vec<PackMap> = profile
            .outputs
            .iter()
            .filter(|output| !self.skips(output))
            .flat_map(|output| output.channels.iter())
            .filter_map(|channel| match channel.source {
                PackSource::Map(map, _) if self.resolve(map).is_none() => Some(map),
                _ => None,
            })
            .collect();
        missing.sort_unstable();
        missing.dedup();
        warnings.extend(missing.into_iter().map(SetWarning::MissingMap));
        let mut sizes: Vec<[u32; 2]> = self
            .used_files()
            .into_iter()
            .filter_map(|index| self.files[index].dimensions)
            .collect();
        sizes.sort_unstable();
        sizes.dedup();
        if sizes.len() > 1 {
            warnings.push(SetWarning::MixedResolutions);
        }
        if self
            .resolve(PackMap::Roughness)
            .is_some_and(|source| source.tap == SourceTap::Gloss)
        {
            warnings.push(SetWarning::Gloss {
                converted: profile.convert_gloss,
            });
        }
        if self.resolve(PackMap::Normal).is_some() && self.normal_convention().is_none() {
            warnings.push(SetWarning::UnknownNormalConvention);
        }
        warnings.extend(
            self.duplicates()
                .into_iter()
                .map(|index| SetWarning::Duplicate(self.file_name(index))),
        );
        warnings.extend(
            (0..self.files.len())
                .filter(|&index| self.files[index].error.is_some())
                .map(|index| SetWarning::Unreadable(self.file_name(index))),
        );
        warnings
    }
}
