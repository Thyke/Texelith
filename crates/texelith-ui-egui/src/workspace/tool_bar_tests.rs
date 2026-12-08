use super::*;
use crate::inspectors::{PaintPhase, PaintTool};
use texelith_core::{PaintValues, WorkspaceMode};

#[test]
fn tool_options_follow_tool_and_channel_toggles_feed_the_next_stroke() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.settle();
    assert_eq!(studio.layout().brush_sliders, [None; 3]);
    studio.controls.add_paint_layer();
    let initial = studio.controls.inspectors.paint.values();
    assert!(initial.color.is_some());
    assert_eq!(
        initial,
        PaintValues {
            color: initial.color,
            ..Default::default()
        }
    );
    studio.settle();
    assert!(studio.layout().brush_sliders.iter().all(Option::is_some));
    for map in [
        MapKind::Albedo,
        MapKind::Roughness,
        MapKind::Height,
        MapKind::Metallic,
    ] {
        studio.click(studio.layout().channel_toggles[&map].center());
        studio.settle();
    }
    let expected = PaintValues {
        color: None,
        roughness: Some(0.85),
        metallic: Some(0.),
        height: Some(0.5),
    };
    assert_eq!(studio.controls.inspectors.paint.values(), expected);
    studio.controls.paint_at([0.5; 2], PaintPhase::Begin);
    studio.controls.paint_at([0.5; 2], PaintPhase::End);
    let snapshot = studio.controls.session.snapshot().unwrap();
    let node = studio.controls.session.view_state().selected_layer.unwrap();
    assert_eq!(
        layers::layer(&snapshot.graph, node).unwrap().strokes[0].paint,
        expected
    );
    for tool in [PaintTool::Eraser, PaintTool::Clone] {
        studio.controls.set_paint_tool(Some(tool));
        studio.settle();
        assert!(studio.layout().brush_sliders.iter().all(Option::is_some));
        assert!(studio.layout().channel_toggles.is_empty());
        assert_eq!(studio.layout().aligned.is_some(), tool == PaintTool::Clone);
    }
}

#[test]
fn viewport_pills_fit_and_side_panel_width_is_stable_in_all_modes() {
    for size in [[960., 600.], [1920., 1080.]] {
        for scale in [1., 1.5, 2.] {
            let mut studio = Studio::new(size, scale);
            let mut width = None;
            for (index, mode) in [
                WorkspaceMode::Generate,
                WorkspaceMode::Tile,
                WorkspaceMode::Paint,
                WorkspaceMode::Export,
            ]
            .into_iter()
            .enumerate()
            {
                studio.click(studio.layout().workspace_tabs[index].unwrap().center());
                studio.settle();
                let layout = studio.layout();
                let inspector = layout.inspector.unwrap();
                assert_eq!(
                    *width.get_or_insert(inspector.width()),
                    inspector.width(),
                    "{mode:?}, {size:?}@{scale}"
                );
                let center = layout.center.unwrap();
                assert!(layout.tool_options.unwrap().bottom() <= center.top());
                let pills: Vec<_> = [
                    layout.viewport_toolbar,
                    layout.tiling_pill,
                    layout.maps,
                    layout.seams_pill,
                    layout.view_bar,
                    layout.environment_pill,
                ]
                .into_iter()
                .flatten()
                .collect();
                for (i, pill) in pills.iter().enumerate() {
                    assert!(
                        center.expand(0.5 / scale).contains_rect(*pill),
                        "{mode:?} {size:?}@{scale}: {pill:?} outside {center:?}"
                    );
                    for other in &pills[..i] {
                        assert!(
                            !pill.intersects(*other),
                            "{mode:?} {size:?}@{scale}: {pill:?} overlaps {other:?}"
                        );
                    }
                }
                assert!(layout.channel_toggles.is_empty());
                assert_eq!(layout.tool_tiles.is_some(), mode == WorkspaceMode::Tile);
                assert_eq!(layout.tool_heatmap.is_some(), mode == WorkspaceMode::Tile);
            }
        }
    }
}

#[test]
fn inspector_release_places_a_clickable_map_dropdown_in_the_resized_viewport() {
    let mut studio = Studio::new([960., 600.], 1.);
    let wide = studio.layout().center.unwrap();
    assert!(studio.layout().inspector.is_none());
    assert!(studio.layout().maps_toggle.is_none());

    let inspector = studio.layout().inspector_toggle.unwrap().center();
    studio.press(inspector, true);
    studio.press(inspector, false);

    let viewport = studio.layout().center.unwrap();
    let dropdown = studio.layout().maps_toggle.unwrap();
    assert!(studio.layout().inspector.is_some());
    assert!(viewport.width() < wide.width());
    assert!(viewport.contains_rect(dropdown));
    studio.press(dropdown.center(), true);
    assert_eq!(studio.layout().maps_toggle, Some(dropdown));
    studio.press(dropdown.center(), false);
    assert_eq!(studio.layout().cards.len(), crate::material_ui::MAPS.len());
}

