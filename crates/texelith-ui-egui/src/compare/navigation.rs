use egui::{PointerButton, Pos2, Response, Ui, Vec2};
use std::{sync::mpsc::TryRecvError, time::Duration};
use texelith_core::Camera;
use texelith_gpu::viewport_resources::DepthRead;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    Orbit,
    Dolly,
    Pan,
}

fn gesture(button: PointerButton, alt: bool) -> Option<Gesture> {
    match (button, alt) {
        (PointerButton::Primary, true) => Some(Gesture::Orbit),
        (PointerButton::Secondary, true) => Some(Gesture::Dolly),
        (PointerButton::Middle, _) => Some(Gesture::Pan),
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct Navigation {
    pivot: Option<[f32; 3]>,
    drag: Option<(PointerButton, Gesture, Pos2)>,
    depth: Option<DepthRead>,
    deferred: Vec2,
    waiting_for: Option<Gesture>,
    wheel_at: Option<f64>,
    moving_until: f64,
    pub moving: bool,
}

impl Navigation {
    pub fn track(
        &mut self,
        ui: &Ui,
        response: &Response,
        mut camera: Camera,
        fov: f32,
        mut pick: impl FnMut([f32; 2]) -> Option<DepthRead>,
    ) -> Option<Camera> {
        let original = camera;
        let now = ui.input(|i| i.time);
        let hover = response.contains_pointer();
        let rect = response.rect;
        let size = rect.size().max(Vec2::splat(1.));
        let mut pick_at = |pos: Pos2| {
            let uv = (pos - rect.min) / size;
            pick([uv.x, uv.y])
        };
        let (press, position, focus, scroll) = ui.input(|i| {
            let press = i.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers,
                } if hover && rect.contains(*pos) => {
                    gesture(*button, modifiers.alt).map(|mode| (*button, mode, *pos))
                }
                _ => None,
            });
            (
                press,
                i.pointer.interact_pos(),
                i.focused,
                i.smooth_scroll_delta.y,
            )
        });
        if !focus {
            self.drag = None;
            self.depth = None;
            self.deferred = Vec2::ZERO;
            self.waiting_for = None;
            self.wheel_at = None;
            self.moving = false;
            return None;
        }
        if let Some((button, mode, pos)) = press
            && self.drag.is_none()
        {
            self.drag = Some((button, mode, pos));
            self.depth = (mode != Gesture::Pan).then(|| pick_at(pos)).flatten();
            self.waiting_for = self.depth.as_ref().map(|_| mode);
            self.deferred = Vec2::ZERO;
            self.wheel_at = None;
        }
        let command = if let Some((button, mode, last)) = self.drag {
            let pos = position.unwrap_or(last);
            self.drag = ui
                .input(|i| i.pointer.button_down(button))
                .then_some((button, mode, pos));
            let delta = pos - last;
            let delta = if mode == Gesture::Dolly {
                egui::vec2(0., -delta.y * 3.)
            } else {
                delta
            };
            Some((mode, delta))
        } else if hover && scroll != 0. {
            if self.wheel_at.is_none_or(|last| now - last > 0.14) && self.depth.is_none() {
                self.depth = position.and_then(&mut pick_at);
                self.waiting_for = self.depth.as_ref().map(|_| Gesture::Dolly);
            }
            self.wheel_at = Some(now);
            Some((Gesture::Dolly, egui::vec2(0., scroll)))
        } else {
            None
        };
        if let Some((mode, delta)) = command
            && delta != Vec2::ZERO
        {
            self.moving_until = now + 0.14;
            if self.waiting_for == Some(mode) {
                self.deferred += delta;
            } else {
                camera = self.apply(camera, mode, delta, fov, size.y);
            }
        }
        if let Some(depth) = &self.depth {
            match depth.try_recv() {
                Ok(point) => {
                    if let Some(point) = point {
                        self.pivot = Some(point);
                    }
                    self.depth = None;
                }
                Err(TryRecvError::Disconnected) => self.depth = None,
                Err(TryRecvError::Empty) => {
                    ui.ctx().request_repaint_after(Duration::from_millis(4));
                }
            }
            if self.depth.is_none()
                && let Some(mode) = self.waiting_for.take()
            {
                let delta = std::mem::take(&mut self.deferred);
                if delta != Vec2::ZERO {
                    camera = self.apply(camera, mode, delta, fov, size.y);
                }
            }
        }
        self.moving = now < self.moving_until;
        if self.moving {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(self.moving_until - now));
        }
        (camera != original).then_some(camera)
    }

    fn apply(
        &mut self,
        mut camera: Camera,
        mode: Gesture,
        delta: Vec2,
        fov: f32,
        height: f32,
    ) -> Camera {
        let pivot = self.pivot.unwrap_or(camera.target);
        match mode {
            Gesture::Orbit => orbit(camera, pivot, delta),
            Gesture::Dolly => dolly(camera, pivot, delta.y),
            Gesture::Pan => {
                let [right, up, _] = basis(camera);
                let units_per_point =
                    2. * camera.distance * (fov.to_radians() * 0.5).tan() / height;
                let offset = std::array::from_fn::<_, 3, _>(|i| {
                    (-delta.x * right[i] + delta.y * up[i]) * units_per_point
                });
                camera.target = std::array::from_fn(|i| camera.target[i] + offset[i]);
                self.pivot = Some(std::array::from_fn(|i| pivot[i] + offset[i]));
                camera
            }
        }
    }
}

