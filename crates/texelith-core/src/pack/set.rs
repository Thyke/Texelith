//! A texture set found on disk: its files, their roles and what is wrong with it.
use super::{PackMap, PackProfile, PackSource};
use crate::{Component, NormalConvention};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What a file contributes to its set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FileRole {
    Map(PackMap),
    /// Glossiness, read as roughness `1 - gloss` when the profile converts it.
    Gloss,
    /// An already packed occlusion/roughness/metallic (or ARM) file.
    Orm,
    Ignored,
}

impl FileRole {
    /// Every role a chip can be reassigned to, in menu order.
    pub const ALL: [Self; 11] = [
        Self::Map(PackMap::BaseColor),
        Self::Map(PackMap::Normal),
        Self::Map(PackMap::Roughness),
        Self::Gloss,
        Self::Map(PackMap::Metallic),
        Self::Map(PackMap::Ao),
        Self::Orm,
        Self::Map(PackMap::Height),
        Self::Map(PackMap::Opacity),
        Self::Map(PackMap::Emissive),
        Self::Ignored,
    ];

    /// How this role supplies `map`, if it does.
    pub fn tap(self, map: PackMap) -> Option<SourceTap> {
        match (self, map) {
            (Self::Map(own), _) if own == map => Some(SourceTap::Direct),
            (Self::Gloss, PackMap::Roughness) => Some(SourceTap::Gloss),
            (Self::Orm, PackMap::Ao) => Some(SourceTap::Packed(Component::R)),
            (Self::Orm, PackMap::Roughness) => Some(SourceTap::Packed(Component::G)),
            (Self::Orm, PackMap::Metallic) => Some(SourceTap::Packed(Component::B)),
            _ => None,
        }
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

    /// The source of `map`: its own file before a gloss file before a packed file.
    pub fn resolve(&self, map: PackMap) -> Option<MapSource> {
        [FileRole::Map(map), FileRole::Gloss, FileRole::Orm]
            .into_iter()
            .filter_map(|role| {
                let tap = role.tap(map)?;
                Some(MapSource {
                    file: self.active_file(role)?,
                    tap,
                })
            })
            .next()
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
