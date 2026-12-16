//! The Plane preview as the last 3D frame drew it. Picking, the 3D brush,
//! trim strip drops and trim guides all use this one geometry, which matches
//! the renderer's per-axis scale (`ViewState::preview_scale`).
use texelith_core::{Extent, PreviewMesh, ProjectionCamera, Tiles, ViewState};

/// Clip distance in front of the eye, as in the PBR vertex shader.
const NEAR: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlaneView {
    /// The viewport rectangle the frame fills.
    pub rect: egui::Rect,
    pub camera: ProjectionCamera,
    /// World scale of the unit Plane along x, y and z.
    pub scale: [f32; 3],
    /// UV repeat from the plane size; the material's tiling multiplies it.
    pub plane_scale: f32,
    pub tiles: Tiles,
}

/// A point on the Plane under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlaneHit {
    /// 0–1 across the rectangle; v runs down the image (toward +z).
    pub plane_uv: [f32; 2],
    /// Material UV after the plane-size repeat and the preview tiling.
    pub uv: [f32; 2],
}

impl PlaneView {
    /// The Plane of `view` showing a document of `extent`, or `None` for
    /// other shapes.
    pub fn new(
        view: &ViewState,
        extent: Extent,
        rect: egui::Rect,
        camera: ProjectionCamera,
    ) -> Option<Self> {
        (view.mesh == PreviewMesh::Plane).then(|| Self {
            rect,
            camera,
            scale: view.preview_scale(extent),
            plane_scale: view.plane_scale(),
            tiles: view.tiles,
        })
    }

    /// How many times the material repeats across each side of the Plane.
    pub fn repeat(&self) -> f32 {
        self.tiles.count.max(1) as f32 * self.plane_scale
    }

    /// World position of a plane UV, before displacement.
    pub fn point(&self, [u, v]: [f32; 2]) -> [f32; 3] {
        let half = PreviewMesh::PLANE_HALF_EXTENT;
        [
            self.scale[0] * half * (2. * u - 1.),
            0.,
            self.scale[2] * half * (2. * v - 1.),
        ]
    }

    fn clip(&self, p: [f32; 3]) -> [f32; 4] {
        self.camera
            .clip_rows
            .map(|[x, y, z, w]| x * p[0] + y * p[1] + z * p[2] + w)
    }

    fn onto_screen(&self, [x, y, _, w]: [f32; 4]) -> egui::Pos2 {
        egui::pos2(
            self.rect.left() + (0.5 + 0.5 * x / w) * self.rect.width(),
            self.rect.top() + (0.5 - 0.5 * y / w) * self.rect.height(),
        )
    }

    /// Screen position of a world point, or `None` behind the near plane.
    pub fn screen(&self, p: [f32; 3]) -> Option<egui::Pos2> {
        let clip = self.clip(p);
        (clip[3] >= NEAR).then(|| self.onto_screen(clip))
    }