fn basis(camera: Camera) -> [[f32; 3]; 3] {
    let (s, c) = camera.yaw.sin_cos();
    let (t, u) = camera.pitch.clamp(-1.56, 1.56).sin_cos();
    [[c, 0., -s], [-s * t, u, -c * t], [s * u, t, c * u]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn orbit(mut camera: Camera, pivot: [f32; 3], delta: Vec2) -> Camera {
    let offset = std::array::from_fn(|i| camera.target[i] - pivot[i]);
    let local = basis(camera).map(|axis| dot(offset, axis));
    camera.yaw = (camera.yaw + delta.x * 0.008).rem_euclid(std::f32::consts::TAU);
    camera.pitch = (camera.pitch + delta.y * 0.008).clamp(-1.55, 1.55);
    let axes = basis(camera);
    camera.target =
        std::array::from_fn(|i| pivot[i] + (0..3).map(|j| local[j] * axes[j][i]).sum::<f32>());
    camera
}

fn dolly(mut camera: Camera, pivot: [f32; 3], scroll: f32) -> Camera {
    let back = basis(camera)[2];
    let eye = std::array::from_fn::<_, 3, _>(|i| camera.target[i] + back[i] * camera.distance);
    let offset = std::array::from_fn(|i| eye[i] - pivot[i]);
    let depth = dot(offset, back);
    if depth <= 0.0 {
        return camera;
    }
    let next_depth = (depth * (-scroll * 0.003).exp()).clamp(0.02, 100.0_f32.max(depth));
    let ratio = next_depth / depth;
    let distance = (camera.distance * ratio).clamp(0.01, 100.);
    camera.target = std::array::from_fn(|i| pivot[i] + offset[i] * ratio - back[i] * distance);
    camera.distance = distance;
    camera
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected(camera: Camera, pivot: [f32; 3]) -> [f32; 2] {
        let [right, up, back] = basis(camera);
        let view = std::array::from_fn(|i| pivot[i] - camera.target[i] - back[i] * camera.distance);
        let depth = -dot(view, back);
        [dot(view, right) / depth, dot(view, up) / depth]
    }

    #[test]
    fn orbit_preserves_an_off_center_pivots_screen_position() {
        let camera = Camera {
            yaw: 0.6,
            pitch: -0.2,
            ..Default::default()
        };
        let pivot = [0.4, -0.3, 0.6];
        let before = projected(camera, pivot);
        let after = projected(orbit(camera, pivot, egui::vec2(65., 50.)), pivot);
        for (a, b) in before.into_iter().zip(after) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn dolly_approaches_without_crossing_and_pan_translates_the_pivot() {
        let mut camera = Camera::default();
        let pivot = [0.4, 0.2, 0.3];
        let before = projected(camera, pivot);
        for _ in 0..30 {
            camera = dolly(camera, pivot, 70.);
        }
        let eye_z = camera.target[2] + camera.distance;
        assert!((eye_z - pivot[2] - 0.02).abs() < 1e-5);
        let retreated = dolly(camera, pivot, -120.);
        assert!(retreated.target[2] + retreated.distance > eye_z);
        let after = projected(camera, pivot);
        for (a, b) in before.into_iter().zip(after) {
            assert!((a - b).abs() < 1e-5);
        }
        let mut navigation = Navigation {
            pivot: Some(pivot),
            ..Default::default()
        };
        let panned = navigation.apply(camera, Gesture::Pan, egui::vec2(8., 10.), 50., 320.);
        let after_pan = projected(panned, navigation.pivot.unwrap());
        for (a, b) in after.into_iter().zip(after_pan) {
            assert!((a - b).abs() < 1e-5);
        }
        assert_ne!(navigation.pivot, Some(pivot));
    }
}
