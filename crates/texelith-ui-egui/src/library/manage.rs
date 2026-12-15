//! Context actions shared by the library grid and the mask preset menu.
use super::{LibraryState, path_key, same_path};
use crate::{
    controls::Controls,
    workspace::labels::{format, text},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(crate) struct Target {
    pub name: String,
    path: Option<PathBuf>,
    key: String,
}

impl Target {
    pub(crate) fn file(name: String, path: PathBuf) -> Self {
        let key = super::normalized_path_key(&path);
        Self {
            name,
            path: Some(path),
            key,
        }
    }

    pub(crate) fn builtin(name: String, key: &str) -> Self {
        Self {
            name,
            path: None,
            key: format!("builtin:{key}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owned {
    Project(&'static str),
    Smart,
    Mask,
}

#[derive(PartialEq, Eq)]
pub(crate) enum Choice {
    Add,
    Atlas,
    /// Add with a black mask and this generator inside (A-1).
    Masked(texelith_core::GeneratorPreset),
}

pub(crate) struct MenuOptions {
    pub add_key: &'static str,
    pub can_add: bool,
    pub can_atlas: bool,
    pub normal: Option<texelith_core::NormalConvention>,
    /// Offer "Add masked" with a generator (material items only).
    pub masked: bool,
}

enum Operation {
    Delete,
    Hide,
    Rename(String),
}

pub(crate) struct Dialog {
    target: Target,
    operation: Operation,
    focus_name: bool,
}

impl LibraryState {
    pub(crate) fn hidden(&self, target: &Target) -> bool {
        self.settings.hidden.contains(&target.key)
    }

    pub(crate) fn visible(&self, target: &Target) -> bool {
        self.settings.show_hidden || !self.hidden(target)
    }

    pub(crate) fn project_at(&self, mut path: PathBuf) -> Option<PathBuf> {
        for _ in 0..=self.settings.renamed_projects.len() {
            if path.is_file() {
                return Some(path);
            }
            path = self
                .settings
                .renamed_projects
                .get(&path_key(&path))?
                .clone();
        }
        None
    }

    fn owned(&self, path: &Path) -> Option<Owned> {
        let root = self.default_folder.as_deref()?;
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        let parent = path.parent()?;
        let meta = fs::symlink_metadata(path).ok()?;
        let actual_parent = fs::canonicalize(path).ok()?;
        if meta.file_type().is_symlink() || !same_path(parent, actual_parent.parent()?) {
            return None;
        }
        if meta.is_file() && same_path(parent, root) {
            return super::project_suffix(&name).map(Owned::Project);
        }
        if meta.is_dir() && same_path(parent.parent()?, root) {
            let matches = |folder, suffix| {
                parent.file_name().is_some_and(|p| p == folder)
                    && name.ends_with(suffix)
                    && !fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink())
                    && fs::canonicalize(parent)
                        .ok()
                        .and_then(|p| p.parent().map(Path::to_path_buf))
                        .is_some_and(|p| same_path(&p, root))
            };
            if matches(super::smart::FOLDER, super::smart::SUFFIX) {
                return Some(Owned::Smart);
            }
            if matches(super::masks::FOLDER, super::masks::SUFFIX) {
                return Some(Owned::Mask);
            }
        }
        None
    }
}

impl Controls {
    pub(crate) fn library_item_menu(
        &mut self,
        response: &egui::Response,
        target: &Target,
        options: MenuOptions,
        parent_menu: Option<&egui::Ui>,
    ) -> Option<Choice> {
        let MenuOptions {
            add_key,
            can_add,
            can_atlas,
            normal,
            masked,
        } = options;
        let hidden = self.library.hidden(target);
        let owned = || {
            target
                .path
                .as_deref()
                .and_then(|path| self.library.owned(path))
        };
        let busy = || {
            target
                .path
                .as_deref()
                .is_some_and(|path| self.library_path_busy(path))
        };
        let mut choice = None;
        let mut operation = None;
        let mut restore = false;
        let mut reveal = false;
        let mut normal_change = None;
        #[cfg(any(test, feature = "harness"))]
        let mut delete_button = None;
        let menu = |ui: &mut egui::Ui| {
            let owned = owned();
            if ui
                .add_enabled(can_add, egui::Button::new(text(add_key)))
                .clicked()
            {
                choice = Some(Choice::Add);
                ui.close();
            }
            if masked {
                ui.add_enabled_ui(can_add, |ui| {
                    ui.menu_button(text("library-add-masked"), |ui| {
                        if let Some(preset) = crate::workspace::generator_menu_entries(ui) {
                            choice = Some(Choice::Masked(preset));
                            ui.close();
                        }
                    });
                });
            }
            if can_atlas
                && ui
                    .add_enabled(can_add, egui::Button::new(text("library-add-atlas")))
                    .clicked()
            {
                choice = Some(Choice::Atlas);
                ui.close();
            }
            if let Some(default) = normal {
                use texelith_core::NormalConvention::{DirectX, OpenGl};
                let override_value = self
                    .library
                    .settings
                    .normal_conventions
                    .get(&target.key)
                    .copied();
                ui.menu_button(text("library-normal-convention"), |ui| {
                    for (value, label) in [
                        (
                            None,
                            format!(
                                "{} ({})",
                                text("library-normal-auto"),
                                if default == OpenGl {
                                    "OpenGL"
                                } else {
                                    "DirectX"
                                }
                            ),
                        ),
                        (Some(OpenGl), "OpenGL".into()),
                        (Some(DirectX), "DirectX".into()),
                    ] {
                        if ui
                            .selectable_label(override_value == value, label)
                            .clicked()
                        {
                            normal_change = Some(value);
                            ui.close();
                        }
                    }
                });
            }
            if target.path.is_some() {
                if ui.button(text("library-show-explorer")).clicked() {
                    reveal = true;
                    ui.close();
                }
                if owned.is_some() {
                    let busy = busy();
                    if ui
                        .add_enabled(!busy, egui::Button::new(text("library-rename")))
                        .on_disabled_hover_text(text("library-item-in-use"))
                        .clicked()
                    {
                        operation = Some(Operation::Rename(target.name.clone()));
                        ui.close();
                    }
                    let delete = ui
                        .add_enabled(
                            !busy && cfg!(windows),
                            egui::Button::new(text("library-delete")),
                        )
                        .on_disabled_hover_text(text(if busy {
                            "library-item-in-use"
                        } else {
                            "library-recycle-unavailable"
                        }));
                    #[cfg(any(test, feature = "harness"))]
                    {
                        delete_button = Some(delete.rect);
                    }
                    if delete.clicked() {
                        operation = Some(Operation::Delete);
                        ui.close();
                    }
                }
            }
            if owned.is_none()
                && ui
                    .button(text(if hidden {
                        "library-restore"
                    } else {
                        "library-hide-item"
                    }))
                    .clicked()
            {
                if hidden {
                    restore = true;
                } else {
                    operation = Some(Operation::Hide);
                }
                ui.close();
            }
        };
        if let Some(parent) = parent_menu {
            // A second root popup would dismiss the preset picker. Open a
            // child menu only on secondary click and keep it in the same hierarchy.
            use egui::containers::menu::{MenuState, SubMenu};
            let id = SubMenu::id_from_widget_id(response.id);
            if response.secondary_clicked() {
                MenuState::mark_shown(parent.ctx(), id);
                MenuState::from_ui(parent, |state, _| state.open_item = Some(id));
            }
            if MenuState::from_ui(parent, |state, _| state.open_item == Some(id)) {
                SubMenu::new().show(parent, response, menu);
            }
        } else {
            response.context_menu(menu);
        }
        if response.has_focus()
            && self.library.management.is_none()
            && response
                .ctx
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
        {
            operation = if owned().is_some() {
                (!busy() && cfg!(windows)).then_some(Operation::Delete)
            } else {
                (!hidden).then_some(Operation::Hide)
            };
        }
        if restore {
            self.library.settings.hidden.remove(&target.key);
            self.library.save_settings();
        }
        if let Some(value) = normal_change {
            if let Some(convention) = value {
                self.library
                    .settings
                    .normal_conventions
                    .insert(target.key.clone(), convention);
            } else {
                self.library.settings.normal_conventions.remove(&target.key);
            }
            self.library.save_settings();
        }
        if reveal
            && self.native_files.enabled
            && let Some(path) = &target.path
            && let Err(error) = crate::controls::reveal_in_file_manager(path)
        {
            self.library.feedback = error.to_string();
        }
        if let Some(operation) = operation {
            self.library.management = Some(Dialog {
                target: target.clone(),
                operation,
                focus_name: true,
            });
        }
        #[cfg(any(test, feature = "harness"))]
        if delete_button.is_some() {
            self.library.delete_button = delete_button;
        }
        choice
    }

    pub(crate) fn show_library_management(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.library.management.take() else {
            return;
        };
        let mut args = fluent_bundle::FluentArgs::new();
        args.set("name", dialog.target.name.as_str());
        let modal = egui::Modal::new(egui::Id::unique("library-manage-item")).show(ctx, |ui| {
            ui.set_width(330.);
            let (title, prompt) = match &mut dialog.operation {
                Operation::Delete => ("library-delete", "library-delete-prompt"),
                Operation::Hide => ("library-hide-item", "library-hide-prompt"),
                Operation::Rename(_) => ("library-rename", "library-rename-prompt"),
            };
            ui.heading(text(title));
            ui.label(format(prompt, Some(&args)));
            let mut submit_name = false;
            if let Operation::Rename(name) = &mut dialog.operation {
                let mut field = egui::TextEdit::singleline(name).show(ui);
                if std::mem::take(&mut dialog.focus_name) {
                    use egui::text::{CCursor, CCursorRange};
                    field.state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(name.chars().count()),
                    )));
                    field.state.store(ui.ctx(), field.response.id);
                    field.response.request_focus();
                }
                submit_name =
                    field.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
            ui.horizontal(|ui| {
                let apply = ui.button(text(title)).clicked() || submit_name;
                let cancel = ui.button(text("library-bake-cancel")).clicked();
                (apply, cancel)
            })
            .inner
        });
        let (apply, cancel) = modal.inner;
        if apply {
            let result = self.apply_library_management(dialog);
            self.library.feedback.clear();
            self.library.save_settings();
            if let Err(error) = result {
                self.messages.command.clone_from(&error);
                self.library.feedback = error;
            }
        } else if !cancel && !modal.should_close() {
            self.library.management = Some(dialog);
        }
    }

    fn library_path_busy(&self, path: &Path) -> bool {
        self.project_busy()
            || self.library.smart.busy()
            || self
                .library
                .running
                .as_ref()
                .is_some_and(|(job, _)| same_path(&job.source, path))
            || self.library.queue.iter().any(|job| {
                job.purpose != super::BakePurpose::Thumbnail && same_path(&job.source, path)
            })
            || self
                .docs
                .iter()
                .any(|doc| doc.projects.uses_library_path(path))
    }

    fn apply_library_management(&mut self, dialog: Dialog) -> Result<(), String> {
        if matches!(dialog.operation, Operation::Hide) {
            if dialog
                .target
                .path
                .as_deref()
                .and_then(|p| self.library.owned(p))
                .is_none()
            {
                self.library.settings.hidden.insert(dialog.target.key);
            }
            return Ok(());
        }
        let path = dialog
            .target
            .path
            .ok_or_else(|| text("library-item-unavailable"))?;
        let owned = self
            .library
            .owned(&path)
            .ok_or_else(|| text("library-item-unavailable"))?;
        if self.library_path_busy(&path) {
            return Err(text("library-item-in-use"));
        }
        self.library
            .queue
            .retain(|job| !same_path(&job.source, &path));
        let result = match dialog.operation {
            Operation::Delete => self.recycle_item(&path, owned),
            Operation::Rename(name) => self.rename_library_item(&path, owned, name.trim()),
            Operation::Hide => unreachable!(),
        };
        self.refresh_library();
        result
    }

    fn recycle_item(&mut self, path: &Path, owned: Owned) -> Result<(), String> {
        let mut paths = vec![path.to_path_buf()];
        if matches!(owned, Owned::Project(_)) {
            if let Some(thumb) = project_thumbnail(path) {
                paths.push(thumb);
            }
            if let Some(cache) = self.unshared_bake_cache(path) {
                paths.push(cache);
            }
        }
        let result = texelith_io::recycle_library_paths(&paths).map_err(|e| e.to_string());
        if !path.exists() {
            self.library
                .settings
                .recent
                .retain(|old| !same_path(old, path));
            self.library.digests.remove(&path_key(path));
        }
        result
    }

    fn unshared_bake_cache(&self, path: &Path) -> Option<PathBuf> {
        let digest = self.library.digests.get(&path_key(path))?;
        let cache = super::normal_path(self.library.default_folder.as_ref()?)
            .join(super::CACHE_FOLDER)
            .join(super::hex(digest));
        let shared = self.library.items.iter().any(|item| {
            matches!(item.kind, super::ItemKind::Project { digest: Some(other) } if &other == digest)
                && !same_path(&item.path, path)
        });
        let in_use = self
            .docs
            .iter()
            .any(|doc| doc.projects.uses_library_path(&cache));
        (cache.is_dir() && super::normal_path(&cache) == cache && !shared && !in_use)
            .then_some(cache)
    }

    fn rename_library_item(&mut self, path: &Path, owned: Owned, name: &str) -> Result<(), String> {
        let suffix = match owned {
            Owned::Project(suffix) => suffix,
            Owned::Smart => super::smart::SUFFIX,
            Owned::Mask => super::masks::SUFFIX,
        };
        if !texelith_core::SmartMaterial::valid_name(name) {
            return Err(text("smart-invalid-name"));
        }
        let file = format!("{name}{suffix}");
        texelith_io::export_transactions::validate_file_names(&[name, file.as_str()])
            .map_err(|e| e.to_string())?;
        let target = path.with_file_name(file);
        if target == path {
            return Ok(());
        }
        let key = path_key(path);
        let thumb = matches!(owned, Owned::Project(_))
            .then(|| project_thumbnail(path))
            .flatten();
        let new_thumb = super::thumbnail_path(&target);
        if target.exists() || (matches!(owned, Owned::Project(_)) && new_thumb.exists()) {
            return Err(text("library-name-taken"));
        }
        fs::rename(path, &target).map_err(|e| e.to_string())?;
        if let Some(thumb) = thumb
            && let Err(error) = fs::rename(thumb, new_thumb)
        {
            return Err(rollback(error.to_string(), &target, path));
        }
        if owned == Owned::Smart
            && let Err(error) = super::smart::rename_manifest(&target, name)
        {
            return Err(rollback(error, &target, path));
        }
        if matches!(owned, Owned::Project(_)) {
            for recent in &mut self.library.settings.recent {
                if path_key(recent) == key {
                    *recent = target.clone();
                }
            }
            self.library.settings.renamed_projects.insert(key, target);
        }
        Ok(())
    }
}

fn project_thumbnail(project: &Path) -> Option<PathBuf> {
    let thumb = super::thumbnail_path(project);
    let shared = [super::PROJECT_SUFFIX, super::LEGACY_PROJECT_SUFFIX]
        .into_iter()
        .map(|suffix| project.with_file_name(format!("{}{suffix}", super::project_name(project))))
        .any(|other| !same_path(project, &other) && other.is_file());
    (thumb.is_file() && !shared).then_some(thumb)
}

fn rollback(error: String, from: &Path, to: &Path) -> String {
    match fs::rename(from, to) {
        Ok(()) => error,
        Err(rollback) => format!("{error}\n{}: {rollback}", from.display()),
    }
}
