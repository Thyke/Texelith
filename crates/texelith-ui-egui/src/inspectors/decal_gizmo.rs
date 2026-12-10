use crate::{
    command_adapter::UiAction,
    controls::Controls,
    theme,
    workspace::layers::{self, Decal},
};
use egui::{CursorIcon, Pos2, Rect, Stroke, Vec2, vec2};
use texelith_core::{
    CommandRequest, GestureId, NodeId, ParameterAddress, ParameterId, ParameterValue, Tiles,
};

const CORNERS: [Vec2; 4] = [
    Vec2::new(-1., -1.),
    Vec2::new(1., -1.),
    Vec2::new(1., 1.),
    Vec2::new(-1., 1.),
];

#[derive(Clone, Copy)]
enum Handle {
    Move,
    Corner(Vec2),
    Rotate,
}

#[derive(Clone, Copy)]
struct Tile {
    rect: Rect,
    turns: u32,
}

impl Tile {
    fn under_pointer(rect: Rect, pointer: Option<Pos2>, tiles: Tiles) -> Self {
        let count = tiles.count.max(1);
        let size = rect.size() / count as f32;
        let cell = pointer.filter(|&p| rect.contains(p)).map_or([0; 2], |p| {
            let tile = (p - rect.min) / size;
            [tile.x, tile.y].map(|i| (i as u32).min(count - 1))
        });
        Self {
            rect: Rect::from_min_size(rect.min + vec2(cell[0] as f32, cell[1] as f32) * size, size),
            turns: if tiles.random_rotation {
                texelith_gpu::compare::quarter_turn(cell, tiles.seed)
            } else {
                0
            },
        }
    }

    fn screen(self, uv: Vec2) -> Pos2 {
        let mut offset = uv - Vec2::splat(0.5);
        for _ in 0..self.turns {
            offset = vec2(offset.y, -offset.x);
        }
        self.rect.min + (offset + Vec2::splat(0.5)) * self.rect.size()
    }

    fn uv(self, screen: Pos2) -> Vec2 {
        (screen - self.rect.min) / self.rect.size()
    }
}

#[derive(Clone, Copy)]
struct Transform {
    center: Vec2,
    size: Vec2,
    angle: f32,
}

