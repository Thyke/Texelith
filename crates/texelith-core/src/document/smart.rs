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
        };
        let graph = Graph::try_from(compile(&doc.base, &layers)?)?;
        let (_, recovered) = decompile(graph.material.as_ref().expect("typed graph"))?;
        let mut normalized = layers;
        normalized.layers[0].normalize();
        if recovered != normalized {
            return Err(CoreError::InvalidMaterial(
                "invalid smart material layer document",
            ));
        }
        Ok(())
    }
}

impl Layer {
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
