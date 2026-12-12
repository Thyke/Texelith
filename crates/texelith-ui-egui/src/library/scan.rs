//! The background library scan: projects and PBR set folders in the library
//! folders, then recent projects, de-duplicated, with digests and thumbnails.
use super::{
    ItemKind, THUMB_SIZE, hex, is_project_file, normal_path, path_key, project_digest,
    project_name, read_image, thumbnail_path,
};
use crate::controls::MaterialSet;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};
use texelith_core::SurfaceProvenance;

/// Content hashes of files by path, valid while length and time match.
pub(crate) type FileHashes = HashMap<PathBuf, (u64, Option<SystemTime>, [u8; 32])>;

/// Deeper folders are not searched even when the scan is recursive.
const MAX_DEPTH: usize = 6;

pub(crate) struct ScanRequest {
    pub folders: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub recursive: bool,
    pub cache: Option<PathBuf>,
    pub hashes: FileHashes,
}

pub(crate) struct ScannedItem {
    pub name: String,
    pub path: PathBuf,
    pub kind: ItemKind,
    pub thumb: Option<egui::ColorImage>,
}

pub(crate) struct ScanResult {
    pub items: Vec<ScannedItem>,
    pub masks: Vec<PathBuf>,
    pub hashes: FileHashes,
}

/// A missing or unreadable file hashes to zeros, so the project digest
/// still changes when the file comes back.
pub(crate) fn file_hash(path: &Path, hashes: &mut FileHashes) -> [u8; 32] {
    let Ok(meta) = std::fs::metadata(path) else {
        hashes.remove(path);
        return [0; 32];
    };
    let (len, time) = (meta.len(), meta.modified().ok());
    if let Some((l, t, hash)) = hashes.get(path)
        && (*l, *t) == (len, time)
    {
        return *hash;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return [0; 32];
    };
    let hash = SurfaceProvenance::digest([bytes.as_slice()]);
    hashes.insert(path.to_path_buf(), (len, time, hash));
    hash
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect();
    paths.sort();
    paths
}

/// Projects in `folder` and set folders directly below it; with `recursive`,
/// the same again in every subfolder that is not itself a set.
fn walk(
    folder: &Path,
    recursive: bool,
    depth: usize,
    projects: &mut Vec<PathBuf>,
    sets: &mut Vec<(PathBuf, MaterialSet)>,
    smart: &mut Vec<PathBuf>,
) {
    for path in entries(folder) {
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(&super::smart::SUFFIX[1..]))
        {
            smart.push(path);
        } else if path.is_dir() {
            if path.file_name().is_some_and(|s| s == super::masks::FOLDER) {
                continue;
            }
            if depth == 0 && path.file_name().is_some_and(|s| s == super::smart::FOLDER) {
                walk(&path, recursive, depth + 1, projects, sets, smart);
                continue;
            }
            if let Some(maps) = folder_set(&path) {
                sets.push((path, maps));
            } else if recursive && depth < MAX_DEPTH {
                walk(&path, recursive, depth + 1, projects, sets, smart);
            }
        } else if is_project_file(&path) {
            projects.push(path);
        }
    }
}

fn folder_set(path: &Path) -> Option<MaterialSet> {
    let files: Vec<_> = entries(path).into_iter().filter(|p| p.is_file()).collect();
    if files.iter().any(|p| is_project_file(p)) {
        return None;
    }
    MaterialSet::detect(files)
}

fn thumbnail(path: &Path) -> Option<egui::ColorImage> {
    let image = read_image(path, texelith_io::ColorIntent::PhotoSrgb)?;
    Some(crate::workspace::thumbnail_sized(&image, THUMB_SIZE))
}

pub(crate) fn scan(mut request: ScanRequest) -> ScanResult {
    let mut projects = Vec::new();
    let mut sets = Vec::new();
    let mut smart = Vec::new();
    for folder in &request.folders {
        if let Some(set) = folder_set(folder) {
            sets.push((folder.clone(), set));
        }
        walk(
            folder,
            request.recursive,
            0,
            &mut projects,
            &mut sets,
            &mut smart,
        );
    }
    projects.extend(request.recent.iter().filter(|p| p.is_file()).cloned());
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for path in smart {
        if seen.insert(path_key(&path)) {
            items.push(super::smart::scan_item(normal_path(&path)));
        }
    }
    for path in projects {
        if !seen.insert(path_key(&path)) {
            continue;
        }
        let digest = project_digest(&path, &mut request.hashes).ok();
        let cached = digest
            .zip(request.cache.as_ref())
            .map(|(digest, cache)| cache.join(hex(&digest)).join("thumb.png"));
        let thumb =
            thumbnail(&thumbnail_path(&path)).or_else(|| cached.as_deref().and_then(thumbnail));
        items.push(ScannedItem {
            name: project_name(&path),
            path: normal_path(&path),
            kind: ItemKind::Project { digest },
            thumb,
        });
    }
    for (folder, maps) in sets {
        if !seen.insert(path_key(&folder)) {
            continue;
        }
        items.push(ScannedItem {
            name: folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: normal_path(&folder),
            kind: ItemKind::Set(Box::new(maps)),
            thumb: None,
        });
    }
    ScanResult {
        masks: request
            .folders
            .iter()
            .flat_map(|folder| entries(&folder.join(super::masks::FOLDER)))
            .filter(|p| p.extension().is_some_and(|e| e == "texelith-mask") && p.is_dir())
            .map(|path| normal_path(&path))
            .collect(),
        items,
        hashes: request.hashes,
    }
}
