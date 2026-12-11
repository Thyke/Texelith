use super::{HeightBlend, ImageSource, Layer, LayerKind, PhotoGenerator};
use crate::{NormalConvention, OutputPort};
use serde::{Deserialize, Deserializer, Serialize};

/// The same map slots identify files at the host boundary and images in a layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceMaps<T> {
    pub albedo: Option<T>,
    pub normal: Option<(T, NormalConvention)>,
    pub height: Option<T>,
    pub roughness: Option<T>,
    pub metallic: Option<T>,
    pub ao: Option<T>,
    /// Original group coverage, exposed independently of the surface blend.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<T>,
    /// Linear opacity, or the alpha of a photo shared with albedo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<T>,
    /// Normalized sheet rectangle in top-left image coordinates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<[f32; 4]>,
    /// The saved project these maps were baked from. Host metadata only: it
    /// never reaches the compiled graph, so it has no evaluation effect.
    /// Boxed so command values carrying a set stay small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Box<SurfaceProvenance>>,
}

impl<T> Default for SurfaceMaps<T> {
    fn default() -> Self {
        Self {
            albedo: None,
            normal: None,
            height: None,
            roughness: None,
            metallic: None,
            ao: None,
            coverage: None,
            opacity: None,
            region: None,
            provenance: None,
        }
    }
}

/// Where a baked imported set came from: a saved Texelith project, located
/// like a project asset, and the digest of its content when it was baked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceProvenance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flattened_from: Option<String>,
    /// The source project file as last resolved on this machine.
    pub path: String,
    /// The source project relative to the saving project's folder, with `/`
    /// separators; written on save, preferred on open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<String>,
    /// [`SurfaceProvenance::digest`] of the project file and its assets.
    pub digest: [u8; 32],
}

impl SurfaceProvenance {
    /// One digest over ordered byte chunks (the project file, then each asset).
    /// Each chunk is length-prefixed, so moving bytes between chunks changes it.
    pub fn digest<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"texelith-project-digest-v1");
        for chunk in chunks {
            hash.update(&(chunk.len() as u64).to_le_bytes());
            hash.update(chunk);
        }
        *hash.finalize().as_bytes()
    }

    pub(crate) fn is_valid(&self) -> bool {
        if let Some(name) = &self.flattened_from {
            return self.path.is_empty()
                && self.relative_path.is_none()
                && !name.is_empty()
                && name.len() <= 256
                && !name.chars().any(char::is_control);
        }
        !self.path.is_empty()
            && self.path.len() <= 4096
            && !self.path.chars().any(char::is_control)
            && self
                .relative_path
                .as_deref()
                .is_none_or(crate::project::valid_relative_path)
    }
}

impl<T> SurfaceMaps<T> {
    pub fn iter(&self) -> impl Iterator<Item = (OutputPort, &T)> {
        use OutputPort::*;
        [
            (Albedo, self.albedo.as_ref()),
            (Height, self.height.as_ref()),
            (Roughness, self.roughness.as_ref()),
            (Metallic, self.metallic.as_ref()),
            (Normal, self.normal.as_ref().map(|(v, _)| v)),
            (Ao, self.ao.as_ref()),
            (BlendMask, self.coverage.as_ref()),
            (Mask, self.opacity.as_ref()),
        ]
        .into_iter()
        .filter_map(|(p, v)| Some((p, v?)))
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        [
            self.albedo.as_mut(),
            self.height.as_mut(),
            self.roughness.as_mut(),
            self.metallic.as_mut(),
            self.normal.as_mut().map(|(v, _)| v),
            self.ao.as_mut(),
            self.coverage.as_mut(),
            self.opacity.as_mut(),
        ]
        .into_iter()
        .flatten()
    }

