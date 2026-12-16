//! Simple viewport intent, bounded comparison publication and asset IO.
pub(crate) mod assets;
pub(crate) mod display_settings;
pub mod labels;
mod navigation;
pub(crate) mod plane;
mod runtime;
#[cfg(any(test, feature = "harness"))]
pub mod smoke;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod snapshots;
pub(crate) use runtime::Viewport;
#[cfg(test)]
pub(crate) use runtime::blend_request;
pub use runtime::material_request;
use texelith_core::{Camera, Extent};

const MAX_ORBIT_PITCH: f32 = 89_f32.to_radians();
const DEFAULT_BACKGROUND_BLUR: f32 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// A maximum of one candidate image per side; only an identical intent publishes.
pub struct PairCache<T> {
    identity: u64,
    a: Option<T>,
    b: Option<T>,
}
impl<T> Default for PairCache<T> {
    fn default() -> Self {
        Self {
            identity: 0,
            a: None,
            b: None,
        }
    }
}
impl<T> PairCache<T> {
    pub fn begin(&mut self, identity: u64) {
        self.identity = identity;
        self.a = None;
        self.b = None;
    }
    pub fn insert(&mut self, side: Side, identity: u64, image: T) -> bool {
        if identity != self.identity {
            return false;
        }
        *match side {
            Side::A => &mut self.a,
            Side::B => &mut self.b,
        } = Some(image);
        true
    }
    pub fn pair(&self) -> Option<(&T, &T)> {
        Some((self.a.as_ref()?, self.b.as_ref()?))
    }
    pub(crate) fn take(&mut self) -> Option<(T, T)> {
        self.pair()?;
        Some((self.a.take()?, self.b.take()?))
    }
}
pub fn compare_extent(extent: Extent) -> Extent {
    texelith_gpu::proxy_extent(extent).expect("valid framebuffer")
}
pub fn orbit(mut camera: Camera, delta: [f32; 2], scroll: f32) -> Camera {
    camera.yaw = (camera.yaw + delta[0] * 0.008).rem_euclid(std::f32::consts::TAU);
    camera.pitch = (camera.pitch + delta[1] * 0.008).clamp(-MAX_ORBIT_PITCH, MAX_ORBIT_PITCH);
    camera.distance = (camera.distance * (-scroll * 0.002).exp()).clamp(0.3, 20.);
    camera
}

pub fn reset_camera(mesh: &texelith_core::PreviewMesh) -> Camera {
    frame_camera(mesh, 1.0)
}

pub(crate) fn frame_camera(mesh: &texelith_core::PreviewMesh, aspect: f32) -> Camera {
    frame_camera_with_fov(mesh, aspect, 45.)
}

pub(crate) fn frame_camera_with_fov(
    mesh: &texelith_core::PreviewMesh,
    aspect: f32,
    vertical_fov: f32,
) -> Camera {
    frame_camera_scaled(mesh, aspect, vertical_fov, [1.0; 3])
}

