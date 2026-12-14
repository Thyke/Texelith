//! `MaterialDocument`: a base material paired with its layer document.

use super::{
    Layer, LayerDoc, LayerId, MaskItemKind, MaskStack, MaterialIntent, ModelBinding, compile,
    decompile,
};
use crate::{CoreError, Graph, MaterialGraphDto, NodeId};
use serde::{Deserialize, Serialize};

/// A material graph as its base material and layer document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDocument {
    /// The layer-free material. Its `selected_output` is the document's
    /// selection and may name a layer or layer-owned node.
    pub base: MaterialGraphDto,
    pub layers: LayerDoc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelBinding>,
}

impl MaterialDocument {
    /// Whether the stored base source is only the empty-mix preview and channel fallback.
    pub fn has_mix_placeholder(&self) -> bool {
        compile::has_mix_placeholder(&self.base)
    }

    /// The bottom material, including materials inside groups, for a new-style mix.
    pub fn mix_base_layer(&self) -> Option<LayerId> {
        compile::mix_base_layer(&self.base, &self.layers)
    }

    pub fn compile(&self) -> Result<MaterialGraphDto, CoreError> {
        self.compile_layers(&self.layers)
    }

    pub(crate) fn compile_layers(&self, layers: &LayerDoc) -> Result<MaterialGraphDto, CoreError> {
        if let Some(model) = &self.model {
            model.validate()?;
            if layers.intent != MaterialIntent::UvTexture {
                return Err(CoreError::InvalidMaterial(
                    "model requires UV texture intent",
                ));
            }
        }
        compile::compile_for_evaluation(
            &self.base,
            layers,
            self.model.as_ref().map(ModelBinding::map_key),
        )
    }

    /// Active mesh mask items that will be skipped by a Material or Mix graph.
    pub fn inactive_mesh_masks(&self) -> impl Iterator<Item = (LayerId, u64)> + '_ {
        self.layers
            .walk()
            .filter(move |_| self.model.is_none())
            .flat_map(|layer| {
                layer
                    .mask
                    .iter()
                    .flat_map(MaskStack::evaluated)
                    .filter_map(move |item| match &item.kind {
                        MaskItemKind::Component { source, .. } if source.is_mesh_component() => {
                            Some((layer.id, item.id))
                        }
                        _ => None,
                    })
            })
    }

    /// The document of a live material graph; `None` for a legacy graph.
    pub fn from_graph(graph: &Graph) -> Option<Self> {
        let dto = graph.material.as_ref()?;
        let (base, layers) = decompile(dto).expect("live graphs are compiled documents");
        Some(Self {
            base,
            layers,
            model: None,
        })
    }

    /// The layer or base node that compiles to `id`.
    pub(crate) fn owner(&self, id: NodeId) -> Option<Owner> {
        for (index, layer) in self.layers.walk().enumerate() {
            if layer.id.node() == id {
                return Some(Owner::Layer(index));
            }
            if layer.owned_ids().contains(&id) {
                return Some(Owner::Private(index));
            }
        }
        self.base.node(id).map(|_| Owner::Base)
    }

    pub(crate) fn max_id(&self) -> u64 {
        self.base
            .graph
            .iter()
            .map(|node| node.id.0)
            .chain(self.layers.walk().map(Layer::max_id))
            .max()
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Base,
    Layer(usize),
    Private(usize),
}
