use super::tool_bar_tests::complete_test_material;
use super::*;
use crate::{controls::LayerPhotoKind, inspectors::PaintTool};
use texelith_core::{NodeId, SavedView, SolidValues, WorkspaceMode};

fn mix_studio(size: [f32; 2], scale: f32) -> Studio {
    let mut studio = Studio::new(size, scale);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Mix)
            .unwrap()
            .center(),
    );
    studio.settle();
    studio
}

fn add_solid(studio: &mut Studio) -> NodeId {
    studio.controls.add_material_solid();
    assert!(
        studio.controls.message.is_empty(),
        "{}",
        studio.controls.message
    );
    studio.settle();
    studio.controls.session.view_state().selected_layer.unwrap()
}

fn selected(studio: &Studio) -> Option<NodeId> {
    studio.controls.session.view_state().selected_layer
}

fn stack(studio: &Studio) -> Vec<NodeId> {
    texelith_core::layer_stack(&studio.controls.session.snapshot().unwrap().graph)
}

#[test]
fn mix_tab_switches_mode_and_the_project_view_keeps_it() {
    let mut studio = Studio::new([1280., 800.], 1.);
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Generate
    );
    // Between Paint and Export, in that visual order.
    let (paint, mix, export) = (
        studio.layout().workspace_tab(WorkspaceMode::Paint).unwrap(),
        studio.layout().workspace_tab(WorkspaceMode::Mix).unwrap(),
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Export)
            .unwrap(),
    );
    assert!(paint.right() <= mix.left() && mix.right() <= export.left());
    studio.click(mix.center());
    studio.settle();
    let view = studio.controls.session.view_state().clone();
    assert_eq!(view.workspace, WorkspaceMode::Mix);
    assert!(studio.layout().library.is_some() && studio.layout().mix_panel.is_some());
    assert!(studio.layout().layer_list_area.is_none());
    let saved = SavedView::from(view);
    assert_eq!(saved.workspace, WorkspaceMode::Mix);
    assert_eq!(
        texelith_core::ViewState::from(saved).workspace,
        WorkspaceMode::Mix
    );
}

#[test]
fn l_and_the_chevron_toggle_the_library_and_the_viewport_grows() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let open_center = studio.layout().center.unwrap();
    let open_library = studio.layout().library.unwrap();
    assert!(open_library.width() >= 220.);

    studio.key(Key::L, Modifiers::NONE);
    studio.settle();
    let closed_center = studio.layout().center.unwrap();
    assert!(studio.layout().library.unwrap().width() < 60.);
    assert!(closed_center.width() > open_center.width() + 150.);
    assert_eq!(studio.layout().library_buttons, [None; 3]);

    studio.key(Key::L, Modifiers::NONE);
    studio.settle();
    assert_eq!(studio.layout().center, Some(open_center));

    // The same toggle is reachable by mouse, and a hidden library can be restored.
    studio.click(studio.layout().library_toggle.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.workspace.library_open, Some(false));
    assert!(studio.layout().center.unwrap().width() > open_center.width());
    studio.click(studio.layout().library_toggle.unwrap().center());
    studio.settle();
    assert_eq!(studio.layout().center, Some(open_center));

    // Only Mix has a library: L does nothing elsewhere.
    studio.click(studio.layout().workspace_tabs[0].unwrap().center());
    studio.key(Key::L, Modifiers::NONE);
    studio.settle();
    assert!(studio.layout().library.is_none());
    assert_eq!(studio.controls.workspace.library_open, Some(true));
}

#[test]
fn library_actions_dispatch_the_material_flows() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let buttons = studio.layout().library_buttons.map(Option::unwrap);
    assert!(studio.layout().library.unwrap().contains_rect(buttons[0]));

    studio.click(buttons[2].center());
    let solid = selected(&studio).unwrap();
    let Some(layers::MaterialLayer {
        source: layers::MaterialPropertiesSource::Solid(values),
        ..
    }) = layers::material_layer(&studio.controls.session, solid)
    else {
        panic!("expected a solid material layer");
    };
    assert_eq!(values, SolidValues::default());
    assert_eq!(stack(&studio), [solid]);

    studio.controls.workspace.layer_photo_picker_path = Some("rock.jpg".into());
    studio.click(buttons[0].center());
    let node = complete_test_material(&mut studio, 71);
    studio.settle();
    assert_eq!(stack(&studio), [solid, node]);
    let Some(layers::MaterialLayer {
        source: layers::MaterialPropertiesSource::Photo(_),
        ..
    }) = layers::material_layer(&studio.controls.session, node)
    else {
        panic!("expected a photo material layer");
    };

    // The set picker is modal, so it comes last.
    studio.controls.native_files.set_picker_paths =
        vec!["rock_nor_dx_2k.png".into(), "a.png".into()];
    studio.click(buttons[1].center());
    let picker = studio.settle();
    input_item(&picker, "native-material-ignore");
    assert!(studio.controls.take_effects().is_empty());
}

