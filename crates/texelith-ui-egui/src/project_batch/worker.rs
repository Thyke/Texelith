use super::*;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use texelith_io::project_io as io;

pub(super) struct LayerMetadata {
    id: LayerId,
    tag: Option<TagColour>,
    pub(super) provenance: Option<SurfaceProvenance>,
}

impl LayerMetadata {
    pub(super) fn from_layer(layer: &Layer) -> Option<Self> {
        let provenance = layer.provenance().cloned();
        (layer.tag.is_some() || provenance.is_some()).then_some(Self {
            id: layer.id,
            tag: layer.tag,
            provenance,
        })
    }
}

pub(super) enum Task {
    NewModel {
        mesh: OpaqueLocator,
        extent: Extent,
        path: PathBuf,
    },
    ImportMeshMap {
        slot: usize,
        extent: Extent,
        path: PathBuf,
    },
    Open {
        token: ProjectOpenToken,
        path: PathBuf,
        overrides: BTreeMap<AssetId, PathBuf>,
        accepted: BTreeMap<AssetId, [u8; 32]>,
        source_quota: Option<texelith_gpu::SourceQuota>,
    },
    Save {
        /// Write a recovery copy (see [`RECOVERY_FORMAT`]), not a project.
        recovery: bool,
        path: PathBuf,
        old: Option<PathBuf>,
        document: Box<ProjectFile>,
        metadata: Vec<LayerMetadata>,
        source_paths: SourcePaths,
        model_links: Option<Box<ModelLinks>>,
        revision: u64,
        view_revision: u64,
    },
}
pub(super) struct Saved {
    pub path: PathBuf,
    pub assets: Vec<AssetRef>,
    pub revision: u64,
    pub view_revision: u64,
    pub warning: Option<String>,
}
pub(super) enum Reply {
    NewModel(OpaqueLocator, Extent, Result<Box<LoadedModel>, String>),
    MeshMap(usize, Result<(PathBuf, MeshMapImage), String>),
    Opened(ProjectOpenToken, Result<Box<Opened>, String>),
    Saved(Result<Saved, String>),
}

#[derive(Clone)]
pub(super) struct ModelLinks {
    pub(super) mesh: PathBuf,
    pub(super) maps: [Option<PathBuf>; 4],
}

#[derive(Clone)]
pub(crate) struct LoadedModel {
    pub(super) links: ModelLinks,
    pub(crate) hash: [u8; 32],
    pub(crate) geometry: std::sync::Arc<ModelGeometry>,
    pub(crate) imports: std::sync::Arc<texelith_gpu::mesh_maps::ImportedMeshMaps>,
    pub(crate) uv_wire: egui::ColorImage,
    pub(crate) islands: Vec<u32>,
}

impl LoadedModel {
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.links.mesh
    }
}

fn load_model(path: PathBuf) -> Result<LoadedModel, String> {
    let path = path.canonicalize().map_err(err)?;
    let geometry = texelith_io::mesh::decode_mesh_path(&path)
        .map_err(err)?
        .into_model_geometry();
    texelith_gpu::compare::validate_mesh(&geometry.mesh).map_err(err)?;
    Ok(LoadedModel {
        hash: geometry.content_hash(),
        links: ModelLinks {
            mesh: path,
            maps: Default::default(),
        },
        uv_wire: crate::workspace::model::uv_wire(&geometry.mesh),
        islands: texelith_gpu::mesh_maps::island_ids(&geometry.mesh),
        geometry: std::sync::Arc::new(geometry),
        imports: Default::default(),
    })
}
/// Run a save task on the calling thread (autosave has its own thread).
/// Any other task is refused.
pub(super) fn run_save(task: Task) -> Result<Saved, String> {
    match task {
        Task::Save {
            recovery,
            path,
            old,
            document,
            metadata,
            source_paths,
            model_links,
            revision,
            view_revision,
        } => save(
            SaveTarget {
                path,
                old,
                recovery,
            },
            *document,
            &metadata,
            (source_paths, model_links),
            revision,
            view_revision,
        ),
        _ => Err("not a save task".into()),
    }
}

/// `format` of a recovery copy. It wraps a project whose links are relative
/// to the original project's location (`base`), or absolute where no
/// relative path exists (another drive, a document never saved). Such a file
/// only ever lives in the recovery folder of this machine; its extension
/// ([`crate::autosave::COPY_EXTENSION`]) keeps it apart from projects.
pub(crate) const RECOVERY_FORMAT: &str = "texelith.recovery";

/// A link as a recovery copy stores it when no relative path exists.
fn absolute_link(target: &std::path::Path) -> String {
    let text = target.to_string_lossy();
    text.strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('\\', "/")
}

/// A stand-in relative path for a link resolved through an override; the
/// next save writes the real one from the absolute source path.
fn placeholder_link(target: &std::path::Path) -> String {
    let name: String = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let name = name.trim_matches('.');
    format!("recovered/{}", if name.is_empty() { "asset" } else { name })
}

