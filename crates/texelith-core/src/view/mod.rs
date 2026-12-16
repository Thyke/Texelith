use crate::{Extent, MapKind, OpaqueLocator};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// CPU-side triangle mesh data for transfer to the preview renderer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Identifies geometry and its shading/UV attributes, independent of asset path.
    pub fn content_hash(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"texelith.preview-mesh.v1\0");
        self.hash_geometry(&mut hash, &[]);
        *hash.finalize().as_bytes()
    }

    pub(crate) fn hash_geometry(&self, hash: &mut blake3::Hasher, parts: &[u32]) {
        for size in [self.vertices.len(), self.indices.len(), parts.len()] {
            hash.update(&(size as u64).to_le_bytes());
        }
        for vertex in &self.vertices {
            for value in vertex
                .position
                .into_iter()
                .chain(vertex.normal)
                .chain(vertex.uv)
                .chain(vertex.tangent)
            {
                hash.update(&value.to_le_bytes());
            }
        }
        for value in self.indices.iter().chain(parts) {
            hash.update(&value.to_le_bytes());
        }
    }
}

/// Vertex attributes, including tangent handedness in the fourth component.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceMode {
    #[default]
    Generate,
    Tile,
    Paint,
    /// Library, layer blending and masks. Variants are stored by name, so
    /// projects saved before this mode existed keep loading unchanged.
    #[serde(alias = "Model")]
    Mix,
    Export,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    TwoD,
    ThreeD,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreviewMesh {
    #[default]
    PreviewBall,
    RoundedCube,
    Plane,
    Cube,
    Sphere,
    Cylinder,
    Custom(OpaqueLocator),
}

impl PreviewMesh {
    /// Half the edge length of the unit-radius Plane preview.
    pub const PLANE_HALF_EXTENT: f32 = std::f32::consts::FRAC_1_SQRT_2;
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            distance: 3.0,
            target: [0.0; 3],
        }
    }
}
impl Camera {
    /// Initial camera for a preview shape, before fitting to the viewport.
    /// Positive pitch raises the eye above the target.
    pub fn for_preview(mesh: &PreviewMesh) -> Self {
        if *mesh == PreviewMesh::Plane {
            let mut camera = Self {
                pitch: 35_f32.to_radians(),
                ..Self::default()
            };
            let s = PreviewMesh::PLANE_HALF_EXTENT;
            let corners = [[-s, 0., s], [s, 0., s], [-s, 0., -s], [s, 0., -s]];
            camera.distance = camera.framing_distance(corners, 1., 45.);
            camera
        } else {
            Self {
                yaw: 30_f32.to_radians(),
                pitch: 20_f32.to_radians(),
                ..Self::default()
            }
        }
    }

    /// World-space right, up, and backward axes used by the viewport camera.
    pub fn orbit_axes(self) -> [[f32; 3]; 3] {
        let (s, c) = self.yaw.sin_cos();
        let (t, u) = self.pitch.clamp(-1.56, 1.56).sin_cos();
        [[c, 0., -s], [-s * t, u, -c * t], [s * u, t, c * u]]
    }

