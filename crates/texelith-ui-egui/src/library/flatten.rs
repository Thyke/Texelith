use crate::{
    controls::Controls,
    export_jobs::{ExportJobs, ExportOptions},
    workspace::labels,
};
use std::path::PathBuf;
use texelith_core::*;

struct Bake {
    group: Option<NodeId>,
    revision: u64,
    slot: u64,
    document: u64,
    name: String,
}

/// Own a newly published bake until one history entry takes its references.
pub(crate) struct Install {
    pub token: ImportToken,
    pub revision: u64,
    pub group: Option<NodeId>,
    folder: PathBuf,
}

impl Install {
    pub(crate) fn committed(mut self) {
        self.folder.clear();
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        if self.folder.as_os_str().is_empty() {
            return;
        }
        for name in [
            "albedo.png",
            "normal.png",
            "height.exr",
            "roughness.png",
            "metallic.png",
            "ao.png",
            "coverage.png",
            "assignment.json",
        ] {
            let _ = std::fs::remove_file(self.folder.join(name));
        }
        let _ = std::fs::remove_dir(&self.folder);
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub confirm: Option<u64>,
    pending: Option<Bake>,
    running: Option<(Bake, u64, PathBuf)>,
    pub(crate) export_id: Option<u64>,
    pub import: Option<Install>,
}

impl State {
    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some() || self.running.is_some()
    }
}

/// Address the layer outputs themselves. Named normal and AO include a second,
/// height-derived pass that will still run after the replacement.
fn plan(graph: &Graph, node: NodeId, coverage: bool) -> Result<ExportPlan, String> {
    let layer = graph.material_node(node).ok_or("Missing flatten target")?;
    let mut plan = super::bake::bake_preset(graph)
        .bind(graph, &[])
        .map_err(|e| e.to_string())?;
    plan.outputs.clear();
    plan.displacement.midlevel = 0.;
    use OutputPort as P;
    for (port, name, format) in [
        (P::Albedo, "albedo", ExportFormat::Png8),
        (P::Height, "height", ExportFormat::Exr32),
        (P::Roughness, "roughness", ExportFormat::Png16),
        (P::Metallic, "metallic", ExportFormat::Png16),
        (P::Normal, "normal", ExportFormat::Png8),
        (P::Ao, "ao", ExportFormat::Png16),
        (P::BlendMask, "coverage", ExportFormat::Png16),
    ] {
        if !layer.has_output(port) || (port == P::BlendMask && !coverage) {
            continue;
        }
        let components: &[Component] = if matches!(port, P::Albedo | P::Normal) {
            &[Component::R, Component::G, Component::B]
        } else {
            &[Component::R]
        };
        plan.outputs.push(ExportOutput {
            name: name.into(),
            format,
            normal_has_negative_z: false,
            quantization: None,
            import_hints: None,
            channels: components
                .iter()
                .map(|&c| ChannelSpec {
                    source: ChannelSource::Map(OutputRef { node, port }, c),
                    transfer: if port == P::Albedo {
                        Transfer::Srgb
                    } else {
                        Transfer::Linear
                    },
                    invert: false,
                })
                .collect(),
        });
    }
    Ok(plan)
}

impl Controls {
    pub(crate) fn flatten_disabled(&self, group: Option<NodeId>) -> Option<String> {
        if self.document_busy()
            || self.session.history().active_gesture.is_some()
            || self.session.history().active_stroke.is_some()
        {
            return Some(labels::text("layer-finish-edit"));
        }
        let doc = self.session.layer_document()?;
        if doc.layers.is_empty() {
            return Some(labels::text("flatten-empty"));
        }
        if self.projects.path.is_none() && self.library.cache_root().is_none() {
            return Some(labels::text("library-no-folder"));
        }
        if let Some(group) = group {
            if doc.layers.layer(LayerId(group.0))?.clip_to_below {
                return Some(labels::text("flatten-clipped"));
            }
            if let Some(user) = doc.layers.flatten_dependant(LayerId(group.0)) {
                let mut args = fluent_bundle::FluentArgs::new();
                args.set("name", self.flatten_layer_name(user.id.node()));
                return Some(labels::format("flatten-dependant", Some(&args)));
            }
        }
        if let Some(plan) = self.session.export_settings() {
            let snapshot = self.session.snapshot()?;
            let named = snapshot.graph.material_outputs()?;
            let removed = |id: LayerId| match group {
                Some(group) => {
                    id.node() != group
                        && doc
                            .layers
                            .layer(LayerId(group.0))
                            .is_some_and(|l| l.contains_layer(id))
                }
                None => doc.layers.layer(id).is_some(),
            };
            if plan.outputs.iter().flat_map(|o| &o.channels).any(|c| matches!(c.source,
                ChannelSource::Map(r, _) if named.get(&r.port.map_kind()) != Some(&r) && removed(LayerId(r.node.0)))) {
                return Some(labels::text("flatten-export-used"));
            }
        }
        None
    }

