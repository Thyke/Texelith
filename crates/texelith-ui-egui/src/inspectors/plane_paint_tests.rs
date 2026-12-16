//! The brush on the 3D Plane paints where the pointer meets the rectangle the
//! frame drew, in the document's own UVs.
use crate::{
    compare::plane::PlaneView, controls::Controls, inspectors::PaintTool, test_support::Studio,
    test_support::layers::compiled_paint,
};
use texelith_core::{Camera, Extent, PreviewMesh};

const SCREEN: egui::Vec2 = egui::vec2(1280., 720.);

fn gesture_frame(
    c: &mut Controls,
    ctx: &egui::Context,
    plane: PlaneView,
    events: Vec<egui::Event>,
) {
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
            events,
            ..Default::default()
        },
        |ui| {
            let response = ui.interact(
                plane.rect,
                ui.scope_id().with("plane-viewport"),
                egui::Sense::click_and_drag(),
            );
            // As the viewport does after showing a 3D frame.
            c.inspectors.plane = Some(plane);
            c.plane_paint_gestures(ui, &response);
        },
    );
    output.textures_delta.clear();
}

fn button(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

#[test]
fn a_stroke_on_a_4_to_1_plane_lands_at_the_uv_under_the_pointer() {
    let mut studio = Studio::new([SCREEN.x, SCREEN.y], 1.);
    let extent = Extent::new(2048, 512).unwrap();
    studio
        .controls
        .start_mix_at_extent(Some(crate::library::SOLIDS[0].1), extent);
    studio.settle();
    studio.controls.add_paint_layer();
    let c = &mut studio.controls;
    assert_eq!(c.active_paint_tool(), Some(PaintTool::Brush));
    assert_eq!(c.session.view_state().mesh, PreviewMesh::Plane);
    assert_eq!(c.plane_document_extent(), extent);
    let node = c.session.view_state().selected_layer.expect("paint layer");

    let rect = egui::Rect::from_min_size(egui::pos2(100., 80.), egui::vec2(800., 450.));
    let camera = Camera {
        yaw: 0.3,
        pitch: 0.8,
        distance: 2.6,
        ..Camera::default()
    };
    let projection = texelith_gpu::mesh_maps::projection_camera(
        camera,
        Extent::new(rect.width() as u32, rect.height() as u32).unwrap(),
    );
    let plane = PlaneView::new(c.session.view_state(), extent, rect, projection).unwrap();
    assert_eq!(plane.scale, [1.0, 1.0, 0.25]);
    let start = [0.3, 0.62];
    let end = [0.36, 0.4];
    let [from, to] = [start, end].map(|uv| plane.screen(plane.point(uv)).unwrap());

    let ctx = egui::Context::default();
    gesture_frame(c, &ctx, plane, vec![egui::Event::PointerMoved(from)]);
    gesture_frame(c, &ctx, plane, button(from, true));
    assert!(
        c.session.history().active_stroke.is_some(),
        "{}",
        c.messages.command
    );
    gesture_frame(c, &ctx, plane, vec![egui::Event::PointerMoved(to)]);
    gesture_frame(c, &ctx, plane, button(to, false));
    assert!(c.session.history().active_stroke.is_none());

    let snapshot = c.session.snapshot().unwrap();
    let layer = compiled_paint(&snapshot.graph, node).unwrap();
    assert_eq!(layer.strokes.len(), 1);
    let points = &layer.strokes[0].stroke.points;
    for (point, expected) in [(points[0], start), (*points.last().unwrap(), end)] {
        assert!(
            (point.uv[0] - expected[0]).abs() < 2e-3 && (point.uv[1] - expected[1]).abs() < 2e-3,
            "{:?} vs {expected:?}",
            point.uv
        );
    }

    // Beside the strip, where the old square plane was, nothing is painted.
    let half = PreviewMesh::PLANE_HALF_EXTENT;
    let beside = plane.screen([0.0, 0.0, 0.6 * half]).unwrap();
    assert!(rect.contains(beside));
    gesture_frame(c, &ctx, plane, vec![egui::Event::PointerMoved(beside)]);
    gesture_frame(c, &ctx, plane, button(beside, true));
    gesture_frame(c, &ctx, plane, button(beside, false));
    let snapshot = c.session.snapshot().unwrap();
    assert_eq!(
        compiled_paint(&snapshot.graph, node).unwrap().strokes.len(),
        1
    );
}