#[test]
fn library_search_filters_and_empty_state_are_present() {
    let mut studio = mix_studio([1280., 800.], 1.);
    assert_eq!(
        studio.controls.workspace.library_filter,
        crate::workspace::library::LibraryFilter::Materials
    );
    for locale in [false, true] {
        crate::material_ui::labels::set_turkish(locale);
        let frame = studio.settle();
        item(&frame, &labels::text("library-empty-materials"));
        item(&frame, &labels::text("library-filter-sets"));
    }
    crate::material_ui::labels::set_turkish(false);
}

#[test]
fn base_row_is_last_and_can_neither_be_dragged_nor_deleted() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    let rows = &studio.layout().layer_rows;
    assert_eq!(rows.len(), 2);
    let base = rows[&None];
    assert!(base.top() > rows[&Some(node)].top());
    // Only real layers have a drag grip.
    assert_eq!(
        studio
            .layout()
            .layer_grips
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [node]
    );
    studio.click(base.center());
    assert_eq!(selected(&studio), None);
    studio.settle();
    // Selecting the base shows a hint instead of blend controls.
    assert!(studio.layout().height_blend.is_none() && studio.layout().mask_button.is_none());
    let history = studio.controls.session.history().undo_entries;
    studio.click(studio.layout().delete_layer.unwrap().center());
    assert_eq!(stack(&studio), [node]);
    assert_eq!(studio.controls.session.history().undo_entries, history);
    // Deleting a real layer still works from the same button.
    studio.click(studio.layout().layer_rows[&Some(node)].center());
    assert_eq!(selected(&studio), Some(node));
    studio.settle();
    studio.click(studio.layout().delete_layer.unwrap().center());
    assert!(stack(&studio).is_empty());
}

#[test]
fn mask_thumbnail_opens_the_mask_view_and_back_returns() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    let node = add_solid(&mut studio);
    assert!(studio.layout().mask_thumbs.is_empty());
    assert!(studio.layout().mask_controls.is_none());
    // Without a mask Properties offers "+ Mask", which also opens the mask view.
    let history = studio.controls.session.history().undo_entries;
    studio.click(studio.layout().mask_button.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.session.history().undo_entries, history + 1);
    assert_eq!(studio.controls.workspace.mix_mask_view, Some(node));
    assert!(studio.layout().mask_controls.is_some() && studio.layout().mask_back.is_some());
    assert!(studio.layout().height_blend.is_none());
    assert!(studio.layout().mask_thumbs.contains_key(&node));

    studio.click(studio.layout().mask_back.unwrap().center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix_mask_view, None);
    assert!(studio.layout().mask_controls.is_none() && studio.layout().height_blend.is_some());

    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix_mask_view, Some(node));
    assert!(studio.layout().mask_controls.is_some());
    // A new selection leaves the mask view of the previous layer.
    let other = add_solid(&mut studio);
    assert_eq!(studio.controls.workspace.mix_mask_view, None);
    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    assert_eq!(selected(&studio), Some(node));
    assert_ne!(other, node);
    assert!(studio.layout().mask_controls.is_some());
    // Changing the selection leaves the mask view; removing the mask does too.
    studio.click(studio.layout().layer_rows[&Some(other)].center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix_mask_view, None);
    studio.click(studio.layout().mask_thumbs[&node].center());
    studio.settle();
    studio.click(studio.layout().mask_controls.unwrap()[3].center());
    studio.settle();
    assert_eq!(studio.controls.workspace.mix_mask_view, None);
    assert!(studio.layout().mask_thumbs.is_empty());
}

