//! Group texture files into sets by name, reusing the material-set map tokens.
use crate::{IoError, convention_token, map_token};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use texelith_core::{
    NormalConvention, OutputPort,
    pack::{FileRole, PackMap, PackSet, PackSetFile},
};

/// File extensions the Pack module reads.
pub const PACK_IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "tga", "tif", "tiff", "exr"];

pub fn is_pack_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            PACK_IMAGE_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// What a file name says about its set and map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackFileHint {
    pub set: String,
    pub role: FileRole,
    pub convention: Option<NormalConvention>,
    pub resolution: Option<u32>,
    pub priority: u8,
}

struct Token<'a> {
    start: usize,
    end: usize,
    lower: &'a str,
}

/// Map tokens beyond the material-set table: emissive, packed ORM/ARM and
/// glossiness/smoothness spellings.
fn pack_token(token: &str) -> Option<(FileRole, u8)> {
    match token {
        "emissive" | "emission" | "emit" | "glow" => Some((FileRole::Map(PackMap::Emissive), 0)),
        "orm" | "arm" | "occlusionroughnessmetallic" | "aorm" => Some((FileRole::Orm, 0)),
        "glossiness" | "smoothness" => Some((FileRole::Gloss, 1)),
        _ => {
            let (channel, priority, gloss) = map_token(token)?;
            let role = match channel {
                None => FileRole::Ignored,
                Some(OutputPort::Roughness) if gloss => FileRole::Gloss,
                Some(OutputPort::Albedo) => FileRole::Map(PackMap::BaseColor),
                Some(OutputPort::Normal) => FileRole::Map(PackMap::Normal),
                Some(OutputPort::Roughness) => FileRole::Map(PackMap::Roughness),
                Some(OutputPort::Metallic) => FileRole::Map(PackMap::Metallic),
                Some(OutputPort::Ao) => FileRole::Map(PackMap::Ao),
                Some(OutputPort::Height) => FileRole::Map(PackMap::Height),
                Some(OutputPort::Mask) => FileRole::Map(PackMap::Opacity),
                Some(_) => FileRole::Ignored,
            };
            Some((role, priority))
        }
    }
}

/// Engine-style suffixes, only after a `T_` prefix (`T_Brick_D`).
fn unreal_suffix(token: &str) -> Option<FileRole> {
    Some(match token {
        "d" | "bc" | "b" => FileRole::Map(PackMap::BaseColor),
        "n" => FileRole::Map(PackMap::Normal),
        "r" => FileRole::Map(PackMap::Roughness),
        "m" => FileRole::Map(PackMap::Metallic),
        "o" => FileRole::Map(PackMap::Ao),
        "h" => FileRole::Map(PackMap::Height),
        "e" => FileRole::Map(PackMap::Emissive),
        "a" | "op" => FileRole::Map(PackMap::Opacity),
        "g" => FileRole::Gloss,
        "mra" | "rma" => return None,
        _ => return pack_token(token).map(|(role, _)| role),
    })
}

fn resolution_token(token: &str) -> Option<u32> {
    match token {
        "512" => Some(512),
        "1k" | "1024" => Some(1024),
        "2k" | "2048" => Some(2048),
        "4k" | "4096" => Some(4096),
        "8k" | "8192" => Some(8192),
        "16k" => Some(16384),
        _ => None,
    }
}

/// Tokens that describe a file, not the material: resolution, container,
/// level of detail and normal convention.
fn descriptive(token: &str) -> bool {
    resolution_token(token).is_some()
        || convention_token(token).is_some()
        || matches!(
            token,
            "jpg" | "jpeg" | "png" | "exr" | "tif" | "tiff" | "tga" | "dds"
        )
        || token
            .strip_prefix("lod")
            .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

/// Read set name, map, normal convention and resolution from a file name.
/// Returns None for files the Pack module does not read.
pub fn classify_pack_file(path: &Path) -> Option<PackFileHint> {
    if !is_pack_image(path) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let lower = stem.to_ascii_lowercase();
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, c) in lower.char_indices().chain([(lower.len(), '_')]) {
        match (c.is_ascii_alphanumeric(), start) {
            (true, None) => start = Some(index),
            (false, Some(begin)) => {
                tokens.push(Token {
                    start: begin,
                    end: index,
                    lower: &lower[begin..index],
                });
                start = None;
            }
            _ => {}
        }
    }
    let unreal = lower.starts_with("t_") && tokens.len() >= 3;
    let found =
        if unreal {
            unreal_suffix(tokens.last()?.lower).map(|role| (tokens.len() - 1, role, 0))
        } else {
            None
        }
        .or_else(|| {
            tokens.iter().enumerate().rev().find_map(|(index, token)| {
                pack_token(token.lower).map(|(role, p)| (index, role, p))
            })
        });
    let convention = tokens.iter().rev().find_map(|t| convention_token(t.lower));
    let resolution = tokens.iter().rev().find_map(|t| resolution_token(t.lower));
    let (index, role, priority) = found.unwrap_or((tokens.len(), FileRole::Ignored, 0));
    // The set name is everything before the map token, minus descriptive
    // tokens at its end and an engine `T_` prefix at its start.
    let mut kept = &tokens[..index.min(tokens.len())];
    while let Some(last) = kept.last()
        && descriptive(last.lower)
    {
        kept = &kept[..kept.len() - 1];
    }
    if lower.starts_with("t_") && kept.len() > 1 {
        kept = &kept[1..];
    }
    let set = match (kept.first(), kept.last()) {
        (Some(first), Some(last)) => stem[first.start..last.end].to_owned(),
        _ => stem.to_owned(),
    };
    Some(PackFileHint {
        set,
        convention: convention.filter(|_| role == FileRole::Map(PackMap::Normal)),
        role,
        resolution,
        priority,
    })
}

