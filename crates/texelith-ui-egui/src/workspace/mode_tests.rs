use super::*;
use crate::inspectors::PaintPhase;
use texelith_core::WorkspaceMode;

#[test]
fn shared_tabs_keep_their_document_and_close_reviews_both() {
    use crate::controls::DocumentFamily;
    let mut studio = Studio::new([1280., 800.], 1.);
    let c = &mut studio.controls;
    c.start_mix(crate::library::SOLIDS[0].1, 2048);
    for (family, tab) in [
        (DocumentFamily::Mix, WorkspaceMode::Mix),
        (DocumentFamily::Material, WorkspaceMode::Generate),
    ] {
        c.action(UiAction::Request(CommandRequest::SetWorkspace {
            mode: tab,
        }));
        for mode in [WorkspaceMode::Paint, WorkspaceMode::Export] {
            c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
            assert_eq!(c.family, family);
            assert_eq!(
                c.session.layer_document().unwrap().base_solid().is_some(),
                family == DocumentFamily::Mix
            );
        }
    }
    c.request_window_close();
    c.review_window_close();
    assert!(c.workspace.close_document && !c.close_approved);
    assert_eq!(c.family, DocumentFamily::Material);
    c.discard_for_window_close();
    assert!(c.workspace.close_document && !c.close_approved);
    assert_eq!(c.family, DocumentFamily::Mix);
    c.discard_for_window_close();
    assert!(c.close_approved);
}

#[test]
fn tabs_route_panels_and_keep_export_reachable_at_each_density() {
    for size in [[960., 600.], [1920., 1080.]] {
        for scale in [1., 1.5, 2.] {
            let mut studio = Studio::new(size, scale);
            assert_eq!(
                studio.controls.session().view_state().workspace,
                WorkspaceMode::Generate
            );
            let view = studio.controls.session().view_state().clone();
            let initial_preset = studio.controls.export_options().preset.clone();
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
                let layout = studio.layout().clone();
                assert_eq!(studio.controls.session().view_state().workspace, mode);
                let title = layout.title_bar.unwrap();
                for tab in layout.workspace_tabs {
                    assert!(title.contains_rect(tab.unwrap()));
                }
                assert_eq!(
                    layout.map_properties.is_some(),
                    mode == WorkspaceMode::Generate
                );
                assert_eq!(layout.tile_tools.is_some(), mode == WorkspaceMode::Tile);
                assert_eq!(layout.tool_rail.is_some(), mode == WorkspaceMode::Paint);
                assert_eq!(
                    layout.layer_list_area.is_some(),
                    mode == WorkspaceMode::Paint
                );
                assert_eq!(layout.export.is_some(), mode == WorkspaceMode::Export);
                assert!(layout.naming_template.is_none());
                if mode == WorkspaceMode::Export {
                    assert!(studio.controls.packing_layout().channel_sources.is_empty());
                    studio.click(layout.export_advanced.unwrap().center());
                    studio.settle();
                    assert!(studio.layout().naming_template.is_some());
                    assert!(!studio.controls.packing_layout().channel_sources.is_empty());
                    assert_eq!(studio.controls.export_options().preset, initial_preset);
                }
                assert!(
                    layout.maps.is_some()
                        && layout.viewport_toolbar.is_some()
                        && layout.view_bar.is_some()
                );
                assert_eq!(studio.controls.session().view_state().mode, view.mode);
                assert_eq!(studio.controls.session().view_state().tiles, view.tiles);
                let export = layout.title_bar_export.unwrap();
                assert!(title.contains_rect(export));
                studio.click(export.center());
                export_plan(&mut studio.controls);
            }
        }
    }
}

#[test]
fn leaving_paint_commits_the_live_stroke_once() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    assert!(studio.controls.active_paint_tool().is_none());
    studio.controls.add_paint_layer();
    let history = studio.controls.session().history().undo_entries;
    studio.controls.paint_at([0.2, 0.3], PaintPhase::Begin);
    studio.controls.paint_at([0.4, 0.5], PaintPhase::Append);
    assert!(studio.controls.session().history().active_stroke.is_some());
    studio.click(studio.layout().workspace_tabs[0].unwrap().center());
    assert_eq!(
        studio.controls.session().view_state().workspace,
        WorkspaceMode::Generate
    );
    assert!(studio.controls.active_paint_tool().is_none());
    studio.controls.set_brush_enabled(true);
    studio.controls.paint_at([0.2, 0.3], PaintPhase::Begin);
    let result = studio.controls.session().history();
    assert!(result.active_stroke.is_none());
    assert_eq!(result.undo_entries, history + 1);
}
