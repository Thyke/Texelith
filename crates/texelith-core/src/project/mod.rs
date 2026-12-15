use crate::{
    Camera, CoreError, Displacement, ExportPlan, Graph, GraphDto, InputInterpretation, Light,
    MapKind, MapView, MaterialGraphDto, Pom, PreviewMesh, PreviewSetup, Tiles, ViewMode, ViewState,
    WorkspaceMode, validate_export_for_graph,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod wire;

pub type AssetId = u64;
pub type AssetIntent = InputInterpretation;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetRef {
    pub id: AssetId,
    pub relative_path: String,
    pub decoded_hash: [u8; 32],
    pub interpretation: AssetIntent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "wire::SavedView")]
pub struct SavedView {
    pub workspace: WorkspaceMode,
    pub mode: ViewMode,
    pub mesh: PreviewMesh,
    pub light: Light,
    pub tiles: Tiles,
    pub pom: Pom,
    #[serde(skip_serializing_if = "Displacement::is_default")]
    pub displacement: Displacement,
    #[serde(skip_serializing_if = "PreviewSetup::is_default")]
    pub setup: PreviewSetup,
    pub camera: Camera,
    pub maps: BTreeMap<MapKind, MapView>,
    pub split_fraction: f32,
}

impl From<ViewState> for SavedView {
    fn from(v: ViewState) -> Self {
        Self {
            workspace: v.workspace,
            mode: v.mode,
            mesh: v.mesh,
            light: v.light,
            tiles: v.tiles,
            pom: v.pom,
            displacement: v.displacement,
            setup: v.setup,
            camera: v.camera,
            maps: v.maps,
            split_fraction: v.split_fraction,
        }
    }
}
impl From<SavedView> for ViewState {
    fn from(v: SavedView) -> Self {
        Self {
            workspace: v.workspace,
            mode: v.mode,
            mesh: v.mesh,
            light: v.light,
            tiles: v.tiles,
            pom: v.pom,
            displacement: v.displacement,
            setup: v.setup,
            camera: v.camera,
            maps: v.maps,
            split_fraction: v.split_fraction,
            selected_layer: None,
            capture_a: None,
            capture_b: None,
        }
    }
}

/// The project schema `validate_project` writes.
pub const PROJECT_SCHEMA_VERSION: u32 = 2;

/// The document slot that owns a project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocumentKind {
    #[default]
    Material,
    Mix,
}

/// Schema 2 stores the document kind, the base material in `graph` and the layer stack
/// in `layers`. Schema 1 stored the compiled graph and is migrated on validation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "wire::Project")]
pub struct ProjectFile {
    pub format: String,
    pub schema_version: u32,
    pub kind: DocumentKind,
    pub graph: MaterialGraphDto,
    #[serde(default, skip_serializing_if = "default_layers")]
    pub layers: crate::LayerDoc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<crate::ModelBinding>,
    pub assets: Vec<AssetRef>,
    pub export: ExportPlan,
    pub view: SavedView,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedProject {
    pub(crate) dto: ProjectFile,
    pub(crate) graph: Graph,
}
fn default_layers(layers: &crate::LayerDoc) -> bool {
    layers.is_empty() && layers.intent == crate::MaterialIntent::Tileable
}
impl ValidatedProject {
    /// The canonical schema-2 document.
    pub fn document(&self) -> &ProjectFile {
        &self.dto
    }
    /// The compiled evaluation graph.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }
    pub fn into_document(self) -> ProjectFile {
        self.dto
    }
    pub(crate) fn material(&self) -> crate::MaterialDocument {
        crate::MaterialDocument {
            base: self.dto.graph.clone(),
            layers: self.dto.layers.clone(),
            model: self.dto.model.clone(),
        }
    }
}

/// Schema 1 is decompiled once into the base material and layer document.
pub fn migrate_project(mut dto: ProjectFile) -> Result<ProjectFile, CoreError> {
    match dto.schema_version {
        1 => {
            if !default_layers(&dto.layers) || dto.model.is_some() {
                return Err(CoreError::InvalidMaterial(
                    "schema-1 projects have no layer document",
                ));
            }
            dto.graph.validate()?;
            (dto.graph, dto.layers) = crate::decompile(&dto.graph)?;
            dto.schema_version = PROJECT_SCHEMA_VERSION;
            Ok(dto)
        }
        PROJECT_SCHEMA_VERSION => Ok(dto),
        version => Err(CoreError::UnknownSchema(version)),
    }
}
pub fn adapt_diagnostic_graph(dto: GraphDto) -> Result<MaterialGraphDto, CoreError> {
    MaterialGraphDto::try_from(dto)
}

fn valid_component(part: &str) -> bool {
    if part == ".." {
        return true;
    }
    let base = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    let port = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    !part.is_empty()
        && part != "."
        && !part.ends_with(['.', ' '])
        && !part.chars().any(|c| "<>\"|?*".contains(c))
        && !matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
        )
        && !port.is_some_and(|n| {
            matches!(
                n,
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{00b9}"
                    | "\u{00b2}"
                    | "\u{00b3}"
            )
        })
}

