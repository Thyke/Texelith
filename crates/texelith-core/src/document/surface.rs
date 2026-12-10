use super::{HeightBlend, ImageSource, Layer, LayerKind, PhotoGenerator};
use crate::{NormalConvention, OutputPort};
use serde::{Deserialize, Deserializer, Serialize};

/// The same six slots identify files at the host boundary and images in a layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceMaps<T> {
    pub albedo: Option<T>,
    pub normal: Option<(T, NormalConvention)>,
    pub height: Option<T>,
    pub roughness: Option<T>,
    pub metallic: Option<T>,
    pub ao: Option<T>,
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
        }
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
    #[default]
    Generated,
    Imported {
        normal: Option<crate::NodeId>,
        ao: Option<crate::NodeId>,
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
            Self::Imported(m) => SurfaceBinding::Imported {
                normal: m.normal.as_ref().map(|(image, _)| image.node),
                ao: m.ao.as_ref().map(|image| image.node),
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
    }

    pub(crate) fn images_mut(&mut self) -> impl Iterator<Item = &mut ImageSource> {
        let (single, maps) = match &mut self.kind {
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
}