    /// A world segment on screen, clipped to the near plane.
    pub fn segment(&self, a: [f32; 3], b: [f32; 3]) -> Option<[egui::Pos2; 2]> {
        let (mut a, mut b) = (self.clip(a), self.clip(b));
        if a[3] < NEAR && b[3] < NEAR {
            return None;
        }
        let toward = |from: [f32; 4], to: [f32; 4]| {
            let t = (NEAR - from[3]) / (to[3] - from[3]);
            std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t)
        };
        if a[3] < NEAR {
            a = toward(a, b);
        } else if b[3] < NEAR {
            b = toward(b, a);
        }
        Some([self.onto_screen(a), self.onto_screen(b)])
    }

    /// The plane UV under a screen position: the pointer ray meets the
    /// Plane's top face inside its rectangle.
    pub fn plane_uv(&self, pos: egui::Pos2) -> Option<[f32; 2]> {
        if !self.rect.contains(pos) || self.rect.width() <= 0. || self.rect.height() <= 0. {
            return None;
        }
        let screen = (pos - self.rect.min) / self.rect.size();
        let rows = self.camera.clip_rows.map(|[x, y, z, _]| [x, y, z]);
        let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let (x, y, forward) = (rows[0], rows[1], rows[3]);
        let direction: [f32; 3] = std::array::from_fn(|i| {
            forward[i]
                + x[i] * (2. * screen.x - 1.) / dot(x, x)
                + y[i] * (1. - 2. * screen.y) / dot(y, y)
        });
        let eye = self.camera.eye;
        // Only the top face is drawn single-sided and picked.
        if eye[1] <= 0. || direction[1] >= 0. {
            return None;
        }
        let distance = -eye[1] / direction[1];
        if distance < NEAR {
            return None;
        }
        let half = PreviewMesh::PLANE_HALF_EXTENT;
        let uv = [
            ((eye[0] + distance * direction[0]) / (self.scale[0] * half) + 1.) * 0.5,
            ((eye[2] + distance * direction[2]) / (self.scale[2] * half) + 1.) * 0.5,
        ];
        uv.iter().all(|t| (0.0..=1.0).contains(t)).then_some(uv)
    }

    pub fn hit(&self, pos: egui::Pos2) -> Option<PlaneHit> {
        let plane_uv = self.plane_uv(pos)?;
        let uv = texelith_gpu::compare::tile_uv_scaled(plane_uv, self.tiles, self.plane_scale).0;
        Some(PlaneHit { plane_uv, uv })
    }

    /// A circle of material-UV radius `radius` around a hit, as the Plane
    /// shows it.
    pub fn ring(&self, center: [f32; 2], radius: f32) -> Vec<egui::Pos2> {
        let radius = radius / self.repeat();
        (0..=40)
            .filter_map(|step| {
                let angle = std::f32::consts::TAU * step as f32 / 40.;
                let (sin, cos) = angle.sin_cos();
                self.screen(self.point([center[0] + radius * cos, center[1] + radius * sin]))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use texelith_core::{Camera, PreviewSetup};

    fn strip_view(camera: Camera) -> (PlaneView, ViewState) {
        let view = ViewState {
            mesh: PreviewMesh::Plane,
            camera,
            ..ViewState::default()
        };
        let rect = egui::Rect::from_min_size(egui::pos2(40., 20.), egui::vec2(800., 450.));
        let projection =
            texelith_gpu::mesh_maps::projection_camera(camera, Extent::new(800, 450).unwrap());
        let plane = PlaneView::new(&view, Extent::new(2048, 512).unwrap(), rect, projection);
        (plane.unwrap(), view)
    }

    fn top_down() -> Camera {
        Camera {
            pitch: 1.56,
            distance: 3.0,
            ..Camera::default()
        }
    }

    #[test]
    fn a_4_to_1_plane_maps_a_known_screen_point_to_its_uv() {
        let (plane, _) = strip_view(top_down());
        assert_eq!(plane.scale, [1.0, 1.0, 0.25]);
        let center = plane.rect.center();
        let [u, v] = plane.hit(center).unwrap().uv;
        assert!((u - 0.5).abs() < 1e-3 && (v - 0.5).abs() < 1e-3, "{u} {v}");
        // World (0.4, 0, 0.1) lies at u = (0.4/√½ + 1)/2 and v = (0.1/(¼√½) + 1)/2.
        let half = PreviewMesh::PLANE_HALF_EXTENT;
        let expected = [(0.4 / half + 1.) * 0.5, (0.1 / (0.25 * half) + 1.) * 0.5];
        let pos = plane.screen([0.4, 0., 0.1]).unwrap();
        let [u, v] = plane.hit(pos).unwrap().uv;
        assert!(
            (u - expected[0]).abs() < 1e-3 && (v - expected[1]).abs() < 1e-3,
            "{u} {v} {expected:?}"
        );
        // Inside the old square, outside the strip: no surface.
        let off = plane.screen([0.0, 0., 0.4]).unwrap();
        assert!(plane.rect.contains(off));
        assert_eq!(plane.hit(off), None);
    }

    #[test]
    fn the_analytic_pick_matches_the_rendered_triangles() {
        let camera = Camera {
            yaw: 0.4,
            pitch: 0.7,
            distance: 2.2,
            ..Camera::default()
        };
        let (plane, view) = strip_view(camera);
        let extent = Extent::new(2048, 512).unwrap();
        let mut mesh = texelith_gpu::pbr::primitive(&PreviewMesh::Plane).unwrap();
        let scale = view.preview_scale(extent);
        for vertex in &mut mesh.vertices {
            for (axis, scale) in vertex.position.iter_mut().zip(scale) {
                *axis *= scale;
            }
        }
        let mut hits = 0;
        for y in 0..24 {
            for x in 0..32 {
                let pos = plane.rect.min
                    + egui::vec2(x as f32 + 0.5, y as f32 + 0.5) / egui::vec2(32., 24.)
                        * plane.rect.size();
                let screen = (pos - plane.rect.min) / plane.rect.size();
                let triangles = texelith_gpu::mesh_maps::pick_surface_uv(
                    &mesh,
                    plane.camera,
                    [screen.x, screen.y],
                );
                match (plane.hit(pos), triangles) {
                    (Some(hit), Some(uv)) => {
                        hits += 1;
                        assert!((hit.uv[0] - uv[0]).abs() < 1e-3, "{hit:?} {uv:?}");
                        assert!((hit.uv[1] - uv[1]).abs() < 1e-3, "{hit:?} {uv:?}");
                    }
                    (None, None) => {}
                    // Only the rim can disagree by rounding.
                    (hit, uv) => assert!(
                        hit.map_or(uv.unwrap(), |hit| hit.uv)
                            .iter()
                            .any(|t| t.min(1. - t) < 1e-3),
                        "{hit:?} {uv:?}"
                    ),
                }
            }
        }
        assert!(hits > 40, "{hits}");
    }

    #[test]
    fn plane_size_repeats_the_material_and_widens_the_rectangle() {
        let (mut plane, mut view) = strip_view(top_down());
        view.setup = PreviewSetup {
            plane_size: 4.0,
            ..PreviewSetup::default()
        };
        plane = PlaneView::new(
            &view,
            Extent::new(512, 2048).unwrap(),
            plane.rect,
            plane.camera,
        )
        .unwrap();
        assert_eq!(plane.scale, [0.5, 1.0, 2.0]);
        assert_eq!(plane.repeat(), 2.0);
        let pos = plane.screen(plane.point([0.75, 0.25])).unwrap();
        let hit = plane.hit(pos).unwrap();
        assert!((hit.plane_uv[0] - 0.75).abs() < 1e-3 && (hit.plane_uv[1] - 0.25).abs() < 1e-3);
        assert!((hit.uv[0] - 0.5).abs() < 2e-3 && (hit.uv[1] - 0.5).abs() < 2e-3);
    }

    #[test]
    fn segments_clip_at_the_near_plane() {
        let (plane, _) = strip_view(Camera {
            pitch: 0.05,
            distance: 0.3,
            ..Camera::default()
        });
        let behind = [0.0, 0.0, 5.0];
        let ahead = [0.0, 0.0, -5.0];
        assert_eq!(plane.screen(behind), None);
        let [a, b] = plane.segment(behind, ahead).unwrap();
        assert!(a.x.is_finite() && a.y.is_finite() && b.x.is_finite());
        assert_eq!(plane.segment(behind, [0.0, 0.0, 6.0]), None);
    }
}