pub(crate) fn valid_relative_path(path: &str) -> bool {
    valid_path(path)
}

fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && !path.chars().any(char::is_control)
        && path.split('/').all(valid_component)
}

pub fn validate_project(dto: ProjectFile) -> Result<ValidatedProject, CoreError> {
    let mut dto = migrate_project(dto)?;
    if dto.format != "texelith.project" {
        return Err(CoreError::InvalidMaterial("invalid project format"));
    }
    if dto.assets.len() > 64 {
        return Err(CoreError::InvalidMaterial("too many project assets"));
    }
    let mut ids = BTreeSet::new();
    for asset in &dto.assets {
        if !ids.insert(asset.id) || !valid_path(&asset.relative_path) {
            return Err(CoreError::InvalidMaterial("invalid project asset"));
        }
    }
    if let Some(model) = &dto.model {
        model.validate()?;
        dto.layers.intent = crate::MaterialIntent::UvTexture;
        if dto.kind != DocumentKind::Mix {
            return Err(CoreError::InvalidMaterial(
                "a model binding requires a Mix project",
            ));
        }
        dto.view.mesh = PreviewMesh::Custom(crate::OpaqueLocator(model.mesh.relative_path.clone()));
        dto.view.tiles = crate::Tiles::default();
        dto.view.pom = crate::Pom::default();
    }
    let intent = std::mem::take(&mut dto.layers.intent);
    let authored = Graph::try_from(crate::compile(&dto.graph, &dto.layers)?)?;
    // The stored document must be what the compiled graph decompiles to, up to
    // the normalization every graph receives (reduced decal rotations and
    // Detail-derived mask settings).
    let (base, mut layers) = crate::decompile(authored.material.as_ref().expect("material"))?;
    // Colour tags exist only in the document. Restore them before comparing the graph-derived fields.
    let tags: BTreeMap<_, _> = dto
        .layers
        .walk()
        .filter_map(|l| Some((l.id, l.tag?)))
        .collect();
    layers.visit_mut(|layer| layer.tag = tags.get(&layer.id).copied());
    let mut stored = std::mem::take(&mut dto.layers);
    // Provenance of baked sets is host metadata the graph does not carry.
    let provenance = stored.take_provenance();
    if !provenance.iter().all(|(_, p)| p.is_valid()) {
        return Err(CoreError::InvalidMaterial("invalid surface provenance"));
    }
    stored.layers.iter_mut().for_each(crate::Layer::normalize);
    dto.graph.graph.sort_by_key(|node| node.id);
    if stored != layers || dto.graph != base {
        return Err(CoreError::InvalidMaterial("invalid project layer document"));
    }
    (dto.graph, dto.layers) = (base, layers);
    dto.layers.restore_provenance(provenance);
    dto.layers.intent = intent;
    if intent == crate::MaterialIntent::UvTexture && dto.export.size != crate::SizePolicy::Keep {
        return Err(CoreError::InvalidMaterial(
            "UV textures export at source size",
        ));
    }
    let graph = Graph::try_from(crate::document::compile_for_evaluation(
        &dto.graph,
        &dto.layers,
        dto.model.as_ref().map(crate::ModelBinding::map_key),
    )?)?;
    if let Some(model) = &dto.model {
        for &output in graph.material_outputs().expect("material").values() {
            if graph.material_output_extent(output)? != model.extent {
                return Err(CoreError::InvalidMaterial(
                    "model extent differs from the material graph",
                ));
            }
        }
    }
    for node in graph.material_nodes() {
        let source = match &node.params {
            crate::MaterialNodeParams::LegacySource(source)
            | crate::MaterialNodeParams::ColorSource(source)
            | crate::MaterialNodeParams::BalancedColorSource { source, .. }
            | crate::MaterialNodeParams::HeightSource(source)
            | crate::MaterialNodeParams::ScalarSource { source, .. }
            | crate::MaterialNodeParams::NormalSource { source, .. } => source,
            _ => continue,
        };
        if !dto.assets.iter().any(|asset| {
            asset.decoded_hash == source.content_hash
                && asset.interpretation == source.interpretation
        }) {
            return Err(CoreError::InvalidMaterial("missing matching source asset"));
        }
    }
    dto.assets.sort_by_key(|asset| asset.id);
    validate_export_for_graph(&dto.export, &graph)?;
    let v = &dto.view;
    if !v.light.intensity.is_finite()
        || v.light.intensity < 0.0
        || !v.light.direction.iter().all(|x| x.is_finite())
        || v.light.direction.iter().all(|x| *x == 0.0)
        || !(1..=3).contains(&v.tiles.count)
        || !v.pom.scale.is_finite()
        || v.pom.scale < 0.0
        || !v.displacement.is_valid()
        || !v.setup.is_valid()
        || !v.camera.yaw.is_finite()
        || !v.camera.pitch.is_finite()
        || !v.camera.distance.is_finite()
        || v.camera.distance <= 0.0
        || !v.camera.target.iter().all(|x| x.is_finite())
        || !v.split_fraction.is_finite()
        || !(0.0..=1.0).contains(&v.split_fraction)
    {
        return Err(CoreError::InvalidMaterial("invalid saved view"));
    }
    if let PreviewMesh::Custom(locator) = &v.mesh
        && !valid_path(&locator.0)
    {
        return Err(CoreError::InvalidMaterial("invalid mesh reference"));
    }
    if let Some(locator) = &v.light.environment
        && !valid_path(&locator.0)
    {
        return Err(CoreError::InvalidMaterial("invalid environment reference"));
    }
    Ok(ValidatedProject { dto, graph })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectOpenToken(pub u64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_view_keeps_the_mix_workspace_and_older_names_still_load() {
        let view = ViewState {
            workspace: WorkspaceMode::Mix,
            ..ViewState::default()
        };
        let saved = serde_json::to_value(SavedView::from(view)).unwrap();
        assert_eq!(saved["workspace"], "Mix");
        let reopened: SavedView = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(ViewState::from(reopened).workspace, WorkspaceMode::Mix);

        for (name, mode) in [
            ("Generate", WorkspaceMode::Generate),
            ("Tile", WorkspaceMode::Tile),
            ("Paint", WorkspaceMode::Paint),
            ("Export", WorkspaceMode::Export),
        ] {
            let mut older = saved.clone();
            older["workspace"] = name.into();
            let view: SavedView = serde_json::from_value(older).unwrap();
            assert_eq!(view.workspace, mode);
        }
        // A project written before workspaces existed has no field at all.
        let mut oldest = saved;
        oldest.as_object_mut().unwrap().remove("workspace");
        let view: SavedView = serde_json::from_value(oldest).unwrap();
        assert_eq!(view.workspace, WorkspaceMode::Generate);
    }

    #[test]
    fn project_kind_is_written_and_legacy_kind_is_inferred_once() {
        let mut old: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/f3/generated.v2.texelith.json"
        ))
        .unwrap();
        old["view"]["workspace"] = "Paint".into();
        let material: ProjectFile = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(material.kind, DocumentKind::Material);
        assert_eq!(material.view.workspace, WorkspaceMode::Paint);
        assert_eq!(serde_json::to_value(material).unwrap()["kind"], "Material");

        old["view"]["mix_document"] = true.into();
        let mix: ProjectFile = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(mix.kind, DocumentKind::Mix);
        assert_eq!(mix.view.workspace, WorkspaceMode::Mix);
        let saved = serde_json::to_value(mix).unwrap();
        assert_eq!(saved["kind"], "Mix");
        assert!(saved["view"].get("mix_document").is_none());

        old["kind"] = "Material".into();
        let explicit: ProjectFile = serde_json::from_value(old).unwrap();
        assert_eq!(explicit.kind, DocumentKind::Material);
        assert_eq!(explicit.view.workspace, WorkspaceMode::Paint);
    }

    #[test]
    fn preview_setup_round_trips_and_older_views_load_the_default_look() {
        let view = ViewState {
            mesh: PreviewMesh::Plane,
            setup: PreviewSetup {
                plane_size: 4.0,
                double_sided: true,
            },
            ..ViewState::default()
        };
        assert_eq!(view.plane_scale(), 2.0);
        let saved = serde_json::to_value(SavedView::from(view.clone())).unwrap();
        assert_eq!(saved["setup"]["plane_size"], 4.0);
        assert_eq!(saved["setup"]["double_sided"], true);
        let reopened: SavedView = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(ViewState::from(reopened).setup, view.setup);

        // Projects saved before the setup existed have no field and keep
        // today's 2 m single-sided plane; the default is not written back.
        let mut older = saved;
        older.as_object_mut().unwrap().remove("setup");
        let older: SavedView = serde_json::from_value(older).unwrap();
        assert_eq!(older.setup, PreviewSetup::default());
        assert_eq!(ViewState::from(older.clone()).plane_scale(), 1.0);
        assert!(serde_json::to_value(older).unwrap().get("setup").is_none());

        // Other shapes keep their size whatever the plane size.
        let sphere = ViewState {
            mesh: PreviewMesh::Sphere,
            ..view
        };
        assert_eq!(sphere.plane_scale(), 1.0);
        for size in [0.25, 10.5, f32::NAN] {
            assert!(
                !PreviewSetup {
                    plane_size: size,
                    double_sided: false
                }
                .is_valid()
            );
        }
    }
}
