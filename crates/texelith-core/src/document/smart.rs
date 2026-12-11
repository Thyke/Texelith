use super::*;
use crate::{AssetRef, NormalConvention};
use std::collections::BTreeSet;

/// Manifest of a portable smart-material folder. Image identity includes its
/// interpretation, just as it does in a saved project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartMaterial {
    pub format: String,
    pub version: u32,
    pub name: String,
    pub group: Layer,
    pub assets: Vec<AssetRef>,
}

impl SmartMaterial {
    pub const FORMAT: &str = "texelith.smart-material";

    pub fn valid_name(name: &str) -> bool {
        !name.starts_with('.')
            && name.len() <= 180
            && !name.contains('/')
            && crate::project::valid_relative_path(name)
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if self.format != Self::FORMAT || self.version != 1 || !Self::valid_name(&self.name) {
            return Err(CoreError::InvalidMaterial(
                "invalid smart material manifest",
            ));
        }
        self.group.validate_group_assets(&self.assets)?;
        // Validate the editable document and its compiled graph even during a
        // library scan, where there is no destination stack yet.
        let graph = crate::demo_material_from_source(SourceDescriptor {
            content_hash: [0; 32],
            interpretation: crate::InputInterpretation::SrgbPhoto,
            extent: self.group.extent,
        })?;
        let doc = MaterialDocument::from_graph(&graph).expect("typed base");
        let mut group = super::prepare_group(self.group.clone(), &doc, &graph)?;
        // The external clipping base is supplied by the destination.
        group.clip_to_below = false;
        let layers = LayerDoc {
            layers: vec![group],
            ..Default::default()
        };
        let graph = Graph::try_from(compile(&doc.base, &layers)?)?;
        let (_, recovered) = decompile(graph.material.as_ref().expect("typed graph"))?;
        let mut normalized = layers;
        normalized.layers[0].normalize();
        normalized.visit_mut(|layer| layer.tag = None);
        if recovered != normalized {
            return Err(CoreError::InvalidMaterial(
                "invalid smart material layer document",
            ));
        }
        Ok(())
    }
}

impl Layer {
    /// Use the model's baked curvature for direct child masks in a smart group.
    pub fn use_mesh_curvature(&mut self) {
        if let LayerKind::Group { children } = &mut self.kind {
            for item in children
                .iter_mut()
                .filter_map(|layer| layer.mask.as_mut())
                .flat_map(|mask| &mut mask.items)
            {
                if let MaskItemKind::Component { source, .. } = &mut item.kind
                    && let MaskComponent::Curvature { mode, .. } = *source
                {
                    *source = MaskComponent::MeshCurvature { mode };
                    item.derived.clear();
                }
            }
        }
    }

    /// Detach every imported set in this subtree from its source project.
    pub fn detach_provenance(&mut self) {
        self.set_provenance(None);
        if let LayerKind::Group { children } = &mut self.kind {
            children.iter_mut().for_each(Self::detach_provenance);
        }
    }

    /// Replace references outside this package with an unbound package-local ID.
    /// The document being edited keeps its original references.
    pub fn detach_external_mask_targets(&mut self) -> bool {
        fn collect(layer: &Layer, ids: &mut BTreeSet<LayerId>) {
            ids.insert(layer.id);
            for child in layer.children() {
                collect(child, ids);
            }
        }
        fn detach(layer: &mut Layer, ids: &BTreeSet<LayerId>, unbound: LayerId) -> bool {
            let mut changed = false;
            for item in layer.mask.iter_mut().flat_map(|s| &mut s.items) {
                if let MaskItemKind::Component {
                    source: MaskComponent::Layer { layer: target, .. },
                    ..
                } = &mut item.kind
                    && !ids.contains(target)
                {
                    *target = unbound;
                    changed = true;
                }
            }
            if let LayerKind::Group { children } = &mut layer.kind {
                for child in children {
                    changed |= detach(child, ids, unbound);
                }
            }
            changed
        }
        let mut ids = BTreeSet::new();
        collect(self, &mut ids);
        let unbound = (0..)
            .map(LayerId)
            .find(|id| !ids.contains(id))
            .expect("bounded layer count");
        detach(self, &ids, unbound)
    }

    /// Image decoders needed for this subtree, including imported normal convention.
    pub fn smart_sources(&self) -> Vec<(&SourceDescriptor, NormalConvention)> {
        fn collect<'a>(layer: &'a Layer, out: &mut Vec<(&'a SourceDescriptor, NormalConvention)>) {
            let normal = match &layer.kind {
                LayerKind::Material {
                    source: SurfaceSource::Imported(maps),
                    ..
                } => maps.normal.as_ref(),
                _ => None,
            };
            for image in layer.images() {
                let convention = normal
                    .filter(|(n, _)| n.node == image.node)
                    .map_or(NormalConvention::OpenGl, |(_, c)| *c);
                out.push((&image.source, convention));
            }
            for child in layer.children() {
                collect(child, out);
            }
        }
        let mut sources = Vec::new();
        collect(self, &mut sources);
        sources
    }

    pub(crate) fn validate_group_assets(&self, assets: &[AssetRef]) -> Result<(), CoreError> {
        if !matches!(self.kind, LayerKind::Group { .. }) || assets.len() > 64 {
            return Err(CoreError::InvalidMaterial(
                "invalid smart material group or asset count",
            ));
        }
        let sources = self.smart_sources();
        let matches = |a: &AssetRef, s: &SourceDescriptor| {
            a.decoded_hash == s.content_hash && a.interpretation == s.interpretation
        };
        let mut ids = BTreeSet::new();
        for asset in assets {
            let mut references = sources.iter().filter(|(s, _)| matches(asset, s));
            let first = references.next();
            if !ids.insert(asset.id)
                || !asset.relative_path.starts_with("assets/")
                || asset.relative_path.split('/').any(|s| s == "..")
                || !crate::project::valid_relative_path(&asset.relative_path)
                || first.is_none()
                || references.any(|reference| Some(reference) != first)
            {
                return Err(CoreError::InvalidMaterial("invalid smart material asset"));
            }
        }
        if sources
            .iter()
            .any(|(s, _)| !assets.iter().any(|a| matches(a, s)))
        {
            return Err(CoreError::InvalidMaterial("missing smart material asset"));
        }
        Ok(())
    }
}
