//! The layer document: its ID and intent types and the layer stack operations.

use super::{Layer, LayerKind, MaskStack};
use crate::{CoreError, NodeId, SourceDescriptor};
use serde::{Deserialize, Serialize};

/// The ID of a layer, equal to the ID of its compiled layer node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LayerId(pub u64);

impl LayerId {
    pub const fn node(self) -> NodeId {
        NodeId(self.0)
    }
}

/// Controls whether compilation can reposition a photo to generate a repeat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterialIntent {
    #[default]
    Tileable,
    UvTexture,
}

impl MaterialIntent {
    fn is_tileable(&self) -> bool {
        *self == Self::Tileable
    }
}

/// The authored material intent and layer stack, bottom to top.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDoc {
    #[serde(default, skip_serializing_if = "MaterialIntent::is_tileable")]
    pub intent: MaterialIntent,
    pub layers: Vec<Layer>,
}

impl LayerDoc {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.walk().find(|layer| layer.id == id)
    }

    /// Visit each group before its children and siblings in bottom-to-top order.
    pub fn walk(&self) -> impl Iterator<Item = &Layer> {
        let mut levels = vec![self.layers.iter()];
        std::iter::from_fn(move || {
            loop {
                match levels.last_mut()?.next() {
                    Some(layer) => {
                        if !layer.children().is_empty() {
                            levels.push(layer.children().iter());
                        }
                        return Some(layer);
                    }
                    None => {
                        levels.pop();
                    }
                }
            }
        })
    }

    /// Edit each layer in the order returned by [`Self::walk`].
    pub fn visit_mut(&mut self, mut visit: impl FnMut(&mut Layer)) {
        fn level(layers: &mut [Layer], visit: &mut impl FnMut(&mut Layer)) {
            for layer in layers {
                visit(layer);
                if let LayerKind::Group { children } = &mut layer.kind {
                    level(children, visit);
                }
            }
        }
        level(&mut self.layers, &mut visit);
    }

    pub(crate) fn validate_stack(&self) -> Result<(), CoreError> {
        fn level(layers: &[Layer], depth: usize) -> Result<(), CoreError> {
            for (index, layer) in layers.iter().enumerate() {
                if !matches!(layer.kind, LayerKind::Material { .. })
                    && !layer.placement.is_identity()
                {
                    return Err(CoreError::InvalidMaterial(
                        "placement requires a material layer",
                    ));
                }
                if !matches!(layer.kind, LayerKind::Material { .. })
                    && !layer.channels.is_identity()
                {
                    return Err(CoreError::InvalidMaterial(
                        "channel controls require a material layer",
                    ));
                }
                if index == 0 && layer.clip_to_below {
                    return Err(CoreError::InvalidMaterial(
                        "clipped layer requires a base in its stack",
                    ));
                }
                if let LayerKind::Group { children } = &layer.kind {
                    if depth >= 3 {
                        return Err(CoreError::InvalidMaterial(
                            "groups may nest three levels deep",
                        ));
                    }
                    level(children, depth + 1)?;
                }
            }
            Ok(())
        }
        level(&self.layers, 0)
    }

    pub fn position(&self, id: LayerId) -> Option<usize> {
        self.walk().position(|layer| layer.id == id)
    }

    /// Only earlier layers outside the consumer's ancestry have a finished output.
    pub fn mask_targets(&self, consumer: LayerId) -> impl Iterator<Item = &Layer> {
        let exists = self.layer(consumer).is_some();
        self.walk()
            .take_while(move |layer| exists && layer.id != consumer)
            .filter(move |layer| !layer.contains_layer(consumer))
    }

    pub fn valid_mask_target(&self, consumer: LayerId, target: LayerId) -> bool {
        self.mask_targets(consumer).any(|layer| layer.id == target)
    }

    /// First surviving layer whose mask would lose a target during flatten.
    pub fn flatten_dependant(&self, group: LayerId) -> Option<&Layer> {
        let group = self.layer(group)?;
        self.walk()
            .filter(|l| !group.contains_layer(l.id))
            .find(|l| {
                l.mask
                    .iter()
                    .flat_map(|s| &s.items)
                    .filter_map(|i| i.kind.layer_target())
                    .any(|target| target != group.id && group.contains_layer(target))
            })
    }

    pub(crate) fn at(&self, index: usize) -> &Layer {
        self.walk().nth(index).expect("known layer position")
    }

    pub(crate) fn level_mut(
        &mut self,
        parent: Option<NodeId>,
    ) -> Result<&mut Vec<Layer>, CoreError> {
        match parent {
            None => Ok(&mut self.layers),
            Some(id) => match &mut self
                .layer_mut(LayerId(id.0))
                .ok_or(CoreError::MissingNode(id))?
                .kind
            {
                LayerKind::Group { children } => Ok(children),
                _ => Err(CoreError::InvalidMaterial("target parent must be a group")),
            },
        }
    }

    pub(crate) fn location(&self, id: NodeId) -> Result<(Option<NodeId>, usize), CoreError> {
        fn find(
            layers: &[Layer],
            parent: Option<NodeId>,
            id: NodeId,
        ) -> Option<(Option<NodeId>, usize)> {
            for (i, layer) in layers.iter().enumerate() {
                if layer.id.node() == id {
                    return Some((parent, i));
                }
                if let Some(found) = find(layer.children(), Some(layer.id.node()), id) {
                    return Some(found);
                }
            }
            None
        }
        find(&self.layers, None, id).ok_or(CoreError::MissingNode(id))
    }

    pub(crate) fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        fn find(layers: &mut [Layer], id: LayerId) -> Option<&mut Layer> {
            for layer in layers {
                if layer.id == id {
                    return Some(layer);
                }
                if let LayerKind::Group { children } = &mut layer.kind
                    && let Some(found) = find(children, id)
                {
                    return Some(found);
                }
            }
            None
        }
        find(&mut self.layers, id)
    }

    pub(crate) fn at_mut(&mut self, index: usize) -> &mut Layer {
        let id = self.at(index).id;
        self.layer_mut(id).expect("known layer position")
    }

    /// Layer IDs in document order. Each group precedes its bottom-to-top children.
    pub fn ids(&self) -> Vec<NodeId> {
        self.walk().map(|layer| layer.id.node()).collect()
    }

    /// All linked decal, surface and mask images. The base material's sources are
    /// nodes of the base graph.
    pub fn sources_mut(&mut self) -> impl Iterator<Item = &mut SourceDescriptor> {
        fn collect<'a>(layers: &'a mut [Layer], sources: &mut Vec<&'a mut SourceDescriptor>) {
            for layer in layers {
                sources.extend(
                    layer
                        .mask
                        .iter_mut()
                        .flat_map(MaskStack::images_mut)
                        .map(|image| &mut image.source),
                );
                match &mut layer.kind {
                    LayerKind::Group { children } => collect(children, sources),
                    kind => sources
                        .extend(Layer::surface_images_mut(kind).map(|image| &mut image.source)),
                }
            }
        }
        let mut sources = Vec::new();
        collect(&mut self.layers, &mut sources);
        sources.into_iter()
    }

    pub(crate) fn node_count(&self) -> usize {
        self.walk().map(Layer::node_count).sum()
    }
}