#[test]
fn mix_tool_rail_appears_only_for_paint_and_decal_layers() {
    let mut studio = mix_studio([1920., 1080.], 1.);
    assert!(studio.layout().tool_rail.is_none());
    let material = add_solid(&mut studio);
    assert!(studio.layout().tool_rail.is_none());
    assert_eq!(studio.controls.active_paint_tool(), None);

    studio.controls.add_paint_layer();
    studio.settle();
    assert!(studio.layout().tool_rail.is_some());
    assert_eq!(studio.controls.active_paint_tool(), Some(PaintTool::Brush));
    let rail = studio.layout().tool_rail.unwrap();
    let library = studio.layout().library.unwrap();
    let center = studio.layout().center.unwrap();
    // Slim rail between the library and the viewport.
    assert!(library.right() <= rail.left() && rail.right() <= center.left());

    studio.click(studio.layout().layer_rows[&Some(material)].center());
    studio.settle();
    assert!(studio.layout().tool_rail.is_none());
    assert_eq!(studio.controls.active_paint_tool(), None);

    studio
        .controls
        .request_layer_photo(LayerPhotoKind::Decal, "stamp.png".into(), None);
    crate::workspace::layer_tests::complete_test_decal(&mut studio.controls, 61);
    studio.settle();
    assert!(studio.layout().tool_rail.is_some());
    assert_eq!(
        studio.controls.active_paint_tool(),
        Some(PaintTool::Transform)
    );

    // Selecting the base hides it again, and the shortcut explains why.
    studio.click(studio.layout().layer_rows[&None].center());
    studio.settle();
    assert!(studio.layout().tool_rail.is_none());
    studio.key(Key::B, Modifiers::NONE);
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Mix
    );
    assert_eq!(studio.controls.active_paint_tool(), None);
    assert_eq!(
        studio.controls.message,
        labels::text("mix-tools-need-layer")
    );
}

#[test]
fn paint_mode_points_material_layers_to_mix() {
    let mut studio = Studio::new([1920., 1080.], 1.);
    studio.click(
        studio
            .layout()
            .workspace_tab(WorkspaceMode::Paint)
            .unwrap()
            .center(),
    );
    studio.settle();
    let node = add_solid(&mut studio);
    let layout = studio.layout();
    assert!(layout.layer_rows.contains_key(&Some(node)));
    assert!(layout.height_blend.is_none() && layout.mask_controls.is_none());
    assert!(layout.mask_thumbs.is_empty());
    let link = layout.edit_in_mix.unwrap();
    assert!(layout.layer_list_area.unwrap().contains_rect(link));
    studio.click(link.center());
    studio.settle();
    assert_eq!(
        studio.controls.session.view_state().workspace,
        WorkspaceMode::Mix
    );
    assert_eq!(selected(&studio), Some(node));
    assert!(studio.layout().height_blend.is_some() && studio.layout().edit_in_mix.is_none());
}

#[test]
fn mix_layout_fits_both_sizes_and_locales_in_every_state() {
    for turkish in [false, true] {
        crate::material_ui::labels::set_turkish(turkish);
        for size in [[960., 600.], [1920., 1080.]] {
            for state in 0..4 {
                let mut studio = mix_studio(size, 1.);
                let node = add_solid(&mut studio);
                if state >= 1 {
                    studio
                        .controls
                        .action(UiAction::Request(CommandRequest::AddMask { node }));
                }
                if state == 2 {
                    studio.controls.open_mask_view(node);
                }
                if state == 3 {
                    studio.controls.workspace.library_open = Some(false);
                }
                studio.settle();
                let layout = studio.layout();
                let tag = format!("{size:?} tr={turkish} state={state}");
                let center = layout.center.unwrap();
                let library = layout.library.unwrap();
                let panel = layout.inspector.expect("Mix opens the right column");
                for rect in [library, center, panel] {
                    assert!(studio.bounds.contains_rect(rect), "{tag}: {rect:?}");
                }
                assert!(
                    library.right() <= center.left() && center.right() <= panel.left(),
                    "{tag}"
                );
                assert!(
                    center.width() > 120. && center.height() > 100.,
                    "{tag}: {center:?}"
                );
                if state != 3 {
                    for rect in layout.library_buttons.map(Option::unwrap) {
                        assert!(
                            library.contains_rect(rect),
                            "{tag}: button {rect:?} outside {library:?}"
                        );
                    }
                }
                let area = layout.mix_panel.unwrap();
                let rows = layout.layer_rows.values();
                for rect in rows.chain(layout.mask_thumbs.values()) {
                    assert!(
                        area.x_range().contains(rect.left())
                            && area.x_range().contains(rect.right()),
                        "{tag}: row {rect:?} outside {area:?}"
                    );
                }
                for rect in layout
                    .mask_back
                    .iter()
                    .chain(layout.mask_button.iter())
                    .chain(layout.height_blend.iter())
                    .chain(layout.replace_layer_photo.iter())
                    .chain(layout.height_directions.iter().flatten())
                    .chain(layout.mask_controls.iter().flatten())
                {
                    assert!(
                        area.x_range().contains(rect.left())
                            && area.x_range().contains(rect.right()),
                        "{tag}: {rect:?} clipped horizontally by {area:?}"
                    );
                }
                for (_, rects) in &studio.controls.inspectors.parameter_rects {
                    for rect in rects {
                        assert!(
                            area.x_range().contains(rect.left())
                                && area.x_range().contains(rect.right()),
                            "{tag}: slider {rect:?} outside {area:?}"
                        );
                    }
                }
            }
        }
    }
    crate::material_ui::labels::set_turkish(false);
}
