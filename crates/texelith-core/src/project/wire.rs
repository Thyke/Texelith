//! Strict project decoding adapters for shared runtime types. Keep project schema
//! checks local rather than changing the command wire format of earlier tasks.
use crate::*;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedView {
    #[serde(default, rename = "mix_document")]
    legacy_mix: bool,
    #[serde(default)]
    workspace: WorkspaceMode,
    mode: ViewMode,
    mesh: PreviewMesh,
    #[serde(deserialize_with = "Light::deserialize")]
    light: crate::Light,
    #[serde(deserialize_with = "Tiles::deserialize")]
    tiles: crate::Tiles,
    #[serde(deserialize_with = "Pom::deserialize")]
    pom: crate::Pom,
    #[serde(default)]
    displacement: Displacement,
    #[serde(default)]
    setup: PreviewSetup,
    #[serde(deserialize_with = "Camera::deserialize")]
    camera: crate::Camera,
    #[serde(deserialize_with = "maps")]
    maps: BTreeMap<MapKind, crate::MapView>,
    split_fraction: f32,
}

impl From<SavedView> for super::SavedView {
    fn from(view: SavedView) -> Self {
        Self {
            workspace: view.workspace,
            mode: view.mode,
            mesh: view.mesh,
            light: view.light,
            tiles: view.tiles,
            pom: view.pom,
            displacement: view.displacement,
            setup: view.setup,
            camera: view.camera,
            maps: view.maps,
            split_fraction: view.split_fraction,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Project {
    format: String,
    schema_version: u32,
    #[serde(default, deserialize_with = "document_kind")]
    kind: Option<DocumentKind>,
    graph: MaterialGraphDto,
    #[serde(default)]
    layers: LayerDoc,
    #[serde(default)]
    model: Option<ModelBinding>,
    assets: Vec<AssetRef>,
    #[serde(deserialize_with = "ExportPlan::deserialize")]
    export: crate::ExportPlan,
    view: SavedView,
}

fn document_kind<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DocumentKind>, D::Error> {
    DocumentKind::deserialize(d).map(Some)
}

impl From<Project> for ProjectFile {
    fn from(project: Project) -> Self {
        let kind = project.kind.unwrap_or_else(|| {
            if project.model.is_some()
                || project.view.legacy_mix
                || project.view.workspace == WorkspaceMode::Mix
                || project
                    .graph
                    .graph
                    .iter()
                    .any(|node| matches!(node.params, MaterialNodeParams::SolidSource { .. }))
            {
                DocumentKind::Mix
            } else {
                DocumentKind::Material
            }
        });
        let mut view = super::SavedView::from(project.view);
        match kind {
            DocumentKind::Mix if view.workspace != WorkspaceMode::Export => {
                view.workspace = WorkspaceMode::Mix;
            }
            DocumentKind::Material if view.workspace == WorkspaceMode::Mix => {
                view.workspace = WorkspaceMode::Generate;
            }
            _ => {}
        }
        Self {
            format: project.format,
            schema_version: project.schema_version,
            kind,
            graph: project.graph,
            layers: project.layers,
            model: project.model,
            assets: project.assets,
            export: project.export,
            view,
        }
    }
}

#[derive(Deserialize)]
#[serde(remote = "crate::Camera", deny_unknown_fields)]
pub(super) struct Camera {
    yaw: f32,
    pitch: f32,
    distance: f32,
    target: [f32; 3],
}
#[derive(Deserialize)]
#[serde(remote = "crate::Light", deny_unknown_fields)]
pub(super) struct Light {
    direction: [f32; 3],
    intensity: f32,
    environment: Option<OpaqueLocator>,
}
#[derive(Deserialize)]
#[serde(remote = "crate::Tiles", deny_unknown_fields)]
pub(super) struct Tiles {
    count: u32,
    seed: u32,
    random_rotation: bool,
}
#[derive(Deserialize)]
#[serde(remote = "crate::Pom", deny_unknown_fields)]
pub(super) struct Pom {
    enabled: bool,
    scale: f32,
}
#[derive(Deserialize)]
#[serde(remote = "crate::MapView", deny_unknown_fields)]
struct MapView {
    visible: bool,
    locked: bool,
}
#[derive(Deserialize)]
struct MapEntry(#[serde(deserialize_with = "MapView::deserialize")] crate::MapView);

pub(super) fn maps<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<MapKind, crate::MapView>, D::Error> {
    Ok(BTreeMap::<MapKind, MapEntry>::deserialize(d)?
        .into_iter()
        .map(|(k, v)| (k, v.0))
        .collect())
}

#[derive(Deserialize)]
#[serde(remote = "crate::SizePolicy", deny_unknown_fields)]
enum SizePolicy {
    Keep,
    Resize { width: u32, height: u32 },
    Pad { width: u32, height: u32 },
}
#[derive(Deserialize)]
#[serde(remote = "crate::ExportPlan", deny_unknown_fields)]
pub(super) struct ExportPlan {
    source_extent: Extent,
    #[serde(deserialize_with = "SizePolicy::deserialize")]
    size: crate::SizePolicy,
    naming: String,
    profile: EngineProfile,
    outputs: Vec<ExportOutput>,
    #[serde(default)]
    displacement: DisplacementSettings,
    padding: Boundary,
}