/// Unwrap a recovery copy: the project with its absolute links moved into
/// `overrides` (the person's relink choices win), and the file its relative
/// links are resolved against.
fn unwrap_recovery(
    value: serde_json::Value,
    overrides: &mut BTreeMap<AssetId, PathBuf>,
) -> Result<(serde_json::Value, PathBuf), String> {
    if value.get("format").and_then(serde_json::Value::as_str) != Some(RECOVERY_FORMAT) {
        return Err(text("project-invalid-path"));
    }
    let base = value
        .get("base")
        .and_then(serde_json::Value::as_str)
        .map(PathBuf::from)
        .filter(|base| base.is_absolute() && base.parent().is_some())
        .ok_or_else(|| text("project-invalid-path"))?;
    let project = value
        .get("project")
        .cloned()
        .ok_or_else(|| text("project-invalid-path"))?;
    let mut dto: ProjectFile = serde_json::from_value(project).map_err(err)?;
    let mut take = |id: AssetId, link: &mut String| {
        let path = PathBuf::from(link.as_str());
        if path.is_absolute() {
            *link = placeholder_link(&path);
            overrides.entry(id).or_insert(path);
        }
    };
    for asset in &mut dto.assets {
        take(asset.id, &mut asset.relative_path);
    }
    // The same ids `open` gives the model's mesh and its four maps.
    let mut ids = (0..).filter(|id| dto.assets.iter().all(|asset| asset.id != *id));
    let (mesh_id, map_ids): (AssetId, Vec<AssetId>) =
        (ids.next().unwrap(), ids.by_ref().take(4).collect());
    if let Some(model) = &mut dto.model {
        take(mesh_id, &mut model.mesh.relative_path);
        for (origin, id) in [
            &mut model.mesh_maps.normal,
            &mut model.mesh_maps.curvature,
            &mut model.mesh_maps.ao,
            &mut model.mesh_maps.id,
        ]
        .into_iter()
        .zip(map_ids)
        {
            if let MeshMapOrigin::Imported(asset) = origin {
                take(id, &mut asset.relative_path);
            }
        }
    }
    Ok((serde_json::to_value(&dto).map_err(err)?, base))
}
pub(super) struct Worker {
    pub send: Sender<Task>,
    pub receive: Receiver<Reply>,
    stop: Sender<()>,
}
impl Worker {
    pub fn spawn() -> Result<Self, String> {
        let (send, receive) = bounded::<Task>(1);
        let (reply, results) = bounded(1);
        let (stop, stopped) = bounded(1);
        std::thread::Builder::new().name("texelith-project-io".into()).spawn(move || loop {
            let task = select! { recv(stopped) -> _ => break, recv(receive) -> r => match r { Ok(t) => t, Err(_) => break } };
            let _reservation = crate::batch_jobs::memory::reserve();
            let result = match task {
                Task::NewModel { mesh, extent, path } => Reply::NewModel(mesh, extent, load_model(path).map(Box::new)),
                Task::ImportMeshMap { slot, extent, path } => Reply::MeshMap(slot, (|| {
                    let path = path.canonicalize().map_err(err)?;
                    let image = texelith_io::mesh::decode_mesh_map_path(&path, extent).map_err(err)?;
                    Ok((path, image))
                })()),
                Task::Open { token, path, overrides, accepted, source_quota } => Reply::Opened(token, open(token,path,overrides,accepted,source_quota).map(Box::new)),
                task @ Task::Save { .. } => Reply::Saved(run_save(task)),
            };
            select! { recv(stopped) -> _ => break, send(reply,result) -> r => if r.is_err() { break } }
        }).map_err(|e| e.to_string())?;
        Ok(Self {
            send,
            receive: results,
            stop,
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
    }
}

fn err(e: impl ToString) -> String {
    e.to_string()
}
fn absolute(path: &std::path::Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    Ok(std::fs::canonicalize(parent).map_err(err)?.join(
        path.file_name()
            .ok_or_else(|| text("project-invalid-path"))?,
    ))
}
fn decode_project_source(
    path: &std::path::Path,
    kind: crate::material_ui::ImportKind,
    convention: NormalConvention,
    imported_scalar: bool,
) -> Result<TypedSourceUpload, String> {
    crate::material_ui::decode_source(path, kind, convention, imported_scalar)
}
fn open(
    token: ProjectOpenToken,
    path: PathBuf,
    overrides: BTreeMap<AssetId, PathBuf>,
    accepted: BTreeMap<AssetId, [u8; 32]>,
    source_quota: Option<texelith_gpu::SourceQuota>,
) -> Result<Opened, String> {
    let path = absolute(&path)?;
    // A recovery copy resolves its links against the original project's
    // location; anything it could not express relatively arrives absolute.
    // Its wrapper is not a project, so an interrupted write is finished as
    // plain JSON.
    let recovery = crate::autosave::is_recovery_file(&path);
    if recovery {
        io::recover_json(&path).map_err(err)?;
    } else {
        io::recover_project(&path).map_err(err)?;
    }
    let value = io::read_json(&path).map_err(err)?;
    let mut overrides = overrides;
    let (value, base) = if recovery {
        unwrap_recovery(value, &mut overrides)?
    } else {
        (value, path.clone())
    };
    let base_dir = base.parent().unwrap().to_path_buf();
    let relative = |from: &std::path::Path, to: &std::path::Path| match relative(from, to) {
        Err(_) if recovery => Ok(placeholder_link(to)),
        result => result,
    };
    let validated = io::read_project(&io::canonical_json(&value).map_err(err)?).map_err(err)?;
    let conventions: HashMap<_, _> = validated
        .graph()
        .material_nodes()
        .iter()
        .filter_map(|node| node.params.normal_source())
        .map(|(source, convention)| (source.content_hash, convention))
        .collect();
    let mut dto = validated.into_document();
    let surface_set = dto
        .layers
        .walk()
        .any(|layer| layer.imported_maps().is_some());
    // The configured source quota also bounds project reloads with 4K PBR sets.
    // Keep the existing CPU allowance for other projects and headless callers.
    let memory_limit = if surface_set {
        source_quota.map_or(256 * 1024 * 1024, |quota| quota.max_bytes)
    } else {
        256 * 1024 * 1024
    };
    let imported_scalars: std::collections::HashSet<_> = dto
        .layers
        .sources_mut()
        .filter(|image| image.interpretation == InputInterpretation::LinearHeight)
        .map(|image| image.content_hash)
        .collect();
    let mut assets = BTreeMap::new();
    let mut uploads = VecDeque::new();
    let mut replacements = HashMap::new();
    let mut issues = vec![];
    let mut changed = false;
    let mut retained = 0usize;
    let mut model = None;
    let mut model_ids = (0..).filter(|id| dto.assets.iter().all(|asset| asset.id != *id));
    let mesh_id = model_ids.next().unwrap();
    if let Some(binding) = &mut dto.model {
        let requested = overrides
            .get(&mesh_id)
            .cloned()
            .unwrap_or_else(|| base_dir.join(&binding.mesh.relative_path));
        match requested.canonicalize() {
            Ok(canonical) => {
                let mut loaded = load_model(canonical.clone())?;
                assets.insert(mesh_id, canonical.clone());
                let differs = loaded.hash != binding.mesh.content_hash;
                if differs && accepted.get(&mesh_id) != Some(&loaded.hash) {
                    issues.push(AssetIssue {
                        id: mesh_id,
                        path: canonical,
                        changed: true,
                        decoded_hash: Some(loaded.hash),
                    });
                } else {
                    changed |= differs || overrides.contains_key(&mesh_id);
                    binding.mesh.content_hash = loaded.hash;
                    binding.mesh.relative_path = relative(&base_dir, &canonical)?;
                    let imports =
                        std::sync::Arc::get_mut(&mut loaded.imports).expect("new model maps");
                    for (index, (origin, map)) in [
                        (&mut binding.mesh_maps.normal, &mut imports.normal),
                        (&mut binding.mesh_maps.curvature, &mut imports.curvature),
                        (&mut binding.mesh_maps.ao, &mut imports.ao),
                        (&mut binding.mesh_maps.id, &mut imports.id),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let id = model_ids.next().unwrap();
                        let MeshMapOrigin::Imported(asset) = origin else {
                            continue;
                        };
                        let requested = overrides
                            .get(&id)
                            .cloned()
                            .unwrap_or_else(|| base_dir.join(&asset.relative_path));
                        match requested.canonicalize() {
                            Ok(canonical) => {
                                let image = texelith_io::mesh::decode_mesh_map_path(
                                    &canonical,
                                    binding.extent,
                                )
                                .map_err(err)?;
                                let differs = image.content_hash != asset.content_hash;
                                assets.insert(id, canonical.clone());
                                if differs && accepted.get(&id) != Some(&image.content_hash) {
                                    issues.push(AssetIssue {
                                        id,
                                        path: canonical,
                                        changed: true,
                                        decoded_hash: Some(image.content_hash),
                                    });
                                } else {
                                    retained += image.rgba8.len();
                                    if retained as u64 > memory_limit {
                                        return Err(text("project-memory-limit"));
                                    }
                                    changed |= differs || overrides.contains_key(&id);
                                    asset.content_hash = image.content_hash;
                                    asset.relative_path = relative(&base_dir, &canonical)?;
                                    *map = Some(image);
                                    loaded.links.maps[index] = Some(canonical);
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                issues.push(AssetIssue {
                                    id,
                                    path: requested,
                                    changed: false,
                                    decoded_hash: None,
                                });
                            }
                            Err(e) => return Err(err(e)),
                        }
                    }
                    model = Some(loaded);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                issues.push(AssetIssue {
                    id: mesh_id,
                    path: requested,
                    changed: false,
                    decoded_hash: None,
                });
            }
            Err(e) => return Err(err(e)),
        }
    }
    for asset in &mut dto.assets {
        let requested = overrides
            .get(&asset.id)
            .cloned()
            .unwrap_or_else(|| base_dir.join(&asset.relative_path));
        let canonical = match std::fs::canonicalize(&requested) {
            Ok(path) => path,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                issues.push(AssetIssue {
                    id: asset.id,
                    path: requested,
                    changed: false,
                    decoded_hash: None,
                });
                continue;
            }
            Err(e) => return Err(err(e)),
        };
        assets.insert(asset.id, canonical.clone());
        let kind = match asset.interpretation {
            InputInterpretation::SrgbPhoto => crate::material_ui::ImportKind::Photo,
            InputInterpretation::LinearHeight => crate::material_ui::ImportKind::Height,
            InputInterpretation::LinearNormal => crate::material_ui::ImportKind::Normal,
        };
        let convention = conventions
            .get(&asset.decoded_hash)
            .copied()
            .unwrap_or(NormalConvention::OpenGl);
        let upload = decode_project_source(
            &canonical,
            kind,
            convention,
            imported_scalars.contains(&asset.decoded_hash),
        )?;
        retained += match &upload.pixels {
            texelith_gpu::TypedSourcePixels::Rgba8 { pixels, .. }
            | texelith_gpu::TypedSourcePixels::NormalRgb8 { pixels, .. } => pixels.len(),
            texelith_gpu::TypedSourcePixels::HeightU16(p) => p.len() * 2,
            texelith_gpu::TypedSourcePixels::HeightF32(p) => p.len() * 4,
        };
        if retained as u64 > memory_limit {
            return Err(text("project-memory-limit"));
        }
        let old_hash = asset.decoded_hash;
        let key = source_key(old_hash, asset.interpretation);
        // Schema-2 documents keep layer images in the layer stack.
        let differs = old_hash != upload.descriptor.content_hash
            || dto
                .graph
                .graph
                .iter_mut()
                .filter_map(|n| n.params.linked_source_mut())
                .chain(dto.layers.sources_mut())
                .any(|s| {
                    source_key(s.content_hash, s.interpretation) == key
                        && s.extent != upload.descriptor.extent
                });
        if differs && accepted.get(&asset.id) != Some(&upload.descriptor.content_hash) {
            issues.push(AssetIssue {
                id: asset.id,
                path: canonical,
                changed: true,
                decoded_hash: Some(upload.descriptor.content_hash),
            });
        } else {
            replacements
                .entry(key)
                .or_insert_with(|| upload.descriptor.clone());
            changed |= differs || overrides.contains_key(&asset.id);
            asset.decoded_hash = upload.descriptor.content_hash;
            uploads.push_back(upload);
        }
    }
    // Store portable references only after explicit acceptance; use the same
    // checked rebasing helper as Save As rather than persisting native paths.
    if issues.is_empty() {
        for asset in &mut dto.assets {
            asset.relative_path = relative(&base_dir, &assets[&asset.id])?;
        }
        for source in dto
            .graph
            .graph
            .iter_mut()
            .filter_map(|n| n.params.linked_source_mut())
            .chain(dto.layers.sources_mut())
        {
            if let Some(replacement) =
                replacements.get(&source_key(source.content_hash, source.interpretation))
            {
                *source = replacement.clone();
            }
        }
        validate_project(dto.clone()).map_err(err)?;
    } else {
        uploads.clear();
    }
    Ok(Opened {
        token,
        path,
        document: dto,
        assets,
        uploads,
        issues,
        changed,
        accepted,
        model,
    })
}
fn relative(base: &std::path::Path, target: &std::path::Path) -> Result<String, String> {
    let b: Vec<_> = base.components().collect();
    let t: Vec<_> = target.components().collect();
    let common = b.iter().zip(&t).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return Err(text("project-different-volume"));
    }
    let mut parts = vec!["..".to_owned(); b.len() - common];
    parts.extend(
        t[common..]
            .iter()
            .map(|p| p.as_os_str().to_string_lossy().into_owned()),
    );
    Ok(parts.join("/"))
}
/// Put each baked set's provenance back, with its source located relative
/// to the folder the project is saved in (absent across volumes).
fn restore_metadata(
    document: &mut ProjectFile,
    metadata: &[LayerMetadata],
    folder: &std::path::Path,
) {
    document.layers.visit_mut(|layer| {
        let Some(saved) = metadata.iter().find(|m| m.id == layer.id) else {
            return;
        };
        layer.tag = saved.tag;
        if layer.imported_maps().is_some()
            && let Some(saved) = &saved.provenance
        {
            let mut saved = saved.clone();
            if saved.flattened_from.is_none() {
                let source = std::fs::canonicalize(&saved.path)
                    .unwrap_or_else(|_| PathBuf::from(&saved.path));
                saved.relative_path = relative(folder, &source).ok();
            }
            layer.set_provenance(Some(Box::new(saved)));
        }
    });
}
/// Where a save goes: the file, the document's current file (links are
/// relative to it until rebased), and whether this is a recovery copy.
struct SaveTarget {
    path: PathBuf,
    old: Option<PathBuf>,
    recovery: bool,
}

fn save(
    target: SaveTarget,
    mut document: ProjectFile,
    metadata: &[LayerMetadata],
    paths: (SourcePaths, Option<Box<ModelLinks>>),
    revision: u64,
    view_revision: u64,
) -> Result<Saved, String> {
    let SaveTarget {
        path,
        old,
        recovery,
    } = target;
    let path = absolute(&path)?;
    let extension_ok = if recovery {
        crate::autosave::is_recovery_file(&path)
    } else {
        crate::library::is_project_file(&path)
    };
    if !extension_ok {
        return Err(text("project-extension"));
    }
    let base = if let Some(old) = &old {
        absolute(old)?
    } else {
        path.clone()
    };
    // A recovery copy keeps links relative to the original project and
    // falls back to absolute paths; a project needs relative ones.
    let relative = |from: &std::path::Path, to: &std::path::Path| match relative(from, to) {
        Err(_) if recovery => Ok(absolute_link(to)),
        result => result,
    };
    let (source_paths, model_links) = paths;
    if let Some(model) = &mut document.model
        && let Some(links) = model_links
    {
        let parent = base.parent().unwrap();
        model.mesh.relative_path = relative(parent, &links.mesh)?;
        for (origin, target) in [
            &mut model.mesh_maps.normal,
            &mut model.mesh_maps.curvature,
            &mut model.mesh_maps.ao,
            &mut model.mesh_maps.id,
        ]
        .into_iter()
        .zip(links.maps)
        {
            if let (MeshMapOrigin::Imported(asset), Some(target)) = (origin, target) {
                asset.relative_path = relative(parent, &target)?;
            }
        }
    }
    let sources: Vec<_> = document
        .graph
        .graph
        .iter_mut()
        .filter_map(|node| node.params.linked_source_mut())
        .chain(document.layers.sources_mut())
        .map(|source| (source.content_hash, source.interpretation))
        .collect();
    document
        .assets
        .retain(|asset| sources.contains(&(asset.decoded_hash, asset.interpretation)));
    for (hash, interpretation) in sources {
        if document
            .assets
            .iter()
            .any(|asset| asset.decoded_hash == hash && asset.interpretation == interpretation)
        {
            continue;
        }
        let target = source_paths
            .get(&source_key(hash, interpretation))
            .ok_or_else(|| text("project-source-path-missing"))?;
        let target = std::fs::canonicalize(target).map_err(err)?;
        let id = (1..)
            .find(|id| document.assets.iter().all(|asset| asset.id != *id))
            .expect("finite asset list");
        document.assets.push(AssetRef {
            id,
            relative_path: relative(base.parent().unwrap(), &target)?,
            decoded_hash: hash,
            interpretation,
        });
    }
    if recovery {
        restore_metadata(&mut document, metadata, base.parent().unwrap());
        let value = serde_json::json!({
            "format": RECOVERY_FORMAT,
            "version": 1,
            "base": absolute_link(&base),
            "project": serde_json::to_value(&document).map_err(err)?,
        });
        let warning = match io::save_json(&path, &value).map_err(err)? {
            io::SaveOutcome::Committed => None,
            io::SaveOutcome::CommittedWithCleanup { error, .. } => Some(error.to_string()),
        };
        return Ok(Saved {
            path,
            assets: document.assets,
            revision,
            view_revision,
            warning,
        });
    }
    if base != path {
        document = io::rebase_project(&document, &base, &path).map_err(err)?;
    }
    let mut document = validate_project(document).map_err(err)?.into_document();
    restore_metadata(&mut document, metadata, path.parent().unwrap());
    let warning = match io::save_project(&path, &document).map_err(err)? {
        io::SaveOutcome::Committed => None,
        io::SaveOutcome::CommittedWithCleanup { error, .. } => Some(error.to_string()),
    };
    Ok(Saved {
        path,
        assets: document.assets,
        revision,
        view_revision,
        warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn recovery_copies_keep_absolute_links_as_overrides_with_valid_stand_ins() {
        let root_fixture = crate::test_support::unique_temp_dir("recovery-links");
        let root = root_fixture.path().canonicalize().unwrap();
        let project = root.join("crate.texelith");
        let mut c = Controls::new_material();
        c.start_mix(Some(crate::library::SOLIDS[0].1), 1024);
        c.save_project_to(project.clone(), true).unwrap();
        let start = std::time::Instant::now();
        while c.project_busy() {
            c.poll_project_io();
            assert!(start.elapsed() < crate::test_support::POLL_TIMEOUT);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
        // A source on another drive can only be written absolute.
        let elsewhere = if cfg!(windows) {
            "Z:/textures/rust plate.png"
        } else {
            "/elsewhere/textures/rust plate.png"
        };
        saved["assets"] = serde_json::json!([{
            "id": 1,
            "relative_path": elsewhere,
            "decoded_hash": vec![0u8; 32],
            "interpretation": "SrgbPhoto",
        }]);
        let wrapper = serde_json::json!({
            "format": RECOVERY_FORMAT,
            "version": 1,
            "base": absolute_link(&project),
            "project": saved,
        });
        let mut overrides = BTreeMap::from([(7, root.join("chosen.png"))]);
        let (value, base) = unwrap_recovery(wrapper, &mut overrides).unwrap();
        assert_eq!(base, PathBuf::from(absolute_link(&project)));
        assert_eq!(overrides.get(&1), Some(&PathBuf::from(elsewhere)));
        assert_eq!(overrides.get(&7), Some(&root.join("chosen.png")));
        let stand_in = value["assets"][0]["relative_path"].as_str().unwrap();
        assert_eq!(stand_in, "recovered/rustplate.png");
        // Anything that is not a recovery copy is refused.
        let plain = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
        assert!(unwrap_recovery(plain, &mut BTreeMap::new()).is_err());
    }

    #[test]
    fn dropped_mix_project_waits_for_dirty_inactive_slot_confirmation() {
        use crate::controls::DocumentFamily;
        use crate::input_locale::DirtyChoice;
        use std::time::{Duration, Instant};

        let root_fixture = crate::test_support::unique_temp_dir("drop-project");
        let root = root_fixture.path().to_path_buf();
        let path = root.join("mix.texelith");
        let mut c = Controls::new_material();
        c.start_mix(Some(crate::library::SOLIDS[0].1), 1024);
        c.save_project_to(path.clone(), true).unwrap();
        let wait = |c: &mut Controls, done: fn(&Controls) -> bool| {
            let start = Instant::now();
            while !done(c) {
                c.poll_project_io();
                assert!(
                    start.elapsed() < crate::test_support::POLL_TIMEOUT,
                    "{}",
                    c.project_feedback()
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        wait(&mut c, |c| !c.project_busy());
        let saved = c.session.snapshot().unwrap().graph;
        c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        let edited = c.session.snapshot();
        c.activate_document(DocumentFamily::Material);

        c.drop_paths(vec![path.clone()]);
        wait(&mut c, |c| c.pending_replacement().is_some());
        assert_eq!(c.active, DocumentFamily::Material);
        assert_eq!(c.guarded_project_target(), Some(DocumentFamily::Mix));
        c.resolve_dirty(DirtyChoice::Cancel);
        assert_eq!(c.active, DocumentFamily::Material);
        c.activate_document(DocumentFamily::Mix);
        assert_eq!(c.session.snapshot(), edited);
        c.activate_document(DocumentFamily::Material);

        c.drop_paths(vec![path]);
        wait(&mut c, |c| c.pending_replacement().is_some());
        c.resolve_dirty(DirtyChoice::Discard);
        assert_eq!(c.active, DocumentFamily::Mix);
        assert_eq!(c.session.snapshot().unwrap().graph, saved);
        assert!(
            c.messages
                .toast
                .as_ref()
                .unwrap()
                .0
                .contains(&c.family_label())
        );
    }

    #[test]
    fn legacy_model_project_opens_in_mix_and_relinks_a_missing_mesh() {
        use crate::controls::DocumentFamily;
        use std::time::{Duration, Instant};
        let root_fixture = crate::test_support::unique_temp_dir("legacy-model");
        let root = root_fixture.path().to_path_buf();
        let root = root.canonicalize().unwrap();
        let mesh = root.join("mesh.obj");
        fs::write(
            &mesh,
            b"v -1 0 -1\nv -1 0 1\nv 1 0 1\nvt 0 0\nvt 0 1\nvt 1 1\nf 1/1 2/2 3/3\n",
        )
        .unwrap();
        let mut controls = Controls::new_material();
        controls.start_mix(Some(crate::library::SOLIDS[0].1), 1024);
        controls.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        let layers = controls
            .session
            .layer_document()
            .unwrap()
            .layers
            .layers
            .clone();
        let poll = |controls: &mut Controls, done: fn(&Controls) -> bool| {
            let start = Instant::now();
            while !done(controls) {
                controls.poll_project_io();
                assert!(
                    start.elapsed() < crate::test_support::POLL_TIMEOUT,
                    "{}",
                    controls.project_feedback()
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        controls.drop_paths(vec![mesh.clone()]);
        assert_eq!(controls.active, DocumentFamily::Mix);
        poll(&mut controls, |c| c.session.model_binding().is_some());
        let binding = controls.session.model_binding().unwrap();
        assert_eq!(binding.extent, Extent::new(1024, 1024).unwrap());
        assert_eq!(
            controls.session.layer_document().unwrap().layers.layers,
            layers
        );
        let expected = binding.mesh.content_hash;
        let maps = root.join("maps");
        fs::create_dir_all(&maps).unwrap();
        let curvature = maps.join("curvature.png");
        use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
        fs::write(
            &curvature,
            encode_png8(
                1024,
                1024,
                PngChannels::Rgb,
                PngColorIntent::Linear,
                &[240, 0, 0].repeat(1024 * 1024),
            )
            .unwrap(),
        )
        .unwrap();
        controls.import_mesh_map(1, curvature);
        poll(&mut controls, |c| !c.project_busy());
        assert!(matches!(
            controls
                .session
                .model_binding()
                .unwrap()
                .mesh_maps
                .curvature,
            MeshMapOrigin::Imported(_)
        ));
        let path = root.join("model.texelith");
        controls.save_project_to(path.clone(), false).unwrap();
        poll(&mut controls, |c| !c.project_busy());
        assert_eq!(controls.project_path(), Some(path.as_path()));
        let mut legacy: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(legacy["kind"], "Mix");
        legacy.as_object_mut().unwrap().remove("kind");
        legacy["view"]["workspace"] = "Model".into();
        let legacy_path = root.join("model.texelith.json");
        fs::write(&legacy_path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        controls.activate_document(DocumentFamily::Material);
        let material = controls.session.snapshot();

        let relocated = root.join("relocated.obj");
        fs::rename(&mesh, &relocated).unwrap();
        controls.drop_paths(vec![legacy_path]);
        poll(&mut controls, |c| !c.project_asset_issues().is_empty());
        assert_eq!(controls.active, DocumentFamily::Mix);
        assert!(!controls.project_asset_issues()[0].changed);
        controls
            .resolve_project_asset(AssetChoice::Relink(relocated))
            .unwrap();
        poll(&mut controls, |c| {
            !c.project_busy() && c.project_asset_issues().is_empty()
        });
        let binding = controls.session.model_binding().unwrap();
        assert_eq!(binding.mesh.content_hash, expected);
        assert_eq!(binding.mesh.relative_path, "relocated.obj");
        let MeshMapOrigin::Imported(asset) = &binding.mesh_maps.curvature else {
            panic!("expected the imported curvature map after reopen");
        };
        assert_eq!(asset.relative_path, "maps/curvature.png");
        assert_eq!(
            controls
                .projects
                .model
                .as_ref()
                .unwrap()
                .imports
                .curvature
                .as_ref()
                .unwrap()
                .content_hash,
            asset.content_hash
        );
        assert_eq!(
            controls.session.layer_document().unwrap().layers.layers,
            layers
        );
        controls.activate_document(DocumentFamily::Material);
        assert_eq!(controls.session.snapshot(), material);
    }

    #[test]
    fn first_save_and_open_link_each_surface_asset_with_its_own_normal_convention() {
        use crate::material_ui::ImportKind;
        use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8, encode_png16};
        let root_fixture = crate::test_support::unique_temp_dir("layer-asset-links");
        let root = root_fixture.path().to_path_buf();
        let extent = Extent::new(16, 16).unwrap();
        let mut paths = SourcePaths::new();
        let mut image = |name: &str, bytes: Vec<u8>, kind, convention| {
            let path = root.join(name);
            fs::write(&path, bytes).unwrap();
            let s = decode_project_source(&path, kind, convention, true)
                .unwrap()
                .descriptor;
            paths.insert(source_key(s.content_hash, s.interpretation), path);
            s
        };
        let photo = |rgb: [u8; 3]| {
            encode_png8(
                16,
                16,
                PngChannels::Rgb,
                PngColorIntent::Srgb,
                &rgb.repeat(256),
            )
            .unwrap()
        };
        let normal = || {
            encode_png8(
                16,
                16,
                PngChannels::Rgb,
                PngColorIntent::Linear,
                &[128, 200, 230].repeat(256),
            )
            .unwrap()
        };
        let scalar = |v| {
            encode_png16(
                16,
                16,
                PngChannels::Scalar,
                PngColorIntent::Linear,
                &[v; 256],
            )
            .unwrap()
        };
        let gl = NormalConvention::OpenGl;
        let dx = NormalConvention::DirectX;
        let base = image("base.png", photo([12, 34, 56]), ImportKind::Photo, gl);
        assert_eq!(base.extent, extent);
        let maps = SurfaceMaps {
            albedo: Some(image(
                "albedo.png",
                photo([78, 90, 12]),
                ImportKind::Photo,
                gl,
            )),
            normal: Some((image("dx.png", normal(), ImportKind::Normal, dx), dx)),
            height: Some(image("height.png", scalar(1000), ImportKind::Height, gl)),
            roughness: Some(image("roughness.png", scalar(2000), ImportKind::Height, gl)),
            metallic: Some(image(
                "metallic.png",
                encode_png8(
                    16,
                    16,
                    PngChannels::Scalar,
                    PngColorIntent::Linear,
                    &[128; 256],
                )
                .unwrap(),
                ImportKind::Height,
                gl,
            )),
            ao: Some(image("ao.png", scalar(4000), ImportKind::Height, gl)),
            coverage: None,
            opacity: Some(image("opacity.png", scalar(12345), ImportKind::Height, gl)),
            region: Some([0.25, 0., 0.75, 1.]),
            // A set baked from a library project keeps its link on save.
            provenance: Some(Box::new(SurfaceProvenance {
                flattened_from: None,
                path: root
                    .join("library/Brick.texelith.json")
                    .to_string_lossy()
                    .into(),
                relative_path: None,
                digest: [5; 32],
            })),
        };
        fs::create_dir_all(root.join("library")).unwrap();
        fs::write(root.join("library/Brick.texelith.json"), b"{}").unwrap();
        let other = SurfaceMaps {
            normal: Some((image("gl.png", normal(), ImportKind::Normal, gl), gl)),
            ..Default::default()
        };
        let mut s = Session::from_snapshot(EvaluationSnapshot {
            generation: 1,
            graph: material_from_source(base).unwrap(),
        });
        for (i, maps) in [maps, other].into_iter().enumerate() {
            let token = ImportToken(i as u64);
            let files = maps
                .try_map(|p, _| Ok::<_, ()>(OpaqueLocator(format!("{p:?}"))))
                .unwrap();
            s.dispatch(CommandRequest::AddMaterialSet {
                token,
                files: Box::new(files),
            })
            .unwrap();
            s.complete_material_set_import(token, maps).unwrap();
        }
        let nodes = layer_stack(&s.snapshot().unwrap().graph);
        s.dispatch(CommandRequest::GroupLayers { nodes }).unwrap();
        let graph = s.snapshot().unwrap().graph;
        let doc = ProjectFile {
            format: "texelith.project".into(),
            schema_version: 1,
            kind: texelith_core::DocumentKind::Material,
            graph: graph.clone().into(),
            layers: Default::default(),
            model: None,
            assets: vec![],
            export: BuiltinExportPresets
                .find("unreal-v1", 1)
                .unwrap()
                .bind(&graph, &[])
                .unwrap(),
            view: ViewState::default().into(),
        };
        let group = s.layer_document().unwrap().layers.layers[0].id.node();
        s.dispatch(CommandRequest::SetLayerTag {
            node: group,
            tag: Some(TagColour::Blue),
        })
        .unwrap();
        let metadata: Vec<_> = s
            .layer_document()
            .unwrap()
            .layers
            .walk()
            .filter_map(LayerMetadata::from_layer)
            .collect();
        assert_eq!(metadata.len(), 2);
        let saved = save(
            SaveTarget {
                path: root.join("surface.texelith.json"),
                old: None,
                recovery: false,
            },
            doc,
            &metadata,
            (paths.clone(), None),
            1,
            1,
        )
        .unwrap();
        let stored = io::read_project(&fs::read(&saved.path).unwrap()).unwrap();
        assert_eq!(
            stored
                .document()
                .layers
                .layer(LayerId(group.0))
                .unwrap()
                .tag,
            Some(TagColour::Blue)
        );
        let linked: Vec<_> = stored
            .document()
            .layers
            .walk()
            .filter_map(|layer| layer.provenance())
            .collect();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].digest, [5; 32]);
        assert_eq!(
            linked[0].relative_path.as_deref(),
            Some("library/Brick.texelith.json")
        );
        assert_eq!(saved.assets.len(), paths.len());
        for asset in &saved.assets {
            assert_eq!(
                root.join(&asset.relative_path),
                paths[&source_key(asset.decoded_hash, asset.interpretation)]
            );
        }
        let opened = open(
            ProjectOpenToken(1),
            saved.path,
            BTreeMap::new(),
            BTreeMap::new(),
            Some(texelith_gpu::source_quota(2 * 1024 * 1024 * 1024)),
        )
        .unwrap();
        assert!(opened.issues.is_empty());
        assert_eq!(opened.uploads.len(), 9);
        assert!(
            opened
                .document
                .layers
                .walk()
                .any(|layer| layer.provenance().is_some_and(|p| p.digest == [5; 32]))
        );
        assert_eq!(validate_project(opened.document).unwrap().graph(), &graph);
    }

    #[test]
    fn save_uses_existing_asset_references_without_host_paths() {
        let source = SourceDescriptor {
            content_hash: [8; 32],
            extent: Extent::new(16, 16).unwrap(),
            interpretation: InputInterpretation::SrgbPhoto,
        };
        let graph = material_from_source(source.clone()).unwrap();
        let export = BuiltinExportPresets
            .find("unreal-v1", 1)
            .unwrap()
            .bind(&graph, &[])
            .unwrap();
        let asset = AssetRef {
            id: 3,
            relative_path: "images/input.png".into(),
            decoded_hash: source.content_hash,
            interpretation: source.interpretation,
        };
        let document = ProjectFile {
            format: "texelith.project".into(),
            schema_version: 1,
            kind: texelith_core::DocumentKind::Material,
            graph: graph.into(),
            layers: Default::default(),
            model: None,
            assets: vec![asset.clone()],
            export,
            view: ViewState::default().into(),
        };
        let root = crate::test_support::unique_temp_dir("existing-assets");
        let path = root.join("existing-assets.texelith.json");
        let target = SaveTarget {
            path,
            old: None,
            recovery: false,
        };
        let saved = save(target, document, &[], (SourcePaths::new(), None), 1, 1).unwrap();
        let reopened = io::read_project(&fs::read(&saved.path).unwrap()).unwrap();
        assert_eq!(reopened.document().assets, [asset]);
        fs::remove_file(saved.path).unwrap();
    }
}