    pub(crate) fn request_flatten(&mut self, group: Option<NodeId>, name: String) {
        if self.flatten_disabled(group).is_none() {
            self.library.flatten.pending = Some(Bake {
                group,
                name,
                revision: self.session.document_revision(),
                slot: self.slot_revision,
                document: self.projects.document_id,
            });
        }
    }

    fn start_flatten(
        &self,
        job: &Bake,
        exports: &mut ExportJobs,
    ) -> Result<(u64, PathBuf), String> {
        let snapshot = self.session.snapshot().ok_or("Missing document")?;
        let doc = self.session.layer_document().ok_or("Missing layers")?;
        let target = job
            .group
            .or_else(|| doc.layers.layers.last().map(|l| l.id.node()))
            .ok_or("Missing layer")?;
        let plan = plan(&snapshot.graph, target, job.group.is_some())?;
        let capture =
            ExportCapture::new(&snapshot, job.revision, &plan).map_err(|e| e.to_string())?;
        let root = self
            .projects
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.join("assets"))
            .or_else(|| self.library.cache_root())
            .ok_or_else(|| labels::text("library-no-folder"))?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let destination = root.join(format!("flatten-{}-{stamp}", std::process::id()));
        let id = exports.start(
            Effect::Export {
                plan,
                capture: Box::new(capture),
            },
            ExportOptions {
                destination: destination.clone(),
                ..Default::default()
            },
        )?;
        Ok((id, destination))
    }

    pub(crate) fn poll_flatten(&mut self, exports: &mut ExportJobs) {
        if let Some(job) = self.library.flatten.pending.take() {
            if job.revision != self.session.document_revision()
                || job.slot != self.slot_revision
                || job.document != self.projects.document_id
            {
                return;
            }
            match self.start_flatten(&job, exports) {
                Ok((id, folder)) => {
                    self.library.flatten.export_id = Some(id);
                    self.library.flatten.running = Some((job, id, folder));
                }
                Err(error) => self.messages.command = error,
            }
        }
        let Some((_, id, _)) = &self.library.flatten.running else {
            return;
        };
        let Some(status) = exports.status().filter(|s| s.job_id == *id && s.terminal()) else {
            return;
        };
        let (job, _, folder) = self.library.flatten.running.take().unwrap();
        if status.stage != texelith_gpu::ExportStage::Completed {
            self.messages.command = status
                .error
                .unwrap_or_else(|| labels::text("library-bake-cancelled"));
            return;
        }
        let mut install = Install {
            token: ImportToken(0),
            group: job.group,
            revision: job.revision,
            folder,
        };
        if job.revision != self.session.document_revision()
            || job.slot != self.slot_revision
            || job.document != self.projects.document_id
            || self.batch.interactive_import.is_some()
        {
            self.messages.command = labels::text("flatten-changed");
            return;
        }
        let mut maps = super::bake::baked_files(&install.folder);
        maps.height = Some(install.folder.join("height.exr"));
        maps.coverage = job.group.map(|_| install.folder.join("coverage.png"));
        maps.provenance = Some(Box::new(SurfaceProvenance {
            path: String::new(),
            relative_path: None,
            digest: [0; 32],
            flattened_from: Some(job.name),
        }));
        self.request_material_set(maps);
        if let Some(token) = self.batch.interactive_import {
            install.token = token;
            self.library.flatten.import = Some(install);
        }
    }
}
