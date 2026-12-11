use super::*;
use crate::inspectors::PaintPhase;
use texelith_core::WorkspaceMode;

#[test]
fn document_switch_preserves_each_slot_and_close_reviews_both() {
    use crate::controls::{DocumentFamily, DocumentState};
    use std::path::PathBuf;

    fn state(doc: &DocumentState) -> impl PartialEq + std::fmt::Debug + use<> {
        (
            (
                doc.session.snapshot(),
                doc.session.view_state().clone(),
                doc.session.history().undo_entries,
                doc.session.history().redo_entries,
                doc.session.has_unsaved_project(),
            ),
            (
                doc.projects.path.clone(),
                doc.path.clone(),
                doc.messages.command.clone(),
                doc.messages.toast.clone(),
                doc.workspace.library_query.clone(),
            ),
            (
                doc.inspectors.brush.radius,
                doc.preview.zoom,
                doc.heatmap,
                doc.blend_view,
                doc.export.options.destination.clone(),
                doc.export.naming.clone(),
                doc.export.packing.selected_output,
            ),
        )
    }

    let mut studio = Studio::new([1280., 800.], 1.);
    let c = &mut studio.controls;
    c.start_mix(Some(crate::library::SOLIDS[0].1), 2048);
    c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
    for (index, doc) in c.docs.iter_mut().enumerate() {
        let name = format!("document-{index}");
        doc.projects.path = Some(PathBuf::from(format!("{name}.texelith")));
        doc.path = format!("{name}.png");
        doc.messages.command = name.clone();
        doc.messages.toast = Some((name.clone(), std::time::Instant::now()));
        doc.workspace.library_query = name.clone();
        doc.inspectors.brush.radius *= (index + 1) as f32;
        doc.preview.zoom += index as f32 * 25.;
        doc.heatmap = index == 1;
        doc.blend_view = Some(texelith_core::NodeId(index as u64 + 2));
        doc.export.options.destination = PathBuf::from(&name);
        doc.export.naming = Some(name);
        doc.export.packing.selected_output = index;
    }
    let addresses = c.docs.each_ref().map(std::ptr::from_ref);
    let before = c.docs.each_ref().map(state);
    for family in [DocumentFamily::Material, DocumentFamily::Mix] {
        c.activate_document(family);
        assert_eq!(std::ptr::from_ref(c.doc()), addresses[family as usize]);
    }
    assert_eq!(c.docs.each_ref().map(state), before);

    c.action(UiAction::Request(CommandRequest::SetWorkspace {
        mode: WorkspaceMode::Export,
    }));
    assert_eq!(c.active, DocumentFamily::Mix);
    c.action(UiAction::Request(CommandRequest::SetWorkspace {
        mode: WorkspaceMode::Paint,
    }));
    assert_eq!(c.active, DocumentFamily::Material);
    assert_eq!(c.session.view_state().workspace, WorkspaceMode::Paint);

    c.request_window_close();
    c.review_window_close();
    assert!(c.workspace.close_document && !c.close_approved);
    c.discard_for_window_close();
    assert!(c.workspace.close_document && !c.close_approved);
    assert_eq!(c.active, DocumentFamily::Mix);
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
            for mode in [
                WorkspaceMode::Generate,
                WorkspaceMode::Tile,
                WorkspaceMode::Paint,
            ] {
                studio.click(studio.layout().workspace_tab(mode).unwrap().center());
                studio.settle();
                let layout = studio.layout().clone();
                assert_eq!(studio.controls.session().view_state().workspace, mode);
                let title = layout.title_bar.unwrap();
                assert!(
                    layout
                        .workspace_tabs
                        .into_iter()
                        .flatten()
                        .all(|tab| title.contains_rect(tab))
                );
                assert!(
                    layout
                        .material_steps
                        .into_iter()
                        .flatten()
                        .all(|step| step.top() >= title.bottom())
                );
                assert!(layout.send_to_mix.is_some());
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
                assert!(layout.export.is_none());
                assert!(layout.workspace_tab(WorkspaceMode::Export).is_none());
                assert_eq!(studio.controls.session().view_state().mode, view.mode);
                assert_eq!(studio.controls.session().view_state().tiles, view.tiles);
            }
            studio.click(studio.layout().title_bar_export.unwrap().center());
            studio.settle();
            assert!(studio.layout().export.is_some());
            assert_eq!(
                studio.controls.session().view_state().workspace,
                WorkspaceMode::Paint
            );
            assert!(studio.layout().naming_template.is_none());
            assert!(
                studio
                    .layout()
                    .export_channels
                    .contains_key(&MapKind::Albedo)
            );
            assert!(studio.controls.packing_layout().channel_sources.is_empty());
            studio.click(studio.layout().export_advanced.unwrap().center());
            studio.settle();
            assert!(studio.layout().naming_template.is_some());
            assert!(!studio.controls.packing_layout().channel_sources.is_empty());
            assert_eq!(studio.controls.export_options().preset, initial_preset);
        }
    }
}

#[test]
fn leaving_paint_commits_the_live_stroke_once() {
    let mut studio = Studio::new([1280., 800.], 1.);
    studio.click(studio.layout().material_steps[2].unwrap().center());
    assert!(studio.controls.active_paint_tool().is_none());
    studio.controls.add_paint_layer();
    let history = studio.controls.session().history().undo_entries;
    studio.controls.paint_at([0.2, 0.3], PaintPhase::Begin);
    studio.controls.paint_at([0.4, 0.5], PaintPhase::Append);
    assert!(studio.controls.session().history().active_stroke.is_some());
    studio.click(studio.layout().material_steps[0].unwrap().center());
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