#[test]
fn clicking_a_pill_does_not_start_a_paint_stroke() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.controls.add_paint_layer();
    studio
        .controls
        .action(UiAction::Request(CommandRequest::SetMode {
            mode: ViewMode::TwoD,
        }));
    let ctx = &studio.context;
    let bounds = studio.bounds;
    let draw = |controls: &mut Controls, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                events,
                focused: true,
                ..Default::default()
            },
            |root| {
                controls.show(root);
                center_slot(root, |ui| {
                    controls.viewport_controls(ui);
                    let rect = ui.available_rect_before_wrap();
                    controls.viewport_gestures(ui, rect);
                });
            },
        );
        output.textures_delta.clear();
    };
    for _ in 0..4 {
        draw(&mut studio.controls, vec![]);
    }
    let button = studio.layout().heatmap.unwrap().center();
    let canvas = studio.controls.inspectors.viewport.unwrap().center();
    let history = studio.controls.session.history().undo_entries;
    for (pos, paints) in [(button, false), (canvas, true)] {
        for pressed in [true, false] {
            draw(
                &mut studio.controls,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            assert_eq!(
                studio.controls.session.history().active_stroke.is_some(),
                pressed && paints
            );
        }
    }
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    assert!(
        studio
            .controls
            .take_effects()
            .iter()
            .any(|e| matches!(e, Effect::InspectSeams { enabled: true }))
    );
}

#[test]
fn environment_and_compare_use_the_viewport_state() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let slots = |s: &Studio| {
        let layout = s.layout();
        (
            layout.environment_pill.unwrap(),
            layout.viewport_buttons["sky"],
            layout.viewport_buttons["light"],
            layout.compare.unwrap(),
        )
    };
    let original = slots(&studio);
    studio.controls.preview.hdr_path =
        "A long custom environment filename for the viewport.hdr".into();
    studio.frame(vec![]);
    assert_eq!(slots(&studio), original);
    studio.click(studio.layout().viewport_buttons["sky"].center());
    studio.settle();
    studio.click(studio.layout().viewport_buttons["procedural-sky"].center());
    assert!(studio.controls.preview.hdr_path.is_empty());
    assert!(matches!(
        studio.controls.preview.pending,
        Some(crate::compare::assets::Load::Sky)
    ));

    assert_eq!(slots(&studio), original);
    studio.click(original.2.center());
    assert_eq!(slots(&studio), original);
    studio.settle();
    let slider = studio.layout().viewport_buttons["light-intensity"];
    let intensity = studio.controls.session.view_state().light.intensity;
    studio.click(slider.left_center() + egui::vec2(35., 0.));
    assert_ne!(
        studio.controls.session.view_state().light.intensity,
        intensity
    );
    studio.key(Key::Escape, Modifiers::NONE);
    studio.click(studio.layout().compare.unwrap().center());
    studio.settle();
    studio.click(studio.layout().viewport_buttons["capture-a"].center());
    assert!(studio.controls.session.view_state().capture_a.is_some());
}

#[test]
fn viewport_tiles_zoom_and_seam_actions_dispatch_from_their_pills() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    let tiles = studio.layout().tile_counts.unwrap();
    studio.click(tiles[2].center());
    assert_eq!(studio.controls.session.view_state().tiles.count, 3);
    for (key, zoom) in [("zoom-in", 125.), ("zoom-out", 100.), ("fit", 100.)] {
        studio.click(studio.layout().viewport_buttons[key].center());
        assert_eq!(studio.controls.preview.zoom, zoom);
    }
    for (index, expected) in ["offset", "histogram", "splat"].into_iter().enumerate() {
        studio.click(studio.layout().seamless[index].unwrap().center());
        let snapshot = studio.controls.session.snapshot().unwrap();
        assert!(snapshot.graph.material_nodes().iter().any(|n| {
            use texelith_core::{MaterialNodeParams, SeamlessMethod};
            matches!(
                (&n.params, expected),
                (
                    MaterialNodeParams::Seamless {
                        method: SeamlessMethod::OffsetBlend { .. },
                        ..
                    },
                    "offset"
                ) | (
                    MaterialNodeParams::Seamless {
                        method: SeamlessMethod::Histogram { .. },
                        ..
                    },
                    "histogram"
                ) | (
                    MaterialNodeParams::Seamless {
                        method: SeamlessMethod::Splat { .. },
                        ..
                    },
                    "splat"
                )
            )
        }));
    }
}