    /// Transform each supplied channel while preserving the normal convention.
    pub fn try_map<U, E>(
        &self,
        mut f: impl FnMut(OutputPort, &T) -> Result<U, E>,
    ) -> Result<SurfaceMaps<U>, E> {
        use OutputPort::*;
        Ok(SurfaceMaps {
            albedo: self.albedo.as_ref().map(|v| f(Albedo, v)).transpose()?,
            height: self.height.as_ref().map(|v| f(Height, v)).transpose()?,
            roughness: self
                .roughness
                .as_ref()
                .map(|v| f(Roughness, v))
                .transpose()?,
            metallic: self.metallic.as_ref().map(|v| f(Metallic, v)).transpose()?,
            normal: match &self.normal {
                Some((v, c)) => Some((f(Normal, v)?, *c)),
                None => None,
            },
            ao: self.ao.as_ref().map(|v| f(Ao, v)).transpose()?,
            coverage: self
                .coverage
                .as_ref()
                .map(|v| f(BlendMask, v))
                .transpose()?,
            opacity: self.opacity.as_ref().map(|v| f(Mask, v)).transpose()?,
            region: self.region,
            provenance: self.provenance.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolidValues {
    /// Linear RGB.
    pub albedo: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub height: f32,
}

impl SolidValues {
    pub(crate) fn validate(&self) -> Result<(), crate::CoreError> {
        if self
            .albedo
            .into_iter()
            .chain([self.roughness, self.metallic, self.height])
            .all(|v| (0.0..=1.0).contains(&v))
        {
            Ok(())
        } else {
            Err(crate::CoreError::InvalidMaterial(
                "solid values must be in [0, 1]",
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseSurface {
    pub kind: super::NoiseKind,
    pub scale: u32,
    pub octaves: u32,
    pub seed: u32,
    pub contrast: f32,
    pub colour_a: [f32; 3],
    pub colour_b: [f32; 3],
    pub roughness_a: f32,
    pub roughness_b: f32,
    pub metallic_a: f32,
    pub metallic_b: f32,
    pub height_amount: f32,
}

impl Default for NoiseSurface {
    fn default() -> Self {
        Self {
            kind: super::NoiseKind::Value,
            scale: 8,
            octaves: 3,
            seed: 1,
            contrast: 1.,
            colour_a: [0.04; 3],
            colour_b: [0.4; 3],
            roughness_a: 0.4,
            roughness_b: 0.8,
            metallic_a: 0.,
            metallic_b: 0.,
            height_amount: 0.5,
        }
    }
}

impl NoiseSurface {
    pub(crate) fn validate(self) -> Result<(), crate::CoreError> {
        if (1..=64).contains(&self.scale)
            && (1..=8).contains(&self.octaves)
            && (0.0..=2.0).contains(&self.contrast)
            && self
                .colour_a
                .into_iter()
                .chain(self.colour_b)
                .chain([
                    self.roughness_a,
                    self.roughness_b,
                    self.metallic_a,
                    self.metallic_b,
                    self.height_amount,
                ])
                .all(|v| (0.0..=1.0).contains(&v))
        {
            Ok(())
        } else {
            Err(crate::CoreError::InvalidMaterial(
                "invalid noise surface parameters",
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiquidSurface {
    pub level: f32,
    pub edge_softness: f32,
    pub colour: [f32; 3],
    pub depth_darkening: f32,
    pub roughness: f32,
}

impl Default for LiquidSurface {
    fn default() -> Self {
        Self {
            level: 0.4,
            edge_softness: 0.025,
            colour: [0.85, 0.9, 0.95],
            depth_darkening: 0.5,
            roughness: 0.03,
        }
    }
}

impl LiquidSurface {
    pub(crate) fn validate(self) -> Result<(), crate::CoreError> {
        if (0.0..=0.2).contains(&self.edge_softness)
            && self
                .colour
                .into_iter()
                .chain([self.level, self.depth_darkening, self.roughness])
                .all(|v| (0.0..=1.0).contains(&v))
        {
            Ok(())
        } else {
            Err(crate::CoreError::InvalidMaterial(
                "invalid liquid surface parameters",
            ))
        }
    }
}

impl super::MaterialDocument {
    pub fn base_solid(&self) -> Option<(crate::NodeId, SolidValues)> {
        self.base.graph.iter().find_map(|node| match node.params {
            crate::MaterialNodeParams::SolidSource {
                values,
                placeholder: false,
                ..
            } => Some((node.id, values)),
            _ => None,
        })
    }
}

/// Missing imported channels use linear 0.5 grey, roughness 0.5, metallic 0
/// and height 0.5. The first detail write blends from a neutral tangent
/// normal or white AO when the base has no corresponding detail edge.
impl Default for SolidValues {
    fn default() -> Self {
        Self {
            albedo: [0.5; 3],
            roughness: 0.5,
            metallic: 0.0,
            height: 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SurfaceSource {
    Noise(NoiseSurface),
    Liquid(LiquidSurface),
    Generated {
        photo: ImageSource,
        generator: Box<PhotoGenerator>,
    },
    Imported(Box<SurfaceMaps<ImageSource>>),
    Solid(SolidValues),
}

/// Private detail images remain owned even on a base without a compatible
/// named final map. Other imported images are identified by their input edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SurfaceBinding {
    Noise(NoiseSurface),
    Liquid(LiquidSurface),
    #[default]
    Generated,
    Imported {
        normal: Option<crate::NodeId>,
        ao: Option<crate::NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<[f32; 4]>,
    },
    Solid(SolidValues),
}

impl SurfaceBinding {
    pub(crate) fn is_generated(&self) -> bool {
        matches!(self, Self::Generated)
    }
}

impl SurfaceSource {
    pub(crate) fn binding(&self) -> SurfaceBinding {
        match self {
            Self::Generated { .. } => SurfaceBinding::Generated,
            Self::Solid(values) => SurfaceBinding::Solid(*values),
            Self::Noise(v) => SurfaceBinding::Noise(*v),
            Self::Liquid(v) => SurfaceBinding::Liquid(*v),
            Self::Imported(m) => SurfaceBinding::Imported {
                normal: m.normal.as_ref().map(|(image, _)| image.node),
                ao: m.ao.as_ref().map(|image| image.node),
                region: m.region,
            },
        }
    }
}

pub(super) fn material_fields<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<(SurfaceSource, HeightBlend), D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum Wire {
        Current {
            source: SurfaceSource,
            height_blend: HeightBlend,
        },
        Legacy {
            photo: ImageSource,
            generator: Box<PhotoGenerator>,
            height_blend: HeightBlend,
        },
    }
    Ok(match Wire::deserialize(d)? {
        Wire::Current {
            source,
            height_blend,
        } => (source, height_blend),
        Wire::Legacy {
            photo,
            generator,
            height_blend,
        } => (SurfaceSource::Generated { photo, generator }, height_blend),
    })
}

impl Layer {
    pub fn imported_maps(&self) -> Option<&SurfaceMaps<ImageSource>> {
        match &self.kind {
            LayerKind::Material {
                source: SurfaceSource::Imported(maps),
                ..
            } => Some(maps),
            _ => None,
        }
    }

    pub(crate) fn images(&self) -> impl Iterator<Item = &ImageSource> {
        let maps = match &self.kind {
            LayerKind::Material {
                source: SurfaceSource::Imported(maps),
                ..
            } => Some(maps),
            _ => None,
        };
        self.image()
            .into_iter()
            .chain(maps.into_iter().flat_map(|m| m.iter().map(|(_, v)| v)))
            .chain(self.mask.iter().flat_map(super::MaskStack::images))
    }

    pub(crate) fn images_mut(&mut self) -> impl Iterator<Item = &mut ImageSource> {
        Self::surface_images_mut(&mut self.kind)
            .chain(self.mask.iter_mut().flat_map(super::MaskStack::images_mut))
    }

    pub(super) fn surface_images_mut(
        kind: &mut LayerKind,
    ) -> impl Iterator<Item = &mut ImageSource> {
        let (single, maps) = match kind {
            LayerKind::Decal { image, .. }
            | LayerKind::Material {
                source: SurfaceSource::Generated { photo: image, .. },
                ..
            } => (Some(image), None),
            LayerKind::Material {
                source: SurfaceSource::Imported(maps),
                ..
            } => (None, Some(maps.as_mut())),
            _ => (None, None),
        };
        single
            .into_iter()
            .chain(maps.into_iter().flat_map(SurfaceMaps::iter_mut))
    }

    /// The project an imported set was baked from.
    pub fn provenance(&self) -> Option<&SurfaceProvenance> {
        self.imported_maps()?.provenance.as_deref()
    }

    /// Update the saved provenance of an imported set during project rebasing.
    pub fn set_provenance(&mut self, provenance: Option<Box<SurfaceProvenance>>) {
        if let Some(slot) = self.provenance_mut() {
            *slot = provenance;
        }
    }

    fn provenance_mut(&mut self) -> Option<&mut Option<Box<SurfaceProvenance>>> {
        match &mut self.kind {
            LayerKind::Material {
                source: SurfaceSource::Imported(maps),
                ..
            } => Some(&mut maps.provenance),
            _ => None,
        }
    }
}

impl super::LayerDoc {
    /// Remove the provenance the compiled graph cannot carry, by layer, so a
    /// stored document can be compared with its decompilation.
    pub(crate) fn take_provenance(&mut self) -> Vec<(super::LayerId, Box<SurfaceProvenance>)> {
        let mut saved = Vec::new();
        self.visit_mut(|layer| {
            if let Some(provenance) = layer.provenance_mut().and_then(Option::take) {
                saved.push((layer.id, provenance));
            }
        });
        saved
    }

    /// Put provenance taken by [`Self::take_provenance`] back on the imported
    /// sets of the same layers.
    pub(crate) fn restore_provenance(
        &mut self,
        saved: Vec<(super::LayerId, Box<SurfaceProvenance>)>,
    ) {
        for (id, provenance) in saved {
            if let Some(slot) = self.layer_mut(id).and_then(Layer::provenance_mut) {
                *slot = Some(provenance);
            }
        }
    }
}
