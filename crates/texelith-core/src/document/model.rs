//! Authored mesh binding and mesh-map recipe. Baked textures are runtime data.
use crate::{CoreError, Extent, MeshData};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq)]
pub struct ModelGeometry {
    pub mesh: MeshData,
    /// Geometry part for each triangle in index-buffer order.
    pub triangle_parts: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct MeshMapImage {
    pub extent: Extent,
    pub rgba8: Vec<u8>,
    pub content_hash: [u8; 32],
}

impl MeshMapImage {
    pub fn new(extent: Extent, rgba8: Vec<u8>) -> Result<Self, CoreError> {
        let source = crate::SourceDescriptor::from_rgba8(
            &rgba8,
            extent,
            crate::InputInterpretation::LinearHeight,
        )?;
        Ok(Self {
            extent,
            rgba8,
            content_hash: source.content_hash,
        })
    }
}

impl ModelGeometry {
    /// Identifies the decoded UV0 geometry, including part boundaries. This also
    /// covers external glTF buffers without requiring them as separate links.
    pub fn content_hash(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"texelith.model-geometry.v1\0");
        self.mesh.hash_geometry(&mut hash, &self.triangle_parts);
        *hash.finalize().as_bytes()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshAssetRef {
    pub relative_path: String,
    pub content_hash: [u8; 32],
}

impl MeshAssetRef {
    pub fn validate(&self) -> Result<(), CoreError> {
        if crate::project::valid_relative_path(&self.relative_path) {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial("invalid model asset path"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelBinding {
    pub mesh: MeshAssetRef,
    pub texture_set: u32,
    pub extent: Extent,
    #[serde(default)]
    pub mesh_maps: MeshMapSet,
}

impl ModelBinding {
    pub fn map_key(&self) -> MeshMapKey {
        let imports = [
            &self.mesh_maps.normal,
            &self.mesh_maps.curvature,
            &self.mesh_maps.ao,
            &self.mesh_maps.id,
        ]
        .map(|origin| match origin {
            MeshMapOrigin::Baked => None,
            MeshMapOrigin::Imported(asset) => Some(asset.content_hash),
        });
        MeshMapKey {
            mesh_hash: self.mesh.content_hash,
            extent: self.extent,
            settings: self.mesh_maps.settings,
            imports,
        }
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        self.mesh.validate()?;
        self.extent.validate()?;
        if self.texture_set != 0 {
            return Err(CoreError::InvalidMaterial(
                "only texture set 0 is supported",
            ));
        }
        self.mesh_maps.settings.validate()?;
        for slot in [
            &self.mesh_maps.normal,
            &self.mesh_maps.curvature,
            &self.mesh_maps.ao,
            &self.mesh_maps.id,
        ] {
            if let MeshMapOrigin::Imported(asset) = slot {
                asset.validate()?;
            }
        }
        Ok(())
    }
}

/// Evaluation identity contains no locators. Reopening or relocating the same
/// mesh and map files can use the existing bake and downstream cache entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshMapKey {
    pub mesh_hash: [u8; 32],
    pub extent: Extent,
    pub settings: MeshBakeSettings,
    pub imports: [Option<[u8; 32]>; 4],
}

impl MeshMapKey {
    pub fn validate(self) -> Result<(), CoreError> {
        self.extent.validate()?;
        self.settings.validate()
    }

    pub(crate) fn encode(self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(b"mesh-maps-v1");
        bytes.extend(self.mesh_hash);
        for value in [
            self.extent.width,
            self.extent.height,
            self.settings.ao_samples,
            self.settings.shadow_size,
            self.settings.padding,
        ] {
            bytes.extend(value.to_le_bytes());
        }
        for map in self.imports {
            bytes.push(u8::from(map.is_some()));
            if let Some(hash) = map {
                bytes.extend(hash);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PositionAxis {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Projection {
    #[default]
    Uv,
    /// Triplanar projection (shown as Triplanar in the UI). Each pixel samples
    /// the material along the three axes of the rotated object space and
    /// blends them by the surface normal: weights are `|n|^(1 / seam_softness)`
    /// normalised to sum to one, so 0 keeps hard box seams and 1 is the
    /// smoothest angle blend. Normal maps are reoriented per axis before they
    /// are blended (see `material_layer/box.wgsl`).
    Box {
        scale: f32,
        rotation: [f32; 3],
        seam_softness: f32,
    },
}

impl Projection {
    pub fn is_uv(&self) -> bool {
        *self == Self::Uv
    }

    pub(crate) fn validate(self) -> Result<(), CoreError> {
        if let Self::Box {
            scale,
            rotation,
            seam_softness,
        } = self
            && (!(0.1..=32.0).contains(&scale)
                || !(0.0..=1.0).contains(&seam_softness)
                || !rotation.into_iter().all(|r| (-180.0..=180.0).contains(&r)))
        {
            return Err(CoreError::InvalidMaterial("invalid Box projection"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MeshMapSet {
    pub settings: MeshBakeSettings,
    pub normal: MeshMapOrigin,
    pub curvature: MeshMapOrigin,
    pub ao: MeshMapOrigin,
    pub id: MeshMapOrigin,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeshMapOrigin {
    #[default]
    Baked,
    Imported(MeshAssetRef),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshBakeSettings {
    pub ao_samples: u32,
    pub shadow_size: u32,
    pub padding: u32,
}

impl Default for MeshBakeSettings {
    fn default() -> Self {
        Self {
            ao_samples: 64,
            shadow_size: 512,
            padding: 12,
        }
    }
}

impl MeshBakeSettings {
    pub fn validate(self) -> Result<(), CoreError> {
        if (1..=128).contains(&self.ao_samples)
            && (64..=2048).contains(&self.shadow_size)
            && self.padding <= 32
        {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial("invalid mesh bake settings"))
        }
    }
}
