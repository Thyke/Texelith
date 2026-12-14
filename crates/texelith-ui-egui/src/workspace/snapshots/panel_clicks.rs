//! Real pointer scenarios: panel clicks and the library menu.
use super::*;

impl Driver {
    pub(super) fn library_menu(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        let name = [
            "library-own-item",
            "library-delete-confirm",
            "library-external-item",
        ][self.stage];
        if self.capture_complete(captures, name) {
            return StepResult::Advance;
        }
        if c.library.default_folder.is_none() {
            use std::{fs, path::PathBuf};
            let root = crate::test_support::unique_directory(
                &PathBuf::from("target"),
                "library-menu-fixture",
            )
            .expect("snapshot fixture directory");
            let own = root.join("Library");
            let external = root.join("External/Basalt");
            fs::create_dir_all(&own).expect("test library");
            fs::create_dir_all(&external).expect("test PBR set");
            fs::write(own.join("Weathered Brick.texelith"), r#"{"assets":[]}"#)
                .expect("test project tile");
            for (path, color) in [
                (
                    own.join("Weathered Brick.texelith.thumb.png"),
                    [156, 78, 52],
                ),
                (external.join("basalt_2K_Albedo.png"), [70, 76, 82]),
                (external.join("basalt_2K_Roughness.png"), [174, 174, 174]),
                (external.join("basalt_2K_Opacity.png"), [255, 255, 255]),
                (external.join("basalt_2K_Normal.png"), [128, 128, 255]),
                (external.join("basalt_Preview.png"), [80, 87, 94]),
            ] {
                let image = egui::ColorImage::filled(
                    [16, 16],
                    egui::Color32::from_rgb(color[0], color[1], color[2]),
                );
                crate::library::write_thumbnail(&path, &image).expect("synthetic thumbnail");
            }
            c.library.default_folder = Some(crate::library::normal_path(&own));
            c.add_library_folder(root.join("External"));
            c.start_screen = false;
            c.start_mix(Some(Default::default()), 2048);
            c.workspace.library_filter = crate::workspace::LibraryFilter::Materials;
            return StepResult::Pending;
        }
        if self.step.started.is_none() {
            let click = match self.stage {
                0 => c
                    .workspace
                    .layout
                    .library_items
                    .first()
                    .map(|r| (r.center(), egui::PointerButton::Secondary)),
                1 => c
                    .library
                    .delete_button
                    .map(|r| (r.center(), egui::PointerButton::Primary)),
                _ => c
                    .workspace
                    .layout
                    .library_items
                    .get(1)
                    .map(|r| (r.center(), egui::PointerButton::Secondary)),
            };
            if let Some((pos, button)) = click {
                if self.stage == 2 {
                    self.library_input.push_back(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                    self.library_input.push_back(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                self.library_input.push_back(egui::Event::PointerMoved(pos));
                self.library_input.extend([true, false].map(|pressed| {
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }
                }));
                self.step.started = Some(Instant::now());
            }
        } else if settled
            && self.library_input.is_empty()
            && !self.step.requested
            && self.step.started.unwrap().elapsed() > Duration::from_millis(500)
        {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    /// The V-4b report, driven with real input at the reported window size:
    /// start a named mix, drop a library material, grow the plane in the
    /// Setup tab, press Escape and F over the viewport, then use the layer
    /// row's ⋮ and right-click menus on the base and on a second material.
    pub(super) fn panel_clicks(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        use egui::{Event, Key, Modifiers, PointerButton};
        let name = [
            "new-mix-named",
            "plane-7.5m-setup",
            "plane-7.5m-framed",
            "base-layer-more-menu",
            "base-layer-context-menu",
            "material-layer-context-menu",
        ][self.stage];
        // Clicks a target once it is where it was on the previous frame, so a
        // layout that is still settling is not missed.
        let click = |driver: &mut Self, pos: egui::Pos2, button: PointerButton| {
            let target = egui::Rect::from_min_max(pos, pos);
            if driver.held_rect.replace(target) != Some(target) {
                return false;
            }
            driver.library_input.push_back(Event::PointerMoved(pos));
            driver
                .library_input
                .extend([true, false].map(|pressed| Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                }));
            true
        };
        let key = |driver: &mut Self, key: Key| {
            for pressed in [true, false] {
                driver.library_input.push_back(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
        };
        let drag = |driver: &mut Self, from: egui::Pos2, to: egui::Pos2| {
            driver.library_input.push_back(Event::PointerMoved(from));
            driver.library_input.push_back(Event::PointerButton {
                pos: from,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            });
            for step in 1..=12 {
                driver.library_input.push_back(Event::PointerMoved(
                    from + (to - from) * (step as f32 / 12.),
                ));
            }
            driver.library_input.push_back(Event::PointerButton {
                pos: to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            });
        };
        let stack = |c: &Controls| {
            c.session
                .snapshot()
                .map(|snapshot| layer_stack(&snapshot.graph))
                .unwrap_or_default()
        };
        if self.step.started.is_none() {
            // The slider drag moves on without waiting for each new render.
            // Before the mix exists there is no render to wait for.
            let dragging = (self.stage, self.sub_step) == (1, 4);
            let waits = !dragging && c.session.has_document();
            if !self.library_input.is_empty() || (waits && (!settled || c.document_busy())) {
                ctx.request_repaint_after(Duration::from_millis(30));
                return StepResult::Pending;
            }
            let layout = &c.workspace.layout;
            let center = layout.center.map(|rect| rect.center());
            let queued = match (self.stage, self.sub_step) {
                (0, 0) => {
                    if !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                        return StepResult::Pending;
                    }
                    c.start_screen = true;
                    false
                }
                (0, 1) => {
                    let Some(card) = layout.start_cards[1] else {
                        return StepResult::Pending;
                    };
                    if !click(self, card.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (0, 2) => {
                    // Type once the dialog has focused its name field.
                    if c.input.new_mix.as_ref().is_none_or(|draft| draft.focus) {
                        return StepResult::Pending;
                    }
                    self.library_input
                        .push_back(Event::Text("Dune study".into()));
                    false
                }
                (0, 3) => {
                    let Some(create) = layout.viewport_buttons.get("new-mix-create") else {
                        return StepResult::Pending;
                    };
                    if !click(self, create.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (0, _) => {
                    if c.input.new_mix.is_some() || !c.mix_needs_material() {
                        return StepResult::Pending;
                    }
                    true
                }
                (1, 0) => {
                    let (Some(tile), Some(center)) = (layout.library_items.first(), center) else {
                        return StepResult::Pending;
                    };
                    drag(self, tile.center(), center);
                    false
                }
                (1, 1) => {
                    if stack(c).len() != 1 {
                        return StepResult::Pending;
                    }
                    let Some(gear) = layout.viewport_buttons.get("light") else {
                        return StepResult::Pending;
                    };
                    if !click(self, gear.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (1, 2) => {
                    let Some(tab) = layout.viewport_buttons.get("setup") else {
                        return StepResult::Pending;
                    };
                    if !click(self, tab.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (1, 3) => {
                    let Some(&slider) = layout.viewport_buttons.get("setup-plane-size") else {
                        return StepResult::Pending;
                    };
                    // The tab's grid settles its columns a frame after it opens.
                    if self.held_rect.replace(slider) != Some(slider) {
                        return StepResult::Pending;
                    }
                    let rail = slider.left_center() + egui::vec2(3., 0.);
                    self.library_input.push_back(Event::PointerMoved(rail));
                    self.library_input.push_back(Event::PointerButton {
                        pos: rail,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    });
                    false
                }
                (1, 4) => {
                    // Drag the handle until the slider reads 7.5 m, then let go.
                    let size = c.session.view_state().setup.plane_size;
                    let pos = ctx.pointer_latest_pos().unwrap_or_default();
                    if (size - 7.5).abs() < 1e-3 {
                        self.library_input.push_back(Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: Modifiers::NONE,
                        });
                    } else {
                        let step = if size < 7.5 { 2. } else { -1. };
                        self.library_input
                            .push_back(Event::PointerMoved(pos + egui::vec2(step, 0.)));
                        return StepResult::Pending;
                    }
                    false
                }
                (1, _) => true,
                (2, 0) => {
                    key(self, Key::Escape);
                    let Some(center) = center else {
                        return StepResult::Pending;
                    };
                    self.library_input.push_back(Event::PointerMoved(center));
                    key(self, Key::F);
                    false
                }
                (2, _) => true,
                (3, 0) => {
                    let Some(&base) = stack(c).first() else {
                        return StepResult::Pending;
                    };
                    let Some(more) = layout.layer_more.get(&base) else {
                        return StepResult::Pending;
                    };
                    if !click(self, more.center(), PointerButton::Primary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (3, _) => true,
                (4, 0) => {
                    key(self, Key::Escape);
                    let Some(&base) = stack(c).first() else {
                        return StepResult::Pending;
                    };
                    let Some(row) = layout.layer_rows.get(&Some(base)) else {
                        return StepResult::Pending;
                    };
                    if !click(self, row.center(), PointerButton::Secondary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (4, _) => true,
                (5, 0) => {
                    key(self, Key::Escape);
                    let (Some(tile), Some(center)) = (
                        layout.library_items.get(1).or(layout.library_items.first()),
                        center,
                    ) else {
                        return StepResult::Pending;
                    };
                    drag(self, tile.center(), center);
                    false
                }
                (5, 1) => {
                    let layers = stack(c);
                    if layers.len() != 2 {
                        return StepResult::Pending;
                    }
                    let Some(row) = layout.layer_rows.get(&Some(layers[1])) else {
                        return StepResult::Pending;
                    };
                    if !click(self, row.center(), PointerButton::Secondary) {
                        return StepResult::Pending;
                    }
                    false
                }
                (5, _) => true,
                _ => unreachable!(),
            };
            // Each scripted input counts as progress for the stall deadline.
            self.last_capture_at = Some(Instant::now());
            if queued {
                self.step.started = Some(Instant::now());
            } else {
                self.sub_step += 1;
            }
            return StepResult::Pending;
        }
        let stable = self.library_input.is_empty()
            && self
                .step
                .started
                .is_some_and(|started| started.elapsed() >= Duration::from_millis(750));
        if !self.capture_when(ctx, captures, name, stable && settled && !c.document_busy()) {
            ctx.request_repaint_after(Duration::from_millis(30));
            return StepResult::Pending;
        }
        let layers = stack(c);
        let menu = c
            .workspace
            .layout
            .layer_menu_items
            .keys()
            .copied()
            .collect::<Vec<_>>();
        let mut check = |ok: bool, what: String| {
            eprintln!(
                "panel-clicks {name}: {} {what}",
                if ok { "ok" } else { "FAILED" }
            );
            if !ok {
                self.failures.push(format!("{name}: {what}"));
            }
        };
        match self.stage {
            0 => check(
                c.title_document_name() == "Dune study",
                format!("title {:?}", c.title_document_name()),
            ),
            1 | 2 => {
                if self.stage == 1 {
                    check(
                        (c.session.view_state().setup.plane_size - 7.5).abs() < 1e-3,
                        format!("plane size {}", c.session.view_state().setup.plane_size),
                    );
                } else {
                    check(
                        c.messages.command.is_empty(),
                        format!("status after F {:?}", c.messages.command),
                    );
                }
                // The whole 7.5 m plane is framed, after the slider and after F.
                let framed = c.framed_camera();
                let camera = c.session.view_state().camera;
                check(
                    (camera.distance - framed.distance).abs() < 1e-3 && framed.distance > 3.,
                    format!("camera {camera:?} framed {framed:?}"),
                );
            }
            // The base offers what applies to it: no grouping or clipping.
            3 | 4 => check(
                ["rename", "duplicate-layer", "delete-layer", "layer-hide"]
                    .iter()
                    .all(|key| menu.contains(key))
                    && !menu.contains(&"group-layer"),
                format!("base {:?} menu {menu:?}", layers.first()),
            ),
            _ => check(
                [
                    "rename",
                    "duplicate-layer",
                    "delete-layer",
                    "layer-add-mask",
                    "layer-hide",
                    "group-layer",
                ]
                .iter()
                .all(|key| menu.contains(key)),
                format!("layers {layers:?} menu {menu:?}"),
            ),
        }
        self.sub_step = 0;
        if self.stage + 1 < 6 {
            return StepResult::Advance;
        }
        if !self.failures.is_empty() {
            panic!("panel click scenario failed: {:?}", self.failures);
        }
        StepResult::Complete
    }
}
