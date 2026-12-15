//! Evidence run for the pack polish and recovery work (`--snapshot-a2`):
//! per-channel invert with colour-space warnings, the import checklist, a
//! Unity mask map unpacked and repacked, edge padding before and after on a
//! cut-out, the Terrain3D layout and the recovery dialog. Sets are generated
//! from the CC0 photos passed on the command line.
use crate::{command_adapter::UiAction, controls::Controls};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use texelith_core::{
    CommandRequest,
    pack::{EnginePreset, Padding},
};

const NAMES: [&str; 9] = [
    "a2-pack-invert-colour-space",
    "a2-pack-import-checklist",
    "a2-pack-unpack-maskmap",
    "a2-pack-unpack-to-unreal-orm",
    "a2-pack-dilation-before",
    "a2-pack-dilation-after",
    "a2-pack-terrain3d",
    "a2-recovery-dialog",
    "a2-recovery-recovered",
];

#[derive(Default)]
pub(crate) struct Driver {
    stage: usize,
    started: Option<Instant>,
    requested: bool,
    pub(crate) last_capture_at: Option<Instant>,
    root: Option<PathBuf>,
    /// The recovery stage writes a copy first, then restarts autosave.
    copy_written: bool,
}

fn evidence_root() -> PathBuf {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence/a2-snapshot");
    crate::test_support::unique_directory(&parent, "run").expect("evidence folder")
}

impl Driver {
    fn select_set(c: &mut Controls, name: &str) {
        if let Some(index) = c.pack.sets.iter().position(|set| set.name == name) {
            c.pack.selected_set = index;
        }
    }

    /// Set up stage `stage`; the capture follows once things settle.
    fn begin(&mut self, c: &mut Controls, photos: &Path) {
        match self.stage {
            0 => {
                let root = evidence_root();
                let folders = super::snapshots::write_a2_fixtures(photos, &root.join("inputs"))
                    .expect("a2 fixture sets");
                self.root = Some(root);
                c.close_palette();
                c.open_pack();
                c.pack_add_paths(folders);
                c.pack.select_preset(EnginePreset::Unreal);
                c.pack.selected_output = 2;
                // Occlusion stored inverted: the chip shows "R 1−AO".
                c.pack.toggle_invert(2, 0);
                // sRGB ticked on a data map: the one mistake the panel explains.
                c.pack.profile.outputs[2].srgb = true;
            }
            1 => c.pack.scroll_to_checklist = true,
            2 => {
                c.pack.toggle_invert(2, 0);
                c.pack.select_preset(EnginePreset::Separate);
                c.pack.selected_output = 2;
            }
            3 => {
                c.pack.select_preset(EnginePreset::Unreal);
                c.pack.selected_output = 2;
            }
            4 => {
                c.pack.profile.padding = Padding::Off;
                c.pack.selected_output = 0;
            }
            5 => c.pack.profile.padding = Padding::Px16,
            6 => {
                c.pack.profile.padding = Padding::default();
                c.pack.select_preset(EnginePreset::GodotTerrain3D);
                c.pack.selected_output = 1;
                c.pack.view.channel = Some(3);
            }
            7 => {
                c.pack.view = Default::default();
                c.pack.active = false;
                c.activate_document(crate::controls::DocumentFamily::Mix);
                c.start_mix(Some(crate::library::SOLIDS[3].1), 1024);
                c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
                c.projects.name = Some("Rusty crate".into());
                let dir = self.root.as_ref().unwrap().join("recovery-run-1");
                c.autosave.dir = Some(dir);
                c.autosave.minutes = 0;
                c.autosave_document();
            }
            _ => c.recover_entry(0),
        }
    }

    /// The recovery stage: once the copy is written, start a "new run" on a
    /// copy of the folder, with the document already closed.
    fn restart_autosave(&mut self, c: &mut Controls) {
        let root = self.root.clone().unwrap();
        let (first, second) = (root.join("recovery-run-1"), root.join("recovery-run-2"));
        std::fs::create_dir_all(&second).expect("second recovery folder");
        for entry in std::fs::read_dir(&first).into_iter().flatten().flatten() {
            let _ = std::fs::copy(entry.path(), second.join(entry.file_name()));
        }
        let revisions = (c.session.document_revision(), c.session.view_revision());
        let _ = c.session.mark_project_saved(revisions.0, revisions.1);
        c.autosave = Default::default();
        c.enable_autosave(Some(second));
        c.autosave.minutes = 0;
        self.copy_written = true;
    }

    fn ready(&mut self, c: &mut Controls) -> bool {
        let pack = !c.pack.busy() && c.pack.preview_current() && c.pack.sets.len() == 4;
        match self.stage {
            0 => {
                if pack {
                    Self::select_set(c, "red_brick_03");
                }
                pack && c.pack.selected().is_some_and(|s| s.name == "red_brick_03")
            }
            2 | 3 => {
                Self::select_set(c, "RustyCrate");
                pack
            }
            4 | 5 => {
                Self::select_set(c, "Leaf");
                pack
            }
            6 => {
                Self::select_set(c, "ground_rock");
                pack
            }
            7 => {
                if !self.copy_written && !c.autosave.busy() {
                    self.restart_autosave(c);
                }
                self.copy_written && c.autosave.layout.window.is_some()
            }
            8 => {
                !c.autosave.dialog
                    && !c.project_busy()
                    && c.family_dirty(crate::controls::DocumentFamily::Mix)
            }
            _ => pack,
        }
    }

    /// Advance one frame; true when every capture is written.
    pub(crate) fn tick(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        photos: &Path,
        captures: &crate::material_ui::snapshots::Captures,
    ) -> bool {
        ctx.request_repaint_after(Duration::from_millis(30));
        let Some(&name) = NAMES.get(self.stage) else {
            return true;
        };
        if self.requested && captures.lock().unwrap().contains_key(name) {
            self.stage += 1;
            self.started = None;
            self.requested = false;
            self.last_capture_at = Some(Instant::now());
            return self.stage >= NAMES.len();
        }
        let Some(started) = self.started else {
            self.begin(c, photos);
            self.started = Some(Instant::now());
            return false;
        };
        if !self.requested && self.ready(c) && started.elapsed() > Duration::from_millis(900) {
            let captures = captures.clone();
            let name = name.to_owned();
            ctx.request_screenshot(move |image| {
                captures.lock().unwrap().insert(name, image);
            });
            self.requested = true;
        }
        false
    }
}
