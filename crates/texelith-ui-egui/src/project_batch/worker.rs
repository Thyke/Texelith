use super::*;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use texelith_io::project_io as io;

pub(super) enum Task {
    Open {
        token: ProjectOpenToken,
        path: PathBuf,
        overrides: BTreeMap<AssetId, PathBuf>,
        accepted: BTreeMap<AssetId, [u8; 32]>,
    },
    Save {
        path: PathBuf,
        old: Option<PathBuf>,
        document: Box<ProjectFile>,
        source_paths: SourcePaths,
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
    Opened(ProjectOpenToken, Result<Box<Opened>, String>),
    Saved(Result<Saved, String>),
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
                Task::Open { token, path, overrides, accepted } => Reply::Opened(token, open(token,path,overrides,accepted).map(Box::new)),
                Task::Save { path, old, document, source_paths, revision, view_revision } => Reply::Saved(save(path,old,*document,source_paths,revision,view_revision)),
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
fn convention(dto: &ProjectFile) -> NormalConvention {
    dto.graph
        .graph
        .iter()
        .find_map(|n| {
            if let MaterialNodeParams::NormalSource { convention, .. } = n.params {
                Some(convention)
            } else {
                None
            }
        })
        .unwrap_or(NormalConvention::OpenGl)
}
fn source_mut(params: &mut MaterialNodeParams) -> Option<&mut SourceDescriptor> {
    match params {
        MaterialNodeParams::LegacySource(s)
        | MaterialNodeParams::ColorSource(s)
        | MaterialNodeParams::HeightSource(s)
        | MaterialNodeParams::NormalSource { source: s, .. } => Some(s),
        _ => None,
    }
}
fn open(
    token: ProjectOpenToken,
    path: PathBuf,
    overrides: BTreeMap<AssetId, PathBuf>,
    accepted: BTreeMap<AssetId, [u8; 32]>,
) -> Result<Opened, String> {
    let path = absolute(&path)?;
    io::recover_project(&path).map_err(err)?;
    let value = io::read_json(&path).map_err(err)?;
    let mut dto = io::read_project(&io::canonical_json(&value).map_err(err)?)
        .map_err(err)?
        .into_document();
    let convention = convention(&dto);
    let mut assets = BTreeMap::new();
    let mut uploads = VecDeque::new();
    let mut replacements = HashMap::new();
    let mut issues = vec![];
    let mut changed = false;
    let mut retained = 0usize;
    for asset in &mut dto.assets {
        let requested = overrides
            .get(&asset.id)
            .cloned()
            .unwrap_or_else(|| path.parent().unwrap().join(&asset.relative_path));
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
        let upload = crate::material_ui::presenter::decode(&canonical, kind, convention)?;
        retained += match &upload.pixels {
            texelith_gpu::TypedSourcePixels::Rgba8 { pixels, .. }
            | texelith_gpu::TypedSourcePixels::NormalRgb8 { pixels, .. } => pixels.len(),
            texelith_gpu::TypedSourcePixels::HeightU16(p) => p.len() * 2,
            texelith_gpu::TypedSourcePixels::HeightF32(p) => p.len() * 4,
        };
        if retained > 256 * 1024 * 1024 {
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
                .filter_map(|n| source_mut(&mut n.params))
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
        if uploads.is_empty() {
            return Err(text("project-no-relink"));
        }
        for asset in &mut dto.assets {
            asset.relative_path = relative(path.parent().unwrap(), &assets[&asset.id])?;
        }
        for source in dto
            .graph
            .graph
            .iter_mut()
            .filter_map(|n| source_mut(&mut n.params))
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
fn save(
    path: PathBuf,
    old: Option<PathBuf>,
    mut document: ProjectFile,
    source_paths: SourcePaths,
    revision: u64,
    view_revision: u64,
) -> Result<Saved, String> {
    let path = absolute(&path)?;
    if !path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".texelith.json")
    {
        return Err(text("project-extension"));
    }
    let base = if let Some(old) = &old {
        absolute(old)?
    } else {
        path.clone()
    };
    let sources: Vec<_> = document
        .graph
        .graph
        .iter_mut()
        .filter_map(|node| source_mut(&mut node.params))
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
    if base != path {
        document = io::rebase_project(&document, &base, &path).map_err(err)?;
    }
    let document = validate_project(document).map_err(err)?.into_document();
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
            graph: graph.into(),
            layers: Default::default(),
            assets: vec![asset.clone()],
            export,
            view: ViewState::default().into(),
        };
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence/T-220");
        fs::create_dir_all(&root).unwrap();
        let path = root.join(format!(
            "existing-assets-{}.texelith.json",
            std::process::id()
        ));
        let saved = save(path, None, document, SourcePaths::new(), 1, 1).unwrap();
        let reopened = io::read_project(&fs::read(&saved.path).unwrap()).unwrap();
        assert_eq!(reopened.document().assets, [asset]);
        fs::remove_file(saved.path).unwrap();
    }
}