/// Group image files into sets. Sets are keyed by folder and case-folded name;
/// a name used in two folders gets a numeric suffix so outputs never collide.
/// Files whose names carry no map are dropped; the count is returned.
pub fn group_pack_sets(paths: &[PathBuf]) -> (Vec<PackSet>, usize) {
    /// Display name and the files of one (folder, case-folded name) group.
    type Group = (String, Vec<(PackFileHint, PathBuf)>);
    let mut groups: BTreeMap<(PathBuf, String), Group> = BTreeMap::new();
    let mut unrecognized = 0;
    let mut seen = std::collections::BTreeSet::new();
    for path in paths {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(hint) = classify_pack_file(path) else {
            continue;
        };
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let key = (parent, hint.set.to_lowercase());
        groups
            .entry(key)
            .or_insert_with(|| (hint.set.clone(), Vec::new()))
            .1
            .push((hint, path.clone()));
    }
    let mut sets = Vec::new();
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for (_, (name, mut files)) in groups {
        if files.iter().all(|(hint, _)| hint.role == FileRole::Ignored) {
            unrecognized += files
                .iter()
                .filter(|(hint, _)| hint.role == FileRole::Ignored)
                .count();
            continue;
        }
        // Within a role, prefer lower priority, then the larger resolution.
        files.sort_by(|(a, pa), (b, pb)| {
            (a.priority, std::cmp::Reverse(a.resolution), pa).cmp(&(
                b.priority,
                std::cmp::Reverse(b.resolution),
                pb,
            ))
        });
        let count = names.entry(name.to_lowercase()).or_default();
        *count += 1;
        let name = if *count == 1 {
            name
        } else {
            format!("{name}_{count}")
        };
        sets.push(PackSet {
            name,
            files: files
                .into_iter()
                .map(|(hint, path)| PackSetFile {
                    path,
                    role: hint.role,
                    convention: hint.convention,
                    priority: hint.priority,
                    dimensions: None,
                    error: None,
                })
                .collect(),
            normal_source: None,
        });
    }
    sets.sort_by_key(|set| set.name.to_lowercase());
    (sets, unrecognized)
}

/// Image files in `folder`, optionally including subfolders, sorted.
pub fn scan_pack_folder(folder: &Path, recursive: bool) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                // Skip our own staging/backup folders and hidden folders.
                let hidden = entry.file_name().to_string_lossy().starts_with('.');
                if recursive && !hidden {
                    pending.push(path);
                }
            } else if kind.is_file() && is_pack_image(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Pixel size from the file header, without decoding pixels.
pub fn probe_pack_dimensions(path: &Path) -> Result<[u32; 2], IoError> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "exr" => {
            let meta = exr::meta::MetaData::read_from_file(path, false)
                .map_err(|_| IoError::InvalidPixels)?;
            let header = meta.headers.first().ok_or(IoError::InvalidPixels)?;
            Ok([
                u32::try_from(header.layer_size.0).map_err(|_| IoError::InvalidPixels)?,
                u32::try_from(header.layer_size.1).map_err(|_| IoError::InvalidPixels)?,
            ])
        }
        "tif" | "tiff" => {
            let file = std::io::BufReader::new(std::fs::File::open(path)?);
            let mut decoder = tiff::decoder::Decoder::new(file)
                .map_err(|e| IoError::Io(std::io::Error::other(e.to_string())))?;
            let (w, h) = decoder
                .dimensions()
                .map_err(|e| IoError::Io(std::io::Error::other(e.to_string())))?;
            Ok([w, h])
        }
        _ => {
            let format =
                image::ImageFormat::from_path(path).map_err(|_| IoError::UnsupportedFormat)?;
            let file = std::io::BufReader::new(std::fs::File::open(path)?);
            let (w, h) = image::ImageReader::with_format(file, format).into_dimensions()?;
            Ok([w, h])
        }
    }
}

/// Group `paths` and read every file's pixel size.
pub fn scan_pack_sets(paths: &[PathBuf]) -> (Vec<PackSet>, usize) {
    let (mut sets, unrecognized) = group_pack_sets(paths);
    for file in sets.iter_mut().flat_map(|set| set.files.iter_mut()) {
        match probe_pack_dimensions(&file.path) {
            Ok(size) => file.dimensions = Some(size),
            Err(error) => file.error = Some(error.to_string()),
        }
    }
    (sets, unrecognized)
}
