use super::*;
use crate::input_locale::{
    DirtyChoice, DropIntent, InputAction, classify_drop, labels::text, shortcut_with_physical_key,
};

impl Controls {
    pub(crate) fn palette_search(&mut self, ui: &mut egui::Ui) {
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.palette.search).hint_text(text("palette-search")),
        );
        if self.input.palette_focus {
            response.request_focus();
            self.input.palette_focus = false;
        }
    }

    pub(crate) fn input_palette_entries(&mut self, ui: &mut egui::Ui) {
        for map in crate::material_ui::MAPS {
            let label = format!(
                "{}: {}",
                text("command-material-select-map"),
                crate::material_ui::labels::text(crate::material_ui::map_label(map))
            );
            if !label
                .to_lowercase()
                .contains(&self.palette.search.to_lowercase())
            {
                continue;
            }
            let enabled = self
                .session
                .snapshot()
                .is_some_and(|s| crate::material_ui::supported(&s, map));
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                self.input_action(InputAction::Request(CommandRequest::SelectMap { map }));
                self.palette.open = false;
            }
        }
        for (key, action) in [
            ("save", InputAction::SaveProject { save_as: false }),
            ("save-as", InputAction::SaveProject { save_as: true }),
        ] {
            let label = text(key);
            if label
                .to_lowercase()
                .contains(&self.palette.search.to_lowercase())
                && ui.button(label).clicked()
            {
                self.input_action(action);
                self.palette.open = false;
            }
        }

        let in_mix = self.session.view_state().workspace == texelith_core::WorkspaceMode::Mix;
        for (key, action, enabled) in [
            (
                "command-workspace-mix",
                InputAction::Request(CommandRequest::SetWorkspace {
                    mode: texelith_core::WorkspaceMode::Mix,
                }),
                true,
            ),
            (
                "command-toggle-library",
                InputAction::ToggleLibrary,
                in_mix || self.model_preview_active(),
            ),
            (
                "command-mask-add-paint-white",
                InputAction::AddPaintMask { white: true },
                self.paint_mask_layer().is_some(),
            ),
            (
                "command-mask-add-paint-black",
                InputAction::AddPaintMask { white: false },
                self.paint_mask_layer().is_some(),
            ),
        ] {
            let label = text(key);
            if label
                .to_lowercase()
                .contains(&self.palette.search.to_lowercase())
                && ui.add_enabled(enabled, egui::Button::new(label)).clicked()
            {
                if matches!(action, InputAction::Request(_)) {
                    // Like its tab, Mix needs the right-hand column open.
                    self.workspace.inspector_open = Some(true);
                }
                self.input_action(action);
                self.palette.open = false;
            }
        }
    }

    pub fn input_action(&mut self, action: InputAction) {
        match action {
            InputAction::Request(request) => self.action(UiAction::Request(request)),
            InputAction::Palette => {
                self.palette.open = true;
                self.input.palette_focus = true;
            }
            InputAction::NewMix => self.open_new_mix_dialog(),
            InputAction::NewMaterial => self.browse_image(),
            InputAction::OpenProject => {
                if self.native_files.enabled {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title(text("project-open"))
                        .add_filter(text("project-file-filter"), &["texelith"])
                        .add_filter(text("project-file-legacy-filter"), &["texelith.json"])
                        .pick_file()
                    {
                        self.drop_paths(vec![path]);
                    }
                } else {
                    self.input.project_picker = true;
                }
            }
            InputAction::SaveProject { save_as } => self.project_save_intent(save_as),
            InputAction::SelectPaintTool(tool) => self.select_paint_tool_shortcut(tool),
            InputAction::SelectMixTool => {
                if self.active == DocumentFamily::Mix {
                    self.set_paint_tool(None);
                }
            }
            InputAction::AdjustBrush { increase, hardness } => {
                self.adjust_brush(increase, hardness);
            }
            InputAction::ToggleLibrary => self.toggle_library(),
            InputAction::GroupLayers { ungroup } => self.layer_group_shortcut(ungroup),
            InputAction::DuplicateLayer => self.duplicate_selected_layer(),
            InputAction::AddPaintMask { white } => self.add_paint_mask(white),
            InputAction::ToggleInterface => {
                self.workspace.interface_hidden = !self.workspace.interface_hidden;
            }
        }
    }

    pub fn pending_replacement(&self) -> Option<&DropIntent> {
        self.input.pending.as_ref().map(|pending| &pending.intent)
    }
    pub fn input_feedback_key(&self) -> Option<&'static str> {
        self.input.feedback
    }

    pub fn drop_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        // Baker exports on a model document go to the bake import bridge.
        if self.offer_baked_mesh_maps(&paths) {
            return;
        }
        if self.material_mode
            && self.active == DocumentFamily::Mix
            && let [folder] = paths.as_slice()
            && folder.is_dir()
        {
            if self.document_busy() || self.input.pending.is_some() {
                self.input.feedback = Some("drop-busy");
                return;
            }
            let maps = std::fs::read_dir(folder).ok().and_then(|entries| {
                crate::controls::detect_material_set(
                    entries
                        .filter_map(Result::ok)
                        .filter(|entry| entry.path().is_file())
                        .map(|entry| entry.path())
                        .collect(),
                    self.material_set_extent(),
                )
            });
            if let Some(maps) = maps {
                self.request_material_set(maps);
                self.input.feedback = None;
            } else {
                self.input.feedback = Some("drop-set-invalid");
            }
            return;
        }
        if self.offer_dropped_material_set(&paths) {
            self.input.feedback = None;
            return;
        }
        match classify_drop(&paths) {
            Ok(intent) => self.request_intent(intent),
            Err(key) => self.input.feedback = Some(key),
        }
    }

    /// Interactive image replacement; startup/diagnostics can still use open_image.
    pub fn request_image(&mut self, path: std::path::PathBuf) {
        if self.material_mode && self.active == DocumentFamily::Mix {
            if self.document_busy()
                || self.input.pending.is_some()
                || self.input.image_choice.is_some()
            {
                self.input.feedback = Some("drop-busy");
                return;
            }
            self.activate_document(DocumentFamily::Material);
            self.messages.toast = Some((
                format!("{} · {}", self.family_label(), text("native-open-image")),
                std::time::Instant::now(),
            ));
        }
        self.request_captured(crate::input_locale::CapturedIntent {
            intent: DropIntent::Image(path),
            import_kind: self.workspace.material.import_kind,
            convention: self.workspace.material.normal_convention,
            linear_height: self.workspace.material.linear_height,
        });
    }

    pub fn request_intent(&mut self, intent: DropIntent) {
        self.request_captured(crate::input_locale::CapturedIntent {
            intent,
            import_kind: crate::material_ui::ImportKind::Photo,
            convention: self.workspace.material.normal_convention,
            linear_height: false,
        });
    }

    fn request_captured(&mut self, captured: crate::input_locale::CapturedIntent) {
        if self.input.image_choice.is_some()
            || self.input.pending.is_some()
            || self.projects.sending_copy
        {
            self.input.feedback = Some("drop-busy");
            return;
        }
        if matches!(captured.intent, DropIntent::NewMix)
            && self.material_mode
            && self.active != DocumentFamily::Mix
        {
            if self.document_busy() {
                self.input.feedback = Some("project-busy");
                return;
            }
            self.activate_document(DocumentFamily::Mix);
        }
        // The legacy four-node diagnostic has no project workflow; preserve its
        // immediate import contract. The shipped Simple workspace guards images.
        let modifies_mix = self.active == DocumentFamily::Mix
            && matches!(captured.intent, DropIntent::Mesh(_) | DropIntent::Image(_));
        let opening_project =
            self.material_mode && matches!(captured.intent, DropIntent::Project(_));
        if (modifies_mix || opening_project)
            && (self.document_busy() || !self.project_asset_issues().is_empty())
        {
            self.input.feedback = Some("project-busy");
            return;
        }
        if matches!(captured.intent, DropIntent::NewMix)
            || (!self.material_mode && matches!(captured.intent, DropIntent::Project(_)))
            || (self.material_mode
                && self.active == DocumentFamily::Material
                && matches!(captured.intent, DropIntent::Image(_)))
        {
            // Commit the focused gesture before assessing dirty state.
            self.action(UiAction::FocusLost);
            if self.document_dirty(false) {
                self.input.pending = Some(captured);
                self.input.feedback = None;
                return;
            }
        }
        self.execute_intent(captured);
    }

    /// Open the name and canvas dialog for an empty Mix.
    pub(crate) fn open_new_mix_dialog(&mut self) {
        if self.input.new_mix.is_none() {
            self.input.new_mix = Some(crate::input_locale::NewMixDraft {
                name: self.next_mix_name(),
                extent: 2048,
                aspect: 1,
                tall: false,
                focus: true,
            });
        }
    }

    /// "Untitled mix", or the first numbered variant no library project or
    /// open document uses.
    pub(crate) fn next_mix_name(&self) -> String {
        use crate::workspace::labels;
        let taken: Vec<String> = self
            .library
            .items
            .iter()
            .filter(|item| item.is_project())
            .map(|item| crate::library::project_name(&item.path))
            .chain(self.docs.iter().filter_map(|doc| {
                doc.projects
                    .path
                    .as_deref()
                    .map(crate::library::project_name)
                    .or_else(|| doc.projects.name.clone())
            }))
            .map(|name| name.to_lowercase())
            .collect();
        let free = |name: &str| !taken.contains(&name.to_lowercase());
        let base = labels::text("new-mix-default-name");
        if free(&base) {
            return base;
        }
        (2u32..)
            .map(|number| {
                let mut args = fluent_bundle::FluentArgs::new();
                args.set("number", number);
                labels::format("new-mix-default-name-numbered", Some(&args))
                    .replace(['\u{2068}', '\u{2069}'], "")
            })
            .find(|name| free(name))
            .expect("a free mix name")
    }

    /// The dialog's Create: start an empty mix with this name and size,
    /// after the usual unsaved-changes check.
    pub(crate) fn create_new_mix(&mut self, name: &str, extent: texelith_core::Extent) {
        self.input.new_mix = None;
        if self.input.pending.is_some() {
            self.input.feedback = Some("drop-busy");
            return;
        }
        let name = name.trim();
        let name = if name.is_empty() {
            self.next_mix_name()
        } else {
            name.to_owned()
        };
        self.input.pending_mix = Some((name, extent));
        self.request_intent(DropIntent::NewMix);
        // Only the unsaved-changes prompt keeps the request.
        if self.input.pending.is_none() {
            self.input.pending_mix = None;
        }
    }

    /// Title the document and suggest the name for its first save and export.
    pub(crate) fn set_document_name(&mut self, name: String) {
        if texelith_io::export_transactions::validate_file_names(&[&name]).is_ok() {
            let old = std::mem::replace(&mut self.export.options.material_name, name.clone());
            let base = self.export.folder_base.clone().unwrap_or_else(|| {
                crate::controls::default_export_folder(&old)
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_default()
            });
            if self.export.options.destination == base.join(&old) {
                self.export.options.destination = base.join(&name);
            }
        }
        self.projects.name = Some(name);
    }

    fn new_mix_dialog(&mut self, ctx: &egui::Context) {
        use crate::workspace::labels::text as label;
        let Some(mut draft) = self.input.new_mix.take() else {
            return;
        };
        // The Enter that opened the dialog through a focused button must not
        // also confirm it.
        let opening = draft.focus;
        let mut create = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("new-mix-dialog")).show(ctx, |ui| {
            ui.set_width(320.);
            ui.heading(label("new-mix-title"));
            egui::Grid::new("new-mix-fields")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label(label("new-mix-name"));
                    let mut field = egui::TextEdit::singleline(&mut draft.name)
                        .desired_width(200.)
                        .show(ui);
                    if std::mem::take(&mut draft.focus) {
                        use egui::text::{CCursor, CCursorRange};
                        field.state.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(0),
                            CCursor::new(draft.name.chars().count()),
                        )));
                        field.state.store(ui.ctx(), field.response.id);
                        field.response.request_focus();
                    }
                    ui.end_row();
                    ui.label(label("new-mix-aspect"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("new-mix-aspect")
                            .selected_text(format!("{}:1", draft.aspect))
                            .show_ui(ui, |ui| {
                                for ratio in [1, 2, 4, 8] {
                                    ui.selectable_value(
                                        &mut draft.aspect,
                                        ratio,
                                        format!("{ratio}:1"),
                                    );
                                }
                            });
                        ui.add_enabled_ui(draft.aspect > 1, |ui| {
                            ui.selectable_value(&mut draft.tall, false, label("new-mix-wide"));
                            ui.selectable_value(&mut draft.tall, true, label("new-mix-tall"));
                        });
                    });
                    ui.end_row();
                    ui.label(label("new-mix-resolution"));
                    egui::ComboBox::from_id_salt("new-mix-resolution")
                        .selected_text(format!("{} px", draft.extent))
                        .show_ui(ui, |ui| {
                            for size in [1024, 2048, 4096] {
                                ui.selectable_value(&mut draft.extent, size, format!("{size} px"));
                            }
                        })
                        .response
                        .on_hover_text(label("new-mix-resolution-tip"));
                    ui.end_row();
                    if draft.aspect > 1 {
                        let extent = draft.canvas_extent();
                        ui.label(label("new-mix-canvas"));
                        ui.label(format!("{} × {} px", extent.width, extent.height));
                        ui.end_row();
                    }
                });
            ui.add_space(crate::theme::SM);
            ui.horizontal(|ui| {
                cancel = ui.button(label("new-mix-cancel")).clicked();
                let button = ui.button(label("new-mix-create"));
                #[cfg(feature = "harness")]
                self.workspace
                    .layout
                    .viewport_buttons
                    .insert("new-mix-create", button.rect);
                create = button.clicked();
            });
            create |= !opening && ui.input(|input| input.key_pressed(egui::Key::Enter));
        });
        cancel |= modal.should_close();
        if create {
            self.create_new_mix(&draft.name, draft.canvas_extent());
        } else if !cancel {
            self.input.new_mix = Some(draft);
        }
    }

    pub fn resolve_dirty(&mut self, choice: DirtyChoice) {
        match choice {
            DirtyChoice::Cancel => {
                if matches!(self.pending_replacement(), Some(DropIntent::Project(_))) {
                    self.cancel_project_open();
                }
                self.input.pending_mix = None;
                self.input.pending = None;
                self.input.feedback = None;
            }
            DirtyChoice::Save
                if self.input.pending.is_some()
                    && self
                        .guarded_project_target()
                        .is_none_or(|target| target == self.active) =>
            {
                self.project_save_intent(false);
            }
            DirtyChoice::Discard => {
                if let Some(intent) = self.input.pending.take() {
                    if matches!(intent.intent, DropIntent::Project(_))
                        && self.accept_guarded_project()
                    {
                        return;
                    }
                    self.execute_intent(intent);
                }
            }
            DirtyChoice::Save => {}
        }
    }

    fn execute_intent(&mut self, captured: crate::input_locale::CapturedIntent) {
        self.input.feedback = None;
        if matches!(
            &captured.intent,
            DropIntent::NewMix
                | DropIntent::Image(_)
                | DropIntent::Project(_)
                | DropIntent::Mesh(_)
        ) {
            self.start_screen = false;
        }
        match captured.intent {
            DropIntent::NewMix => {
                let pending = self.input.pending_mix.take();
                let extent = pending.as_ref().map_or_else(
                    || texelith_core::Extent::square(self.workspace.mix.extent.unwrap_or(2048)),
                    |(_, extent)| *extent,
                );
                self.start_mix_at_extent(None, extent);
                if self.session.has_document() && self.messages.command.is_empty() {
                    self.workspace.mix.extent = Some(extent.width.max(extent.height));
                    if let Some((name, _)) = pending {
                        self.set_document_name(name);
                    }
                }
            }
            DropIntent::Image(path) if self.material_mode && self.active == DocumentFamily::Mix => {
                self.request_layer_photo(LayerPhotoKind::Material, path, None);
            }
            DropIntent::Image(path) => {
                self.workspace.material.import_kind = captured.import_kind;
                self.workspace.material.normal_convention = captured.convention;
                self.workspace.material.linear_height = captured.linear_height;
                if self.material_mode
                    && captured.import_kind == crate::material_ui::ImportKind::Photo
                    && !captured.linear_height
                    && self.input.preferred_intent.is_none()
                {
                    self.input.image_choice = Some(path);
                } else {
                    self.open_image(path);
                }
            }
            DropIntent::Project(path) => {
                self.next_import = self
                    .next_import
                    .checked_add(1)
                    .expect("import IDs exhausted");
                let source = self.locator(path);
                self.action(UiAction::Request(CommandRequest::OpenProject {
                    token: texelith_core::ProjectOpenToken(self.next_import),
                    source,
                }));
                self.input.feedback = Some("project-open-pending");
            }
            DropIntent::Batch(paths) => {
                self.input.batch = paths;
                self.input.feedback = Some("batch-offer");
            }
            DropIntent::Environment(path) => {
                self.preview.hdr_path = path.to_string_lossy().into_owned();
                self.preview.pending = Some(crate::compare::assets::Load::Hdr(path));
                self.input.feedback = Some("environment-loading");
            }
            DropIntent::Mesh(path) if self.active == DocumentFamily::Mix => {
                self.action(UiAction::FocusLost);
                let side = self.workspace.mix.extent.unwrap_or(2048);
                let extent = self.session.model_binding().map_or(
                    texelith_core::Extent {
                        width: side,
                        height: side,
                    },
                    |binding| binding.extent,
                );
                let mesh = self.locator(path);
                self.action(UiAction::Request(CommandRequest::NewModel { mesh, extent }));
            }
            DropIntent::Mesh(path) => {
                self.preview.mesh_path = path.to_string_lossy().into_owned();
                self.preview.pending = Some(crate::compare::assets::Load::Mesh(path));
                if self.session.view_state().mode == texelith_core::ViewMode::TwoD {
                    self.preview.split_view = true;
                    self.preview.fit_pending = true;
                    self.preview.revision += 1;
                    self.action(UiAction::Request(CommandRequest::SetMode {
                        mode: texelith_core::ViewMode::ThreeD,
                    }));
                }
                self.input.feedback = Some("mesh-loading");
            }
        }
    }

    /// Called before panel layout, so pointer location never gates a drop.
    pub(crate) fn global_input(&mut self, ctx: &egui::Context) {
        if self.scripted || self.input.last_frame == Some(ctx.cumulative_frame_nr()) {
            return;
        }
        self.input.last_frame = Some(ctx.cumulative_frame_nr());
        let editing = ctx.egui_wants_keyboard_input();
        if !ctx.input(|i| i.focused) {
            self.action(UiAction::FocusLost);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            let active = self.session.history().active_gesture.is_some()
                || self.session.history().active_stroke.is_some()
                || self.inspectors.armed.is_some();
            let packing_open = self.export.packing.open;
            self.action(UiAction::Escape);
            if !active {
                if self.input.new_mix.take().is_some() {
                } else if self.projects.save_picker {
                    self.projects.save_picker = false;
                } else if !self.project_asset_issues().is_empty() {
                    self.cancel_project_open();
                } else if self.input.image_choice.take().is_some() {
                    self.input.feedback = None;
                } else if self.input.pending.is_some() {
                    self.resolve_dirty(DirtyChoice::Cancel);
                } else if self.projects.batch_open {
                    self.projects.batch_open = false;
                } else if self.settings_open {
                    self.settings_open = false;
                } else if self.workspace.export_open
                    && !packing_open
                    && !self.palette.open
                    && !egui::Popup::is_any_open(ctx)
                {
                    self.workspace.export_open = false;
                } else if self.workspace.interface_hidden
                    && !self.palette.open
                    && !self.input.project_picker
                {
                    self.workspace.interface_hidden = false;
                } else {
                    self.palette.open = false;
                    self.input.project_picker = false;
                    self.input.feedback = None;
                }
            }
        }
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            if let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat,
                modifiers,
            } = event
                && self.input.pending.is_none()
                && self.input.image_choice.is_none()
                && !self.input.project_picker
                && !self.projects.save_picker
                && self.project_asset_issues().is_empty()
            {
                // Grouping is available when a layer row has keyboard focus.
                let editing = if matches!(key, egui::Key::G | egui::Key::D) {
                    ctx.text_edit_focused()
                } else {
                    editing
                };
                let Some(action) = shortcut_with_physical_key(
                    key,
                    physical_key,
                    modifiers,
                    editing,
                    self.palette.open,
                ) else {
                    continue;
                };
                if !self.material_mode
                    && matches!(
                        action,
                        InputAction::SelectPaintTool(_)
                            | InputAction::SelectMixTool
                            | InputAction::AdjustBrush { .. }
                            | InputAction::ToggleInterface
                            | InputAction::ToggleLibrary
                            | InputAction::GroupLayers { .. }
                            | InputAction::DuplicateLayer
                            | InputAction::AddPaintMask { .. }
                    )
                {
                    continue;
                }
                // Over the 3D viewport, F frames it instead of picking Fill.
                if action == InputAction::SelectPaintTool(crate::inspectors::PaintTool::Fill)
                    && self.f_frames_viewport(ctx)
                {
                    ctx.input_mut(|i| i.consume_key(modifiers, key));
                    if !repeat {
                        self.reset_viewport_camera();
                    }
                    continue;
                }
                if action == InputAction::ToggleInterface {
                    if self.start_screen {
                        continue;
                    }
                    // egui reads Tab for traversal before panel code can consume the key.
                    // Clear that request only when the shortcut owns Tab in an unfocused UI.
                    ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                }
                if repeat && !matches!(action, InputAction::AdjustBrush { .. }) {
                    continue;
                }
                ctx.input_mut(|i| {
                    i.consume_key(modifiers, key);
                });
                self.input_action(action);
            }
        }
        let paths = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>()
        });
        if !paths.is_empty() {
            if let [path] = paths.as_slice()
                && crate::controls::is_material_map(path)
                && let Some(node) = self.workspace.mix.mask_view
                && self
                    .workspace
                    .layout
                    .mask_drop
                    .is_some_and(|rect| ctx.pointer_latest_pos().is_some_and(|p| rect.contains(p)))
            {
                self.request_mask_image(node, None, path.clone());
                return;
            }
            self.drop_paths(paths);
        }
    }

    pub(crate) fn input_dialogs(&mut self, root: &mut egui::Ui) {
        self.show_material_set_picker(root.ctx());
        self.show_library_management(root.ctx());
        let ctx = root.ctx().clone();
        self.project_batch_dialogs(&ctx);
        if self.projects.save_picker || !self.project_asset_issues().is_empty() {
            return;
        }
        if self.input.new_mix.is_some() {
            self.new_mix_dialog(&ctx);
        } else if self.input.image_choice.is_some() {
            use texelith_core::MaterialIntent::{Tileable, UvTexture};
            egui::Modal::new(egui::Id::unique("photo-intent")).show(&ctx, |ui| {
                ui.heading(text("image-intent"));
                let default = self.default_image_intent();
                for (intent, key) in [(Tileable, "intent-tileable"), (UvTexture, "intent-uv")] {
                    if ui
                        .add_sized(
                            [250., 38.],
                            egui::Button::new(text(key)).selected(intent == default),
                        )
                        .clicked()
                    {
                        let path = self.input.image_choice.take().expect("pending photo");
                        self.input.preferred_intent = Some(intent);
                        self.open_image_with_intent(path, intent);
                    }
                }
                if ui.button(text("cancel")).clicked() {
                    self.input.image_choice = None;
                }
            });
        } else if self.preview.mesh_hint == crate::compare::MeshHint::Visible
            && self.input.pending.is_none()
            && self.session.material_intent() == texelith_core::MaterialIntent::Tileable
        {
            egui::Window::new(text("image-intent"))
                .collapsible(false)
                .show(root, |ui| {
                    if ui.button(text("uv-mesh-hint")).clicked() {
                        self.action(UiAction::Request(CommandRequest::SetMaterialIntent {
                            intent: texelith_core::MaterialIntent::UvTexture,
                        }));
                        self.preview.mesh_hint = crate::compare::MeshHint::Dismissed;
                    }
                    if ui.button(text("cancel")).clicked() {
                        self.preview.mesh_hint = crate::compare::MeshHint::Dismissed;
                    }
                });
        } else if self.input.pending.is_some() {
            egui::Modal::new(egui::Id::unique("dirty-replacement")).show(&ctx, |ui| {
                ui.set_max_width(420.0);
                let target = self.guarded_project_target().unwrap_or(self.active);
                ui.heading(format!(
                    "{} · {}",
                    Self::document_label(target),
                    text("dirty-title")
                ));
                ui.label(text("dirty-message"));
                if let Some(key) = self.input.feedback {
                    ui.label(text(key));
                }
                ui.horizontal(|ui| {
                    for (key, choice) in [
                        ("save", DirtyChoice::Save),
                        ("discard", DirtyChoice::Discard),
                        ("cancel", DirtyChoice::Cancel),
                    ] {
                        if (choice != DirtyChoice::Save || target == self.active)
                            && ui.button(text(key)).clicked()
                        {
                            self.resolve_dirty(choice);
                        }
                    }
                });
            });
        } else if self.input.project_picker {
            egui::Modal::new(egui::Id::unique("project-picker")).show(&ctx, |ui| {
                ui.heading(text("project-open"));
                ui.label(text("project-path"));
                ui.text_edit_singleline(&mut self.input.project_path);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.input.project_path.is_empty(),
                            egui::Button::new(text("open")),
                        )
                        .clicked()
                    {
                        let path = self.input.project_path.clone().into();
                        if matches!(classify_drop(&[path]), Ok(DropIntent::Project(_))) {
                            self.input.project_picker = false;
                            self.drop_paths(vec![self.input.project_path.clone().into()]);
                        } else {
                            self.input.feedback = Some("drop-unsupported");
                        }
                    }
                    if ui.button(text("cancel")).clicked() {
                        self.input.project_picker = false;
                    }
                });
                if let Some(key) = self.input.feedback {
                    ui.label(text(key));
                }
            });
        } else if let Some(key) = self.input.feedback {
            egui::Window::new(text("commands"))
                .id(egui::Id::unique("input-feedback"))
                .collapsible(false)
                .show(root, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(text(key));
                    if key == "batch-offer" && ui.button(text("batch-add")).clicked() {
                        self.projects.batch_open = true;
                        self.input.feedback = None;
                    }
                    if ui.button(text("cancel")).clicked() {
                        self.input.feedback = None;
                        self.input.batch.clear();
                    }
                });
        }
        let hovered = ctx.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !hovered.is_empty() {
            let key = match classify_drop(&hovered) {
                Ok(DropIntent::NewMix) => unreachable!("file drops cannot create an empty mix"),
                Ok(DropIntent::Image(_)) if self.active == DocumentFamily::Mix => "drop-mix-photo",
                Ok(DropIntent::Image(_)) => "drop-image",
                Ok(DropIntent::Project(_)) => "drop-project",
                Ok(DropIntent::Batch(_)) => "drop-batch",
                Ok(DropIntent::Environment(_)) => "drop-environment",
                Ok(DropIntent::Mesh(_)) if self.active == DocumentFamily::Mix => "drop-mix-mesh",
                Ok(DropIntent::Mesh(_)) => "drop-mesh",
                Err(_)
                    if self.active == DocumentFamily::Mix
                        && matches!(hovered.as_slice(), [path] if path.is_dir()) =>
                {
                    "drop-mix-set"
                }
                Err(key) => key,
            };
            egui::Area::new(egui::Id::unique("global-drop-feedback"))
                .order(egui::Order::Tooltip)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .interactable(false)
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(text(key));
                    });
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dirty_intent_captures_typed_import_and_global_drop_uses_photo() {
        let mut c = crate::input_locale::contract::fixture().unwrap();
        c.workspace.material.import_kind = crate::material_ui::ImportKind::Normal;
        c.workspace.material.normal_convention = texelith_core::NormalConvention::DirectX;
        c.request_image("normal.png".into());
        c.workspace.material.import_kind = crate::material_ui::ImportKind::Height;
        c.workspace.material.normal_convention = texelith_core::NormalConvention::OpenGl;
        c.resolve_dirty(DirtyChoice::Discard);
        assert_eq!(
            c.workspace.material.import_kind,
            crate::material_ui::ImportKind::Normal
        );
        assert_eq!(
            c.workspace.material.normal_convention,
            texelith_core::NormalConvention::DirectX
        );
        assert!(matches!(
            c.take_effects().as_slice(),
            [Effect::LoadImage { .. }]
        ));
        c.drop_paths(vec!["photo.jpg".into()]);
        c.resolve_dirty(DirtyChoice::Discard);
        assert_eq!(
            c.workspace.material.import_kind,
            crate::material_ui::ImportKind::Photo
        );
        assert!(!c.workspace.material.linear_height);
        assert!(matches!(
            c.take_effects().as_slice(),
            [Effect::LoadImage { .. }]
        ));
    }
}