    /// Fits points relative to the target within 70% of each viewport axis.
    pub fn framing_distance(
        self,
        points: impl IntoIterator<Item = [f32; 3]>,
        aspect: f32,
        vertical_fov: f32,
    ) -> f32 {
        let [right, up, back] = self.orbit_axes();
        let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let aspect = aspect.max(0.1);
        let half_fov_tangent = (vertical_fov.to_radians() * 0.5).tan();
        points
            .into_iter()
            .map(|point| {
                let bound = (dot(point, right).abs() / aspect).max(dot(point, up).abs());
                dot(point, back) + bound / half_fov_tangent / 0.7
            })
            .fold(0.0, f32::max)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub direction: [f32; 3],
    pub intensity: f32,
    pub environment: Option<OpaqueLocator>,
}
impl Default for Light {
    fn default() -> Self {
        Self {
            direction: [-0.4, 0.6, 1.0],
            intensity: 2.0,
            environment: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tiles {
    pub count: u32,
    pub seed: u32,
    pub random_rotation: bool,
}
impl Default for Tiles {
    fn default() -> Self {
        Self {
            count: 1,
            seed: 0,
            random_rotation: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pom {
    pub enabled: bool,
    pub scale: f32,
}
impl Default for Pom {
    fn default() -> Self {
        Self {
            enabled: false,
            scale: 0.0,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplacementQuality {
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

/// How the 3D preview presents the document: the plane's size in metres and
/// whether back faces are drawn. Projects saved before this existed load with
/// the defaults, which match the earlier look.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PreviewSetup {
    /// Edge length of the Plane preview, along its long side for a non-square
    /// document. Materials keep their texel size, so a larger plane repeats
    /// the material: 4 m shows it twice across.
    pub plane_size: f32,
    pub double_sided: bool,
}

impl Default for PreviewSetup {
    fn default() -> Self {
        Self {
            plane_size: Self::DEFAULT_PLANE_SIZE,
            double_sided: false,
        }
    }
}

impl PreviewSetup {
    pub const DEFAULT_PLANE_SIZE: f32 = 2.0;
    pub const MIN_PLANE_SIZE: f32 = 0.5;
    pub const MAX_PLANE_SIZE: f32 = 10.0;

    pub fn is_valid(self) -> bool {
        (Self::MIN_PLANE_SIZE..=Self::MAX_PLANE_SIZE).contains(&self.plane_size)
    }

    /// Scale of the Plane preview relative to its default 2 m size. Both its
    /// edge length and its UV repeat grow by this factor.
    pub fn plane_scale(self) -> f32 {
        self.plane_size / Self::DEFAULT_PLANE_SIZE
    }

    /// The Plane's width (world x) and depth (world z) as fractions of its
    /// long side for a document of `extent`. A square document gives exactly
    /// `[1, 1]`; a 4:1 strip gives `[1, 0.25]` and a 1:4 one `[0.25, 1]`.
    pub fn aspect_axes(extent: Extent) -> [f32; 2] {
        let width = extent.width.max(1) as f32;
        let height = extent.height.max(1) as f32;
        if width >= height {
            [1.0, height / width]
        } else {
            [width / height, 1.0]
        }
    }

    /// Edge lengths of the Plane preview in metres, width then depth, for a
    /// document of `extent`. The long side is the plane size; UVs 0–1 span the
    /// rectangle, so the document's texels stay square on it.
    pub fn plane_dimensions(self, extent: Extent) -> [f32; 2] {
        Self::aspect_axes(extent).map(|axis| self.plane_size * axis)
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Geometry displacement in the 3D preview.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Displacement {
    pub enabled: bool,
    pub strength: f32,
    pub midlevel: f32,
    pub quality: DisplacementQuality,
}

impl Default for Displacement {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 0.1,
            midlevel: 0.5,
            quality: DisplacementQuality::default(),
        }
    }
}

impl Displacement {
    /// The starting relief for a newly created document.
    pub const fn for_new_document() -> Self {
        Self {
            enabled: true,
            strength: 0.075,
            midlevel: 0.5,
            quality: DisplacementQuality::Medium,
        }
    }

    pub fn is_valid(self) -> bool {
        (0.0..=0.5).contains(&self.strength) && (0.0..=1.0).contains(&self.midlevel)
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapView {
    pub visible: bool,
    pub locked: bool,
}
impl Default for MapView {
    fn default() -> Self {
        Self {
            visible: true,
            locked: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureIdentity {
    pub generation: u64,
    pub document_revision: u64,
    pub request_id: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewState {
    #[serde(skip)]
    pub selected_layer: Option<crate::NodeId>,
    #[serde(default)]
    pub workspace: WorkspaceMode,
    pub mode: ViewMode,
    pub mesh: PreviewMesh,
    pub light: Light,
    pub tiles: Tiles,
    pub pom: Pom,
    #[serde(default, skip_serializing_if = "Displacement::is_default")]
    pub displacement: Displacement,
    #[serde(default, skip_serializing_if = "PreviewSetup::is_default")]
    pub setup: PreviewSetup,
    pub camera: Camera,
    pub maps: BTreeMap<MapKind, MapView>,
    pub capture_a: Option<CaptureIdentity>,
    pub capture_b: Option<CaptureIdentity>,
    pub split_fraction: f32,
}
impl Default for ViewState {
    fn default() -> Self {
        Self {
            selected_layer: None,
            workspace: WorkspaceMode::default(),
            mode: ViewMode::default(),
            mesh: PreviewMesh::default(),
            light: Light::default(),
            tiles: Tiles::default(),
            pom: Pom::default(),
            displacement: Displacement::default(),
            setup: PreviewSetup::default(),
            camera: Camera::for_preview(&PreviewMesh::default()),
            maps: BTreeMap::new(),
            capture_a: None,
            capture_b: None,
            split_fraction: 0.5,
        }
    }
}

impl ViewState {
    /// Scale of the built-in preview geometry: the Plane follows the
    /// project's plane size, other shapes and imported models keep theirs.
    pub fn plane_scale(&self) -> f32 {
        if self.mesh == PreviewMesh::Plane {
            self.setup.plane_scale()
        } else {
            1.0
        }
    }

    /// Scale of the built-in preview geometry along world x, y and z while it
    /// shows a document of `extent`. The Plane takes the plane size on its
    /// long side and the document's aspect across it; its height is never
    /// scaled, so displacement keeps real-world units. Other shapes and
    /// imported models keep `[1, 1, 1]`. Renderer, picking and framing all
    /// use this one geometry.
    pub fn preview_scale(&self, extent: Extent) -> [f32; 3] {
        if self.mesh == PreviewMesh::Plane {
            let scale = self.setup.plane_scale();
            let [x, z] = PreviewSetup::aspect_axes(extent);
            [scale * x, 1.0, scale * z]
        } else {
            [1.0; 3]
        }
    }
}

#[cfg(test)]
mod plane_tests {
    use super::*;

    fn plane(size: f32) -> ViewState {
        ViewState {
            mesh: PreviewMesh::Plane,
            setup: PreviewSetup {
                plane_size: size,
                ..PreviewSetup::default()
            },
            ..ViewState::default()
        }
    }

    #[test]
    fn the_long_side_is_the_plane_size_and_the_short_side_follows_the_aspect() {
        let setup = plane(2.0).setup;
        assert_eq!(
            setup.plane_dimensions(Extent::new(2048, 512).unwrap()),
            [2.0, 0.5]
        );
        assert_eq!(
            setup.plane_dimensions(Extent::new(256, 2048).unwrap()),
            [0.25, 2.0]
        );
        assert_eq!(
            setup.plane_dimensions(Extent::new(1024, 512).unwrap()),
            [2.0, 1.0]
        );
        assert_eq!(
            plane(4.0).preview_scale(Extent::new(4096, 1024).unwrap()),
            [2.0, 1.0, 0.5]
        );
    }

    #[test]
    fn square_documents_keep_the_uniform_plane_scale_exactly() {
        for size in [0.5, 2.0, 3.3, 7.5, 10.0] {
            let view = plane(size);
            let s = view.plane_scale();
            for side in [1, 512, 2048, 4096] {
                let scale = view.preview_scale(Extent::square(side));
                assert_eq!(scale.map(f32::to_bits), [s, 1.0, s].map(f32::to_bits));
            }
        }
    }

    #[test]
    fn other_shapes_ignore_the_document_aspect() {
        let mut view = plane(4.0);
        view.mesh = PreviewMesh::Sphere;
        assert_eq!(
            view.preview_scale(Extent::new(4096, 512).unwrap()),
            [1.0; 3]
        );
    }
}