/// Frames a built-in shape whose geometry is scaled per axis, such as the
/// Plane of a non-square document (`ViewState::preview_scale`).
pub(crate) fn frame_camera_scaled(
    mesh: &texelith_core::PreviewMesh,
    aspect: f32,
    vertical_fov: f32,
    scale: [f32; 3],
) -> Camera {
    let mut camera = Camera::for_preview(mesh);
    if let Ok(mesh) = texelith_gpu::pbr::primitive(mesh) {
        camera.distance = camera.framing_distance(
            mesh.vertices
                .into_iter()
                .map(|vertex| std::array::from_fn(|i| vertex.position[i] * scale[i])),
            aspect,
            vertical_fov,
        );
    } else {
        camera.distance = 3.6 / aspect.clamp(0.1, 1.0);
    }
    camera
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MeshHint {
    #[default]
    Unseen,
    Visible,
    Dismissed,
}

pub(crate) struct UiState {
    pub mesh_hint: MeshHint,
    pub split_view: bool,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub mesh_path: String,
    pub mesh_error: Option<String>,
    pub imported_mesh_name: String,
    pub imported_mesh: Option<texelith_core::PreviewMesh>,
    pub hdr_path: String,
    pub exposure: f32,
    pub revision: u64,
    pub compare_enabled: bool,
    pub timings: bool,
    pub pending: Option<assets::Load>,
    pub environment_enabled: bool,
    pub environment_rotation: f32,
    pub environment_intensity: f32,
    pub background_visible: bool,
    pub background_blur: f32,
    pub aspect: f32,
    pub turntable: bool,
    pub fit_pending: bool,
    pub navigation: navigation::Navigation,
    pub inspect_map: Option<texelith_core::MapKind>,
    pub environment_preset: texelith_gpu::ibl::EnvironmentPreset,
    /// The open tab of the viewport settings popup.
    pub settings_tab: display_settings::SettingsTab,
}
impl Default for UiState {
    fn default() -> Self {
        Self {
            split_view: false,
            zoom: 100.,
            pan: egui::Vec2::ZERO,
            mesh_path: String::new(),
            mesh_error: None,
            imported_mesh_name: String::new(),
            imported_mesh: None,
            mesh_hint: MeshHint::Unseen,
            hdr_path: String::new(),
            exposure: 0.,
            revision: 0,
            compare_enabled: false,
            timings: false,
            pending: None,
            environment_enabled: true,
            environment_rotation: 0.,
            environment_intensity: 1.,
            background_visible: true,
            background_blur: DEFAULT_BACKGROUND_BLUR,
            aspect: 1.,
            turntable: false,
            fit_pending: true,
            navigation: Default::default(),
            inspect_map: None,
            environment_preset: Default::default(),
            settings_tab: Default::default(),
        }
    }
}

pub(crate) fn active(c: &crate::controls::Controls) -> bool {
    let v = c.session().view_state();
    (c.model_preview_active() && c.session().has_document())
        || c.mix_needs_material()
        || c.mask_view_active()
        || v.mode == texelith_core::ViewMode::ThreeD
        || (c.preview.compare_enabled && v.capture_a.is_some())
        || v.tiles.random_rotation
        // The CPU-presented map already supports tiled diagnostic overlays;
        // the GPU viewport's map renderer applies neither the seam heatmap
        // nor the PBR validator.
        || (v.tiles.count != 1 && !c.heatmap && !c.validate)
}

#[cfg(test)]
mod framing_tests {
    use super::*;

    #[test]
    fn tiled_heatmap_uses_diagnostic_presenter_but_3d_keeps_gpu_viewport() {
        use crate::command_adapter::UiAction;
        use texelith_core::*;
        let mut c = crate::controls::Controls::new(true);
        c.action(UiAction::Request(CommandRequest::SetTiles {
            tiles: Tiles {
                count: 3,
                ..Default::default()
            },
        }));
        assert_eq!(c.session().view_state().tiles.count, 3);
        assert!(active(&c));
        c.heatmap = true;
        assert!(!active(&c));
        c.action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::ThreeD,
        }));
        assert!(active(&c));
    }

    #[test]
    fn reset_fits_seventy_percent_at_wide_and_tall_aspects() {
        use texelith_core::PreviewMesh::*;
        for mesh in [PreviewBall, RoundedCube, Plane, Sphere, Cube, Cylinder] {
            for aspect in [0.6, 1., 16. / 9.] {
                let c = frame_camera(&mesh, aspect);
                let [right, up, back] = c.orbit_axes();
                let dot = |a: [f32; 3], b: [f32; 3]| {
                    a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f32>()
                };
                let mut bound = 0.0f32;
                for v in texelith_gpu::pbr::primitive(&mesh).unwrap().vertices {
                    let z = c.distance - dot(v.position, back);
                    assert!(z > 0.01);
                    bound = bound.max(
                        (dot(v.position, right).abs() / aspect).max(dot(v.position, up).abs())
                            * 2.4142137
                            / z,
                    );
                }
                assert!(
                    (bound - 0.7).abs() < 1e-5,
                    "{mesh:?} aspect={aspect} fills {bound}"
                );
            }
        }
    }

    #[test]
    fn a_strip_plane_is_framed_by_its_own_rectangle() {
        use texelith_core::{Extent, PreviewMesh, PreviewSetup};
        let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let square = frame_camera(&PreviewMesh::Plane, 16. / 9.);
        for extent in [Extent::new(2048, 512), Extent::new(256, 2048)] {
            let [x, z] = PreviewSetup::aspect_axes(extent.unwrap());
            let scale = [x, 1., z];
            for aspect in [0.6, 1., 16. / 9.] {
                let c = frame_camera_scaled(&PreviewMesh::Plane, aspect, 45., scale);
                let [right, up, back] = c.orbit_axes();
                let mut bound = 0.0f32;
                for v in texelith_gpu::pbr::primitive(&PreviewMesh::Plane)
                    .unwrap()
                    .vertices
                {
                    let p = std::array::from_fn(|i| v.position[i] * scale[i]);
                    let depth = c.distance - dot(p, back);
                    bound = bound.max(
                        (dot(p, right).abs() / aspect).max(dot(p, up).abs()) * 2.4142137 / depth,
                    );
                }
                assert!((bound - 0.7).abs() < 1e-5, "{scale:?} {aspect} {bound}");
            }
            // A strip needs no more room than the square around it.
            let strip = frame_camera_scaled(&PreviewMesh::Plane, 16. / 9., 45., scale);
            assert!(strip.distance <= square.distance, "{strip:?} {square:?}");
            if x == 1. {
                assert!(
                    strip.distance < 0.8 * square.distance,
                    "{strip:?} {square:?}"
                );
            }
        }
        assert_eq!(
            frame_camera_scaled(&PreviewMesh::Plane, 1.5, 45., [1.; 3]),
            frame_camera(&PreviewMesh::Plane, 1.5)
        );
    }
}
