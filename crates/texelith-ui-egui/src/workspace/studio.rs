//! Original Texelith line icons, distributed under the workspace MIT license.
//! Geometry uses stack arrays; no font, image decoding or per-frame icon allocation.
use egui::{Color32, Response, Sense, Stroke, Ui, Vec2, vec2};

use crate::theme as tokens;

pub(crate) fn paint_logo(ui: &Ui, rect: egui::Rect) {
    let center = rect.center();
    let points = [
        [0., -12.],
        [11., -6.],
        [11., 6.],
        [0., 12.],
        [-11., 6.],
        [-11., -6.],
    ]
    .map(|p| center + Vec2::from(p) * (rect.height() / (tokens::XL + tokens::SM)));
    ui.painter().add(egui::Shape::convex_polygon(
        points.to_vec(),
        tokens::ACCENT,
        Stroke::NONE,
    ));
    for point in [points[0], points[2], points[4]] {
        ui.painter().line_segment(
            [center, point],
            Stroke::new(tokens::ICON_STROKE, tokens::BACKGROUND),
        );
    }
}

pub(super) fn paint_round_texture(
    painter: &egui::Painter,
    texture: egui::TextureId,
    rect: egui::Rect,
) {
    let mut mesh = egui::Mesh::with_texture(texture);
    mesh.add_triangle(0, 1, 2);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.center(),
        uv: egui::pos2(0.5, 0.5),
        color: Color32::WHITE,
    });
    const SIDES: u32 = 64;
    for index in 0..=SIDES {
        let angle = index as f32 / SIDES as f32 * std::f32::consts::TAU;
        let (y, x) = angle.sin_cos();
        let point = vec2(x, y) * 0.5;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.center() + point * rect.size(),
            uv: egui::pos2(0.5 + point.x, 0.5 + point.y),
            color: Color32::WHITE,
        });
        if index >= 2 {
            mesh.add_triangle(0, index, index + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

#[derive(Clone, Copy)]
#[allow(dead_code)] // Shared original icon vocabulary; menus currently use text.
pub(crate) enum Icon {
    Image,
    Layers,
    Folder,
    Save,
    Undo,
    Redo,
    Search,
    Settings,
    Eye,
    Lock,
    Pan,
    Fit,
    Orbit,
    ZoomIn,
    ZoomOut,
    Light,
    Duplicate,
    Delete,
    More,
    Export,
    Batch,
    Brush,
    Clone,
    Eraser,
    Select,
    Fill,
    Cube,
    Transform,
    Seamless,
    FixSeams,
    MatchEdges,
    Heatmap,
    View,
    Mask,
    Chevron,
}

pub(crate) fn small_button(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    sized_button(ui, icon, label, active, ButtonSize::Small)
}

pub(crate) fn tool_button(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    sized_button(ui, icon, label, active, ButtonSize::Tool)
}

#[derive(Clone, Copy)]
enum ButtonSize {
    Small,
    Tool,
}

fn sized_button(ui: &mut Ui, icon: Icon, label: &str, active: bool, kind: ButtonSize) -> Response {
    let size = match kind {
        ButtonSize::Small => 22.,
        ButtonSize::Tool => 44.,
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let visuals = ui.style().interact(&response);
    let rail = matches!(kind, ButtonSize::Tool);
    let selected_tool = active && rail;
    let fill = if selected_tool {
        tokens::ACCENT
    } else if active {
        tokens::HOVER
    } else if response.hovered() || response.has_focus() {
        visuals.bg_fill
    } else {
        tokens::PANEL
    };
    ui.painter().rect(
        rect,
        tokens::RADIUS,
        fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            tokens::RADIUS,
            Stroke::new(1.5, tokens::TEXT),
            egui::StrokeKind::Inside,
        );
    }
    let color = if selected_tool {
        tokens::ON_ACCENT
    } else if !active && matches!(icon, Icon::Eye) {
        tokens::SECONDARY
    } else {
        visuals.fg_stroke.color
    };
    let icon_size = if rail {
        tokens::TOOL_ICON
    } else {
        tokens::ICON
    };
    let center = rect.min + Vec2::splat(size / 2.);
    paint_icon(ui, icon, center, icon_size, color);
    if matches!(icon, Icon::Eye) && !active {
        let half = tokens::ICON / 2.;
        ui.painter().line_segment(
            [center + vec2(-half, half), center + vec2(half, -half)],
            Stroke::new(tokens::ICON_STROKE, color),
        );
    }
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) fn paint_icon(ui: &Ui, icon: Icon, center: egui::Pos2, size: f32, color: Color32) {
    let scale = size / tokens::ICON;
    let origin = center - Vec2::splat(size / 2.);
    let point = |xy: [f32; 2]| origin + Vec2::from(xy) * scale;
    let stroke = Stroke::new(tokens::ICON_STROKE, color);
    let line = |a, b| {
        let ends = [point(a), point(b)];
        ui.painter().line_segment(ends, stroke);
        for end in ends {
            ui.painter().circle_filled(end, stroke.width / 2., color);
        }
    };
    let curve = |points: [[f32; 2]; 4]| {
        ui.painter()
            .add(egui::epaint::CubicBezierShape::from_points_stroke(
                points.map(point),
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
    };
    let box_at = |a: [f32; 2], b: [f32; 2]| {
        ui.painter().rect_stroke(
            egui::Rect::from_min_max(point(a), point(b)),
            2,
            stroke,
            egui::StrokeKind::Inside,
        );
    };
    match icon {
        Icon::Layers => {
            let top = [[0., 5.], [8., 1.], [16., 5.], [8., 9.], [0., 5.]];
            for pair in top.windows(2) {
                line(pair[0], pair[1]);
            }
            for y in [8., 11.] {
                line([0., y], [8., y + 4.]);
                line([8., y + 4.], [16., y]);
            }
        }
        Icon::Image => {
            box_at([0., 1.], [16., 15.]);
            line([1., 13.], [6., 8.]);
            line([6., 8.], [10., 12.]);
            line([10., 12.], [14., 7.]);
            ui.painter()
                .circle_filled(point([5., 5.]), 1.5 * scale, stroke.color);
        }
        Icon::Transform => {
            box_at([2., 2.], [14., 14.]);
            for [x, y] in [[2., 2.], [14., 2.], [14., 14.], [2., 14.]] {
                let handle = egui::Rect::from_center_size(point([x, y]), Vec2::splat(4. * scale));
                ui.painter().rect_filled(handle, 0., color);
            }
        }
        Icon::Folder => {
            box_at([0., 4.], [16., 15.]);
            line([0., 4.], [0., 1.]);
            line([0., 1.], [6., 1.]);
            line([6., 1.], [9., 4.]);
        }
        Icon::Save => {
            box_at([1., 0.], [15., 16.]);
            box_at([4., 0.], [12., 6.]);
            box_at([4., 10.], [12., 16.]);
        }
        Icon::Undo | Icon::Redo => {
            let flip = matches!(icon, Icon::Redo);
            let x = |v| if flip { 16. - v } else { v };
            line([x(1.), 5.], [x(11.), 5.]);
            line([x(11.), 5.], [x(15.), 9.]);
            line([x(15.), 9.], [x(15.), 14.]);
            line([x(1.), 5.], [x(5.), 1.]);
            line([x(1.), 5.], [x(5.), 9.]);
        }
        Icon::ZoomIn | Icon::ZoomOut | Icon::Search => {
            ui.painter()
                .circle_stroke(point([6., 6.]), 5. * scale, stroke);
            line([10., 10.], [16., 16.]);
            if !matches!(icon, Icon::Search) {
                line([3., 6.], [9., 6.]);
            }
            if matches!(icon, Icon::ZoomIn) {
                line([6., 3.], [6., 9.]);
            }
        }
        Icon::Settings | Icon::Orbit => {
            ui.painter()
                .circle_stroke(point([8., 8.]), 6. * scale, stroke);
            if matches!(icon, Icon::Settings) {
                ui.painter()
                    .circle_stroke(point([8., 8.]), 2. * scale, stroke);
            } else {
                line([2., 2.], [2., 7.]);
                line([2., 2.], [7., 2.]);
            }
        }
        Icon::Chevron => {
            line([4., 6.], [8., 10.]);
            line([8., 10.], [12., 6.]);
        }
        Icon::View => {
            box_at([1., 2.], [15., 14.]);
            line([8., 2.], [8., 14.]);
        }
        Icon::Mask => {
            box_at([1., 2.], [15., 14.]);
            ui.painter()
                .circle_filled(point([8., 8.]), 3.5 * scale, color);
        }
        Icon::Seamless => {
            line([2., 5.], [14., 5.]);
            line([11., 2.], [14., 5.]);
            line([2., 11.], [14., 11.]);
            line([2., 11.], [5., 14.]);
        }
        Icon::FixSeams => {
            line([8., 1.], [8., 15.]);
            for y in [4., 8., 12.] {
                line([4., y + 1.], [12., y - 1.]);
            }
        }
        Icon::MatchEdges => {
            box_at([1., 3.], [6., 13.]);
            box_at([10., 3.], [15., 13.]);
            line([6., 8.], [10., 8.]);
        }
        Icon::Heatmap => {
            box_at([1., 1.], [15., 15.]);
            curve([[2., 11.], [7., 11.], [9., 4.], [14., 4.]]);
            curve([[2., 14.], [9., 14.], [10., 8.], [14., 8.]]);
        }
        Icon::Eye => {
            for y in [0., 16.] {
                curve([[0., 8.], [5., y], [11., y], [16., 8.]]);
            }
            ui.painter()
                .circle_stroke(point([8., 8.]), 2.5 * scale, stroke);
        }
        Icon::Lock => {
            box_at([2., 7.], [14., 16.]);
            curve([[4., 7.], [4., -1.], [12., -1.], [12., 7.]]);
            line([8., 10.], [8., 12.]);
        }
        Icon::Pan => {
            for (a, b) in [
                ([8., 0.], [8., 16.]),
                ([0., 8.], [16., 8.]),
                ([8., 0.], [5., 3.]),
                ([8., 0.], [11., 3.]),
                ([0., 8.], [3., 5.]),
                ([16., 8.], [13., 11.]),
            ] {
                line(a, b);
            }
        }
        Icon::Fit => {
            for (a, b) in [
                ([0., 6.], [0., 0.]),
                ([0., 0.], [6., 0.]),
                ([10., 0.], [16., 0.]),
                ([16., 0.], [16., 6.]),
                ([16., 10.], [16., 16.]),
                ([16., 16.], [10., 16.]),
                ([6., 16.], [0., 16.]),
                ([0., 16.], [0., 10.]),
            ] {
                line(a, b);
            }
        }
        Icon::Batch => {
            box_at([0., 4.], [12., 16.]);
            line([4., 0.], [16., 0.]);
            line([16., 0.], [16., 12.]);
        }
        Icon::Export => {
            line([8., 12.], [8., 0.]);
            line([8., 0.], [3., 5.]);
            line([8., 0.], [13., 5.]);
            line([0., 8.], [0., 16.]);
            line([0., 16.], [16., 16.]);
            line([16., 16.], [16., 8.]);
        }
        Icon::Brush => {
            line([6., 10.], [14., 1.]);
            line([8., 12.], [16., 3.]);
            line([14., 1.], [16., 3.]);
            line([6., 10.], [8., 12.]);
            curve([[6., 10.], [2., 9.], [3., 14.], [0., 15.]]);
            curve([[0., 15.], [3., 16.], [7., 16.], [8., 12.]]);
        }
        Icon::Clone => {
            box_at([1., 12.], [15., 16.]);
            curve([[6., 7.], [1., -1.], [15., -1.], [10., 7.]]);
            curve([[6., 7.], [7., 8.], [6., 10.], [5., 12.]]);
            curve([[10., 7.], [9., 8.], [10., 10.], [11., 12.]]);
        }
        Icon::Eraser => {
            for (a, b) in [
                ([1., 10.], [10., 1.]),
                ([10., 1.], [16., 7.]),
                ([16., 7.], [7., 16.]),
                ([7., 16.], [1., 10.]),
                ([5., 6.], [11., 12.]),
            ] {
                line(a, b);
            }
        }
        Icon::Select => {
            let cursor = [
                [2., 1.],
                [2., 13.],
                [6., 10.],
                [9., 15.],
                [11., 14.],
                [8., 9.],
                [13., 9.],
                [2., 1.],
            ];
            for edge in cursor.windows(2) {
                line(edge[0], edge[1]);
            }
        }
        Icon::Fill => {
            let bucket = [[2., 8.], [7., 3.], [13., 9.], [8., 14.], [2., 8.]];
            for edge in bucket.windows(2) {
                line(edge[0], edge[1]);
            }
            line([4., 1.], [9., 6.]);
            line([3., 8.], [12., 8.]);
            ui.painter()
                .circle_filled(point([14., 13.]), 1.3 * scale, color);
        }
        Icon::Cube => {
            let corners = [
                [8., 1.],
                [15., 5.],
                [15., 11.],
                [8., 15.],
                [1., 11.],
                [1., 5.],
                [8., 1.],
            ];
            for edge in corners.windows(2) {
                line(edge[0], edge[1]);
            }
            for outer in [[1., 5.], [15., 5.], [8., 15.]] {
                line([8., 9.], outer);
            }
        }
        Icon::Light => {
            ui.painter()
                .circle_stroke(point([8., 8.]), 4. * scale, stroke);
            for (a, b) in [
                ([8., 0.], [8., 2.]),
                ([8., 14.], [8., 16.]),
                ([0., 8.], [2., 8.]),
                ([14., 8.], [16., 8.]),
                ([2., 2.], [3., 3.]),
                ([13., 13.], [14., 14.]),
                ([2., 14.], [3., 13.]),
                ([13., 3.], [14., 2.]),
            ] {
                line(a, b);
            }
        }
        Icon::Duplicate => {
            box_at([0., 4.], [12., 16.]);
            box_at([4., 0.], [16., 12.]);
        }
        Icon::Delete => {
            box_at([3., 4.], [13., 16.]);
            line([1., 3.], [15., 3.]);
            line([6., 0.], [10., 0.]);
            line([6., 7.], [6., 13.]);
            line([10., 7.], [10., 13.]);
        }
        Icon::More => {
            for y in [2., 8., 14.] {
                ui.painter()
                    .circle_filled(point([8., y]), 1.2 * scale, stroke.color);
            }
        }
    }
}

pub(crate) fn theme(ctx: &egui::Context) {
    tokens::apply(ctx);
}

#[cfg(test)]
#[path = "stability_tests.rs"]
mod stability_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{command_adapter::UiAction, controls::Controls};
    use texelith_core::*;

    fn material() -> Controls {
        let mut c = Controls::new_material();
        c.open_image("fixture.png".into());
        let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
            panic!("import");
        };
        c.complete_import(
            token,
            SourceDescriptor {
                content_hash: [4; 32],
                extent: Extent {
                    width: 2048,
                    height: 1024,
                },
                interpretation: InputInterpretation::SrgbPhoto,
            },
        )
        .unwrap();
        c
    }

    fn frame(c: &mut Controls, ctx: &egui::Context, size: [f32; 2], events: Vec<egui::Event>) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                c.show(ui);
                let center = crate::workspace::center_slot(ui, |ui| {
                    c.viewport_controls(ui);
                    ui.allocate_space(ui.available_size());
                });
                c.workspace.layout.center = Some(center.response.rect);
            },
        );
        output.textures_delta.clear();
    }

    #[test]
    fn imports_open_in_split_and_export_selection_controls_captured_channels() {
        let mut c = material();
        assert!(c.preview.split_view);
        assert_eq!(c.session.view_state().mode, ViewMode::ThreeD);
        let initial = c.session.snapshot().unwrap();
        c.workspace.export_maps = Some(
            crate::material_ui::MAPS
                .into_iter()
                .filter(|m| *m != MapKind::Ao)
                .collect(),
        );
        let plan = c.packing_plan().unwrap();
        assert_eq!(c.session.snapshot().unwrap().generation, initial.generation);
        assert!(plan.outputs.iter().flat_map(|o| &o.channels).all(|channel| !matches!(channel.source, ChannelSource::Map(r, _) if r.port == OutputPort::Ao)));
        let orm = plan.outputs.iter().find(|o| o.channels.iter().any(|channel| matches!(channel.source, ChannelSource::Map(r, _) if r.port == OutputPort::Roughness))).unwrap();
        assert_eq!(orm.channels[0].source, ChannelSource::Constant(1.));
        assert!(plan.outputs.iter().any(|o| o.channels.iter().any(|channel| matches!(channel.source, ChannelSource::Map(r, _) if r.port == OutputPort::Edge))));
        c.request_material_export().unwrap();
        c.workspace.export_maps = Some(Default::default());
        let effects = c.take_effects();
        let Effect::Export { plan: captured, .. } = &effects[0] else {
            panic!("material export");
        };
        assert_eq!(captured, &plan);
        assert!(
            c.request_material_export().is_err(),
            "empty map selection must reject export"
        );
        assert!(c.take_effects().is_empty());
    }

    #[test]
    fn studio_geometry_fits_all_sizes_states_and_locales() {
        for turkish in [false, true] {
            crate::material_ui::labels::set_turkish(turkish);
            for size in [[1600., 1000.], [1280., 800.], [960., 600.]] {
                for state in 0..5 {
                    let mut c = if state == 0 {
                        Controls::new_material()
                    } else {
                        material()
                    };
                    if state != 0 {
                        c.action(UiAction::Request(CommandRequest::SelectMap {
                            map: MapKind::Normal,
                        }));
                    }
                    if state >= 2 {
                        c.action(UiAction::Request(CommandRequest::SetMode {
                            mode: ViewMode::ThreeD,
                        }));
                    }
                    c.preview.split_view = state >= 3;
                    if state >= 3 {
                        let mode = if state == 4 {
                            WorkspaceMode::Export
                        } else {
                            WorkspaceMode::Paint
                        };
                        c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
                    }
                    let ctx = egui::Context::default();
                    theme(&ctx);
                    for _ in 0..4 {
                        frame(&mut c, &ctx, size, vec![]);
                    }
                    let layout = c.workspace_layout();
                    let bounds =
                        egui::Rect::from_min_size(egui::Pos2::ZERO, size.into()).expand(0.5);
                    for rect in [
                        layout.title_bar,
                        layout.title_bar_export,
                        layout.viewport_toolbar,
                        layout.view_bar,
                        layout.center,
                    ] {
                        assert!(
                            bounds.contains_rect(rect.unwrap()),
                            "{size:?}, state {state}, tr {turkish}: {rect:?}"
                        );
                    }
                    assert!(layout.center.unwrap().width() > 120.);
                    assert!(layout.center.unwrap().height() > 100.);
                    assert_eq!(layout.tool_rail.is_some(), state == 3);
                    assert_eq!(layout.export.is_some(), state == 4);
                    if let Some(rail) = layout.tool_rail {
                        assert!(bounds.contains_rect(rail));
                    }
                    if let Some(export) = layout.export {
                        assert!(
                            bounds.contains_rect(export)
                                && layout.center.unwrap().intersects(export)
                        );
                        assert!(export.contains_rect(layout.export_material.unwrap()));
                        assert!(
                            layout.export_options_area.unwrap().bottom()
                                <= layout.export_material.unwrap().top()
                        );
                    }
                    if let Some(inspector) = layout.inspector {
                        assert!(inspector.width() <= 470.);
                        assert!(inspector.left() >= layout.center.unwrap().right());
                        for (_, rects) in &c.inspectors.parameter_rects {
                            for rect in rects {
                                assert!(
                                    rect.left() >= inspector.left()
                                        && rect.right() <= inspector.right(),
                                    "slider row must fit: {rect:?} in {inspector:?}"
                                );
                            }
                        }
                    }
                    if let Some(maps) = layout.maps {
                        if let Some(dropdown) = layout.maps_toggle {
                            assert!(maps.contains_rect(dropdown));
                        } else {
                            assert_eq!(layout.cards.len(), 7);
                        }
                        for card in layout.cards.values() {
                            assert!(
                                card.select.top() >= maps.top()
                                    && card.select.bottom() <= maps.bottom(),
                                "{size:?} state {state}: {:?} in {maps:?}",
                                layout.cards
                            );
                            assert!(maps.contains_rect(card.select));
                        }
                    }
                }
            }
        }
        crate::material_ui::labels::set_turkish(false);
    }

    #[test]
    fn split_selection_preserves_camera_history_and_ab_captures() {
        let mut c = material();
        c.action(UiAction::Request(CommandRequest::CaptureA {}));
        let capture = c.session.view_state().capture_a;
        let camera = c.session.view_state().camera;
        assert_eq!(
            c.session.view_state().mesh,
            texelith_core::PreviewMesh::PreviewBall
        );
        assert_eq!(camera.yaw, 30_f32.to_radians());
        assert_eq!(camera.pitch, 20_f32.to_radians());
        assert_eq!(
            camera,
            crate::compare::reset_camera(&c.session.view_state().mesh)
        );
        let history = c.session.history().undo_entries;
        let generation = c.session.snapshot().unwrap().generation;
        let ctx = egui::Context::default();
        theme(&ctx);
        for _ in 0..3 {
            frame(&mut c, &ctx, [1280., 800.], vec![]);
        }
        for index in [2, 1, 0] {
            let pos = c.workspace.layout.mode_buttons[index].unwrap().center();
            for pressed in [true, false] {
                frame(
                    &mut c,
                    &ctx,
                    [1280., 800.],
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(c.preview.split_view, index == 2);
            assert_eq!(c.session.view_state().camera, camera);
            assert_eq!(c.session.view_state().capture_a, capture);
            assert_eq!(c.session.history().undo_entries, history);
            assert_eq!(c.session.snapshot().unwrap().generation, generation);
        }
    }

    #[test]
    fn wide_default_inspectors_and_compact_cards_fit_every_map() {
        for size in [[1600., 1000.], [1280., 800.]] {
            let mut c = material();
            let ctx = egui::Context::default();
            theme(&ctx);
            for map in crate::material_ui::MAPS {
                c.action(UiAction::Request(CommandRequest::SelectMap { map }));
                for _ in 0..4 {
                    frame(&mut c, &ctx, size, vec![]);
                }
                let inspector = c
                    .workspace
                    .layout
                    .inspector
                    .expect("wide inspector defaults open");
                let maps = c.workspace.layout.maps.unwrap();
                assert_eq!(c.workspace.layout.cards.len(), 7);
                for card in c.workspace.layout.cards.values() {
                    assert!(
                        maps.contains_rect(card.select),
                        "{map:?}: {:?} outside {maps:?}",
                        card.select
                    );
                }
                assert!(
                    !c.inspectors.parameter_rects.is_empty(),
                    "{map:?} key controls"
                );
                for (_, rects) in &c.inspectors.parameter_rects {
                    for rect in rects {
                        assert!(
                            inspector.contains_rect(*rect),
                            "{map:?}: {rect:?} outside {inspector:?}"
                        );
                    }
                }
            }
            let pos = c.workspace.layout.inspector_toggle.unwrap().center();
            for pressed in [true, false] {
                frame(
                    &mut c,
                    &ctx,
                    size,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            frame(&mut c, &ctx, [1600., 1000.], vec![]);
            assert_eq!(c.workspace.inspector_open, Some(false));
            assert!(
                c.workspace.layout.inspector.is_none(),
                "remember explicit close after resizing"
            );
        }
    }

    #[test]
    fn studio_snapshot_flags_require_a_destination_and_layers_are_opt_in() {
        use crate::startup::Config;
        assert!(!Config::default().debug_layers);
        assert!(Config::parse(["--studio-snapshots"].map(str::to_owned)).is_err());
        let config = Config::parse(
            [
                "--ui-snapshot",
                "target/evidence/T-147",
                "--studio-snapshots",
                "--debug-layers",
            ]
            .map(str::to_owned),
        )
        .unwrap();
        assert!(config.studio_snapshots && config.debug_layers);
        let fixed = Config::parse(
            [
                "--ui-snapshot",
                "out",
                "--studio-snapshots",
                "--studio-snapshot-size",
                "1280x800",
            ]
            .map(str::to_owned),
        )
        .unwrap();
        assert_eq!(fixed.studio_snapshot_size, Some([1280, 800]));
        assert_eq!(
            fixed.native_options().unwrap().viewport.inner_size,
            Some(egui::vec2(1280., 800.))
        );
        assert!(Config::parse(["--studio-snapshot-size", "1280x800"].map(str::to_owned)).is_err());
        assert!(
            Config::parse(
                [
                    "--ui-snapshot",
                    "out",
                    "--studio-snapshots",
                    "--studio-snapshot-size",
                    "123x456"
                ]
                .map(str::to_owned)
            )
            .is_err()
        );
    }
}