#[cfg(test)]
mod drop_routing_tests {
    use super::*;
    use std::fs;

    #[test]
    fn mix_photo_and_folder_drops_add_layers_and_material_photo_leaves_mix_intact() {
        let root_fixture = crate::test_support::unique_temp_dir("drop-pbr");
        let root = root_fixture.path().to_path_buf();
        // Detection uses filenames. The IO worker decodes after the layer request.
        fs::write(root.join("brick_albedo.jpg"), []).unwrap();
        fs::write(root.join("brick_normal.jpg"), []).unwrap();

        let mut c = Controls::new_material();
        c.start_mix(Some(crate::library::SOLIDS[0].1), 1024);
        c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
        c.drop_paths(vec!["photo.jpg".into()]);
        let effects = c.take_effects();
        let [Effect::LoadLayerPhoto { token, .. }] = effects.as_slice() else {
            panic!("Mix photo should issue a layer import");
        };
        let token = *token;
        c.complete_layer_photo(
            LayerPhotoKind::Material,
            token,
            SourceDescriptor {
                content_hash: [9; 32],
                extent: Extent::new(64, 64).unwrap(),
                interpretation: InputInterpretation::SrgbPhoto,
            },
        )
        .unwrap();
        let mix = c.session.snapshot();
        let undo = c.session.history().undo_entries;
        assert_eq!(c.active, DocumentFamily::Mix);
        c.drop_paths(vec![root]);
        assert!(matches!(
            c.take_effects().as_slice(),
            [Effect::LoadMaterialSet { .. }]
        ));
        c.batch.interactive_import = None;

        c.activate_document(DocumentFamily::Material);
        c.input.preferred_intent = Some(texelith_core::MaterialIntent::Tileable);
        c.drop_paths(vec!["replacement.jpg".into()]);
        let effects = c.take_effects();
        let [Effect::LoadImage { token, .. }] = effects.as_slice() else {
            panic!("Material photo should start a new material");
        };
        let token = *token;
        c.complete_import(
            token,
            SourceDescriptor {
                content_hash: [3; 32],
                extent: Extent::new(64, 64).unwrap(),
                interpretation: InputInterpretation::SrgbPhoto,
            },
        )
        .unwrap();
        assert_eq!(c.active, DocumentFamily::Material);

        c.activate_document(DocumentFamily::Mix);
        assert_eq!(c.session.snapshot(), mix);
        assert_eq!(c.session.history().undo_entries, undo);
    }
}