impl From<Decal<'_>> for Transform {
    fn from(decal: Decal<'_>) -> Self {
        Self {
            center: Vec2::from(decal.center),
            size: Vec2::from(decal.size),
            angle: decal.rotation,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Drag {
    node: NodeId,
    gesture: GestureId,
    handle: Handle,
    tile: Tile,
    start: Vec2,
    initial: Transform,
    center_offset: Vec2,
}

impl Drag {
    fn transform(self, pos: Pos2, modifiers: egui::Modifiers) -> Transform {
        let initial = self.initial;
        let pointer = self.tile.uv(pos);
        let delta = pointer - self.start;
        if delta == Vec2::ZERO {
            return initial;
        }
        let mut result = initial;
        match self.handle {
            Handle::Move => result.center += delta,
            Handle::Corner(sign) => {
                let half = initial.size * sign / 2.;
                let factor = if modifiers.alt { 2. } else { 1. };
                let offset = rotate(delta, -initial.angle) * factor;
                let range = layers::decal_float_range(ParameterId::DecalWidth);
                result.size = if modifiers.shift {
                    let size = initial.size + offset * sign;
                    vec2(
                        size.x.clamp(*range.start(), *range.end()),
                        size.y.clamp(*range.start(), *range.end()),
                    )
                } else {
                    // Project the pointer onto the original diagonal to keep the aspect ratio.
                    let diagonal = 2. * half;
                    let axis = diagonal / initial.size.max_elem();
                    let amount = initial.size.max_elem() + offset.dot(axis) / axis.length_sq();
                    let ratio = initial.size / initial.size.max_elem();
                    let size = ratio * amount.clamp(0., *range.end());
                    vec2(size.x.max(*range.start()), size.y.max(*range.start()))
                };
                if !modifiers.alt {
                    result.center +=
                        rotate((result.size - initial.size) * sign / 2., initial.angle);
                }
            }
            Handle::Rotate => {
                let center = initial.center + self.center_offset;
                let from = self.start - center;
                let to = pointer - center;
                if to != Vec2::ZERO {
                    result.angle += (from.x * to.y - from.y * to.x).atan2(from.dot(to));
                }
                if modifiers.shift {
                    let step = 15_f32.to_radians();
                    result.angle = (result.angle / step).round() * step;
                }
                let pi = std::f32::consts::PI;
                if !(-pi..pi).contains(&result.angle) {
                    result.angle = (result.angle + pi).rem_euclid(2. * pi) - pi;
                }
            }
        }
        result
    }
}

fn rotate(v: Vec2, angle: f32) -> Vec2 {
    let (sin, cos) = angle.sin_cos();
    vec2(cos * v.x - sin * v.y, sin * v.x + cos * v.y)
}

struct BoxShape {
    center: Pos2,
    corners: [Pos2; 4],
    top: Pos2,
    rotate_handle: Pos2,
}

impl BoxShape {
    fn new(tile: Tile, transform: Transform, center: Vec2) -> Self {
        let corners = CORNERS
            .map(|sign| tile.screen(center + rotate(sign * transform.size / 2., transform.angle)));
        let center = tile.screen(center);
        let top = corners[0].lerp(corners[1], 0.5);
        let outward = (top - center).normalized();
        Self {
            center,
            corners,
            top,
            rotate_handle: top + outward * 24.,
        }
    }

    fn hit(&self, pos: Pos2) -> Option<Handle> {
        if pos.distance(self.rotate_handle) <= 9. {
            return Some(Handle::Rotate);
        }
        for (index, corner) in self.corners.into_iter().enumerate() {
            if pos.distance(corner) <= 8. {
                return Some(Handle::Corner(CORNERS[index]));
            }
        }
        (self.corners[0] != self.corners[2]
            && self.edges().all(|[a, b]| {
                let edge = b - a;
                let point = pos - a;
                edge.x * point.y >= edge.y * point.x
            }))
        .then_some(Handle::Move)
    }

    fn edges(&self) -> impl Iterator<Item = [Pos2; 2]> + '_ {
        self.corners
            .iter()
            .copied()
            .zip(self.corners.iter().copied().cycle().skip(1))
            .map(|(a, b)| [a, b])
    }

    fn draw(&self, painter: &egui::Painter) {
        let accent = Stroke::new(1.5, theme::ACCENT);
        for [a, b] in self.edges() {
            painter.line_segment([a, b], accent);
        }
        let mut inner: Vec<_> = self
            .corners
            .iter()
            .map(|&corner| {
                let to_center = self.center - corner;
                corner + to_center.normalized() * to_center.length().min(4.)
            })
            .collect();
        inner.push(inner[0]);
        painter.extend(egui::Shape::dashed_line(
            &inner,
            Stroke::new(1., theme::TEXT.gamma_multiply(0.55)),
            4.,
            3.,
        ));
        painter.line_segment([self.top, self.rotate_handle], accent);
        painter.circle(self.rotate_handle, 5., theme::BACKGROUND, accent);
        for point in self.corners {
            painter.rect(
                Rect::from_center_size(point, Vec2::splat(8.)),
                0.,
                theme::ACCENT,
                Stroke::new(1., theme::TEXT),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn cursor(&self, handle: Handle, dragging: bool) -> CursorIcon {
        match handle {
            Handle::Move => CursorIcon::Move,
            Handle::Rotate if dragging => CursorIcon::Grabbing,
            Handle::Rotate => CursorIcon::Grab,
            Handle::Corner(sign) => {
                let index = CORNERS.iter().position(|&corner| corner == sign).unwrap();
                let diagonal = self.corners[index] - self.center;
                if diagonal.x * diagonal.y >= 0. {
                    CursorIcon::ResizeNwSe
                } else {
                    CursorIcon::ResizeNeSw
                }
            }
        }
    }
}

impl Controls {
    pub(crate) fn decal_viewport_gestures(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if rect.width() <= 0. || rect.height() <= 0. {
            return;
        }
        let Some(node) = self.session.view_state().selected_layer else {
            return;
        };
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let Some(decal) = layers::decal(&snapshot.graph, node) else {
            return;
        };
        let transform = Transform::from(decal);
        let tiles = self.session.view_state().tiles;
        let (pos, focused, escape, pressed, down, released, space, modifiers) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.focused,
                i.key_pressed(egui::Key::Escape),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.key_down(egui::Key::Space),
                i.modifiers,
            )
        });
        let gesture = self.session.history().active_gesture;
        let drag = self
            .inspectors
            .decal_drag
            .filter(|drag| drag.node == node && gesture == Some(drag.gesture));
        self.inspectors.decal_drag = drag;
        let pointer = pos.filter(|&p| ui.clip_rect().contains(p));
        let tile = drag.map_or_else(
            || Tile::under_pointer(rect, pointer, tiles),
            |drag| drag.tile,
        );
        let center = if let Some(drag) = drag {
            transform.center + drag.center_offset
        } else if decal.wrap {
            vec2(
                transform.center.x.rem_euclid(1.),
                transform.center.y.rem_euclid(1.),
            )
        } else {
            transform.center
        };
        let clip = if decal.wrap {
            ui.clip_rect()
        } else {
            ui.clip_rect().intersect(tile.rect)
        };
        let shape = (center - Vec2::splat(0.5)).abs().max_elem() <= 16.;
        let shape = shape.then(|| BoxShape::new(tile, transform, center));
        if let Some(shape) = &shape {
            shape.draw(&ui.painter().with_clip_rect(clip));
        }
        if self.scripted || !focused || escape {
            return;
        }
        let hit = pointer
            .filter(|&p| clip.contains(p))
            .and_then(|p| shape.as_ref()?.hit(p));
        let interactive = shape
            .as_ref()
            .filter(|_| decal.wrap)
            .map_or(rect, |shape| {
                let mut bounds = Rect::from_points(&shape.corners);
                bounds.extend_with(shape.rotate_handle);
                rect.union(bounds.expand(9.))
            })
            .intersect(ui.clip_rect());
        let response = ui.interact(
            interactive,
            ui.scope_id().with("decal-canvas"),
            egui::Sense::click_and_drag(),
        );
        if let Some(drag) = drag {
            if let Some(shape) = &shape {
                ui.ctx().set_cursor_icon(shape.cursor(drag.handle, true));
            }
            if (down || released)
                && let Some(pos) = pos
            {
                self.update_decal_drag(
                    node,
                    drag.gesture,
                    transform,
                    drag.transform(pos, modifiers),
                );
            }
            if released || !down {
                self.inspectors.decal_drag = None;
                self.action(UiAction::DragRelease);
            }
            return;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            self.preview.zoom = (self.preview.zoom * (scroll * 0.002).exp()).clamp(25., 400.);
            if let Some(handle) = hit
                && !tiles.random_rotation
                && !space
                && let Some(shape) = &shape
            {
                ui.ctx().set_cursor_icon(shape.cursor(handle, false));
                if pressed
                    && gesture.is_none()
                    && let Some(pos) = pointer
                {
                    let parameter = match handle {
                        Handle::Move => ParameterId::DecalCenterX,
                        Handle::Corner(_) => ParameterId::DecalWidth,
                        Handle::Rotate => ParameterId::DecalRotation,
                    };
                    self.action(UiAction::DragBegin {
                        address: ParameterAddress { node, parameter },
                    });
                    if let Some(gesture) = self.session.history().active_gesture {
                        self.inspectors.decal_drag = Some(Drag {
                            node,
                            gesture,
                            handle,
                            tile,
                            start: tile.uv(pos),
                            initial: transform,
                            center_offset: center - transform.center,
                        });
                    }
                    return;
                }
            }
        }
        if response.dragged() {
            self.preview.pan += ui.input(|i| i.pointer.delta());
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    fn update_decal_drag(
        &mut self,
        node: NodeId,
        gesture: GestureId,
        current: Transform,
        next: Transform,
    ) {
        for (parameter, before, after) in [
            (ParameterId::DecalCenterX, current.center.x, next.center.x),
            (ParameterId::DecalCenterY, current.center.y, next.center.y),
            (ParameterId::DecalWidth, current.size.x, next.size.x),
            (ParameterId::DecalHeight, current.size.y, next.size.y),
            (ParameterId::DecalRotation, current.angle, next.angle),
        ] {
            if before != after {
                self.action(UiAction::Request(CommandRequest::SetParameter {
                    address: ParameterAddress { node, parameter },
                    value: ParameterValue::Float(after),
                    gesture: Some(gesture),
                }));
            }
        }
    }
}
