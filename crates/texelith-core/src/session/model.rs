//! Model binding and material intent: the state that undo restores, and model import.

use super::Session;
use super::import::ImportPurpose;
use crate::{
    CommandError, CommandOutcome, CommandRequest, CoreError, EvaluationSnapshot, Graph,
    ImportToken, MaterialDocument, MaterialNodeParams, SourceDescriptor,
};

#[derive(Clone, Debug)]
pub(super) struct ModelState {
    pub(super) binding: Option<crate::ModelBinding>,
    pub(super) intent: crate::MaterialIntent,
    pub(super) preview: crate::PreviewMesh,
    pub(super) export_size: Option<crate::SizePolicy>,
    pub(super) tiles: crate::Tiles,
    pub(super) pom: crate::Pom,
}

impl ModelState {
    pub(super) fn byte_count(&self) -> usize {
        let preview = match &self.preview {
            crate::PreviewMesh::Custom(path) => path.0.capacity(),
            _ => 0,
        };
        let assets = self.binding.as_ref().map_or(0, |binding| {
            binding.mesh.relative_path.capacity()
                + [
                    &binding.mesh_maps.normal,
                    &binding.mesh_maps.curvature,
                    &binding.mesh_maps.ao,
                    &binding.mesh_maps.id,
                ]
                .iter()
                .map(|origin| match origin {
                    crate::MeshMapOrigin::Imported(asset) => asset.relative_path.capacity(),
                    crate::MeshMapOrigin::Baked => 0,
                })
                .sum::<usize>()
        });
        size_of::<Self>() + preview + assets
    }
}

impl Session {
    pub fn material_intent(&self) -> crate::MaterialIntent {
        self.material
            .as_ref()
            .map(|doc| doc.layers.intent)
            .unwrap_or_default()
    }

    pub fn model_binding(&self) -> Option<&crate::ModelBinding> {
        self.material.as_ref()?.model.as_ref()
    }

    /// Complete a pending `NewModel` after the frontend decodes and validates the mesh.
    pub fn complete_model_import(
        &mut self,
        locator: crate::OpaqueLocator,
        extent: crate::Extent,
        mesh: crate::MeshAssetRef,
    ) -> Result<CommandOutcome, CommandError> {
        if self.pending_model.as_ref() != Some(&(locator, extent)) {
            return Err(CoreError::InvalidMaterial("stale model import").into());
        }
        if let Some(current) = self.model_binding() {
            let mut replacement = current.clone();
            if replacement.mesh.content_hash != mesh.content_hash {
                // The previous images were authored for a different UV layout.
                replacement.mesh_maps.normal = Default::default();
                replacement.mesh_maps.curvature = Default::default();
                replacement.mesh_maps.ao = Default::default();
                replacement.mesh_maps.id = Default::default();
            }
            let preview =
                crate::PreviewMesh::Custom(crate::OpaqueLocator(mesh.relative_path.clone()));
            replacement.mesh = mesh;
            self.dispatch(CommandRequest::SetModelBinding {
                binding: Box::new(replacement),
            })?;
            self.pending_model = None;
            self.view.mesh = preview;
            self.view.mode = crate::ViewMode::ThreeD;
            self.view.workspace = crate::WorkspaceMode::Mix;
            return Ok(self.outcome(Vec::new(), true));
        }
        let extent = if self.material.is_some() {
            let graph = &self.require_document()?.graph;
            let output = graph
                .material_outputs()
                .and_then(|outputs| outputs.values().next().copied())
                .ok_or(CommandError::NoDocument)?;
            graph.material_output_extent(output)?
        } else {
            extent
        };
        let model = crate::ModelBinding {
            mesh,
            texture_set: 0,
            extent,
            mesh_maps: Default::default(),
        };
        model.validate()?;
        let preview =
            crate::PreviewMesh::Custom(crate::OpaqueLocator(model.mesh.relative_path.clone()));
        if self.material.is_some() {
            self.dispatch(CommandRequest::SetModelBinding {
                binding: Box::new(model),
            })?;
            self.pending_model = None;
            self.view.mesh = preview;
            self.view.mode = crate::ViewMode::ThreeD;
            self.view.workspace = crate::WorkspaceMode::Mix;
            return Ok(self.outcome(Vec::new(), true));
        }

        let base = crate::material::material_from_solid(
            crate::SolidValues {
                albedo: [0.80, 0.80, 0.78],
                roughness: 0.60,
                metallic: 0.0,
                height: 0.5,
            },
            extent,
        )?;
        let mut doc = MaterialDocument::from_graph(&base).expect("solid material document");
        doc.layers.intent = crate::MaterialIntent::UvTexture;
        doc.model = Some(model);
        let outcome =
            self.install_import(Graph::try_from(doc.compile()?)?, crate::WorkspaceMode::Mix)?;
        self.material = Some(doc);
        self.view.mesh = preview;
        self.view.mode = crate::ViewMode::ThreeD;
        Ok(outcome)
    }

    /// Complete the pending photo-material import with its convention and texture intent.
    pub fn complete_material_import_with_intent(
        &mut self,
        token: ImportToken,
        source: SourceDescriptor,
        convention: crate::NormalConvention,
        intent: crate::MaterialIntent,
    ) -> Result<CommandOutcome, CommandError> {
        self.match_import(token, ImportPurpose::Document)?;
        let mut dto = crate::MaterialGraphDto::from(crate::demo_material_from_source(source)?);
        for node in &mut dto.graph {
            if let MaterialNodeParams::NormalSource {
                convention: value, ..
            } = &mut node.params
            {
                *value = convention;
            }
        }
        let workspace = if self.view.workspace == crate::WorkspaceMode::Mix {
            crate::WorkspaceMode::Mix
        } else {
            crate::WorkspaceMode::Generate
        };
        let mut doc = MaterialDocument {
            base: dto,
            layers: Default::default(),
            model: None,
        };
        doc.layers.intent = intent;
        let outcome = self.install_import(Graph::try_from(doc.compile()?)?, workspace)?;
        self.material = Some(doc);
        Ok(outcome)
    }

    /// Change texture intent while keeping the selected map and export recipe
    /// attached to the corresponding outputs of the new graph.
    pub(super) fn install_material_intent(
        &mut self,
        mut doc: MaterialDocument,
        restored_size: Option<crate::SizePolicy>,
    ) -> Result<(), CommandError> {
        let current = self
            .require_document()?
            .graph
            .material
            .as_ref()
            .ok_or(CommandError::NoDocument)?;
        let mut dto = doc.compile()?;
        let selected_map = current.selected_output.port.map_kind();
        if current.outputs.get(&selected_map) == Some(&current.selected_output) {
            dto.selected_output = dto.outputs[&selected_map];
            doc.base.selected_output = dto.selected_output;
        }
        let uv = doc.layers.intent == crate::MaterialIntent::UvTexture;
        let mut settings = self.export_settings.clone();
        if let Some(plan) = &mut settings {
            crate::document::rebind_export(plan, &current.outputs, &dto)?;
            if uv {
                plan.size = crate::SizePolicy::Keep;
            } else if let Some(size) = restored_size {
                plan.size = size;
            }
        }
        let graph = Graph::try_from(dto)?;
        if let Some(plan) = &settings {
            crate::validate_export_for_graph(plan, &graph)?;
        }
        let generation = self.next_generation()?;
        self.document = Some(EvaluationSnapshot { generation, graph });
        self.material = Some(doc);
        self.export_settings = settings;
        if uv {
            self.view.tiles = Default::default();
            self.view.pom = Default::default();
        }
        Ok(())
    }
}
