//! Pack & optimize evidence: the start card, sets generated from CC0 photos
//! in four naming styles, channel isolation, BC5 comparison, the VRAM panel
//! and an export summary.
use super::*;
use texelith_core::pack::{EnginePreset, PackFormat};

const NAMES: [&str; 17] = [
    "pack-start-screen",
    "pack-set-list-warnings",
    "pack-orm-rgb",
    "pack-orm-red-occlusion",
    "pack-orm-green-roughness",
    "pack-normal-bc5-compressed",
    "pack-normal-bc5-difference",
    "pack-vram-formats",
    "pack-unity-maskmap-smoothness",
    "pack-export-summary",
    "b4-original",
    "b4-bc7-compressed",
    "b4-bc7-difference",
    "b4-bc1-compressed",
    "b4-bc1-difference",
    "b4-vram",
    "b4-formats",
];

pub(super) const PACK_CAPTURES: usize = NAMES.len();

impl Driver {
    pub(super) fn gallery_pack(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        photos: &std::path::Path,
        captures: &Captures,
    ) -> StepResult {
        if self.step.started.is_none() {
            let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/evidence/pack-snapshot");
            let inputs = crate::test_support::unique_directory(&parent, "gallery")
                .map(|path| crate::library::normal_path(&path))
                .expect("Pack gallery input folder");
            crate::pack::snapshots::write_fixture_sets(photos, &inputs)
                .expect("Pack gallery fixture sets");
            c.open_pack();
            c.pack.output_folder = Some("Textures/Engine".into());
            c.pack.select_preset(EnginePreset::Unreal);
            assert!(c.pack.set_format(2, PackFormat::DdsBc7));
            c.pack.selected_output = 2;
            c.pack.view.channel = Some(1);
            c.pack.view.compressed = true;
            c.pack_add_paths(vec![inputs]);
            self.step.started = Some(Instant::now());
            self.last_capture_at = self.step.started;
        }
        let ready = !c.pack.busy() && c.pack.sets.len() == 4 && c.pack.preview_current();
        if self.capture_when(ctx, captures, "pack", ready) {
            StepResult::Complete
        } else {
            ctx.request_repaint_after(Duration::from_millis(33));
            StepResult::Pending
        }
    }

    pub(super) fn pack(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        photos: &std::path::Path,
        captures: &Captures,
    ) -> StepResult {
        let Some(&name) = NAMES.get(self.stage) else {
            return StepResult::Complete;
        };
        if self.capture_complete(captures, name) {
            if self.stage + 1 < NAMES.len() {
                return StepResult::Advance;
            }
            assert!(
                self.failures.is_empty(),
                "pack snapshot scenario failed: {:?}",
                self.failures
            );
            return StepResult::Complete;
        }
        if self.step.started.is_none() {
            match self.stage {
                0 => {
                    c.close_palette();
                    c.start_screen = true;
                }
                1 => {
                    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../target/evidence/pack-snapshot");
                    let inputs = crate::test_support::unique_directory(&parent, "inputs")
                        .map(|path| crate::library::normal_path(&path))
                        .expect("pack snapshot input folder");
                    // Exports go next to the inputs, chosen only before the
                    // export; the captures before it show the default folder.
                    self.pack_output = Some(inputs.with_file_name(format!(
                        "{}-output",
                        inputs.file_name().unwrap().to_string_lossy()
                    )));
                    crate::pack::snapshots::write_fixture_sets(photos, &inputs)
                        .expect("pack snapshot fixture sets");
                    c.open_pack();
                    c.pack.output_folder = Some(crate::controls::default_export_folder("Pack"));
                    c.pack_add_paths(vec![inputs]);
                    // Megascans-style set: gloss, unknown normal, mixed sizes, cavity.
                    c.pack.selected_set = 1;
                    c.pack.selected_output = 2;
                }
                2 => c.pack.selected_set = 0,
                3 => c.pack.view.channel = Some(0),
                4 => c.pack.view.channel = Some(1),
                5 => {
                    c.pack.view.channel = None;
                    c.pack.set_format(1, PackFormat::DdsBc5);
                    c.pack.selected_output = 1;
                    c.pack.view.compressed = true;
                }
                6 => c.pack.view.difference = true,
                7 => {
                    c.pack.view = Default::default();
                    c.pack.set_format(0, PackFormat::DdsRgba8);
                    c.pack.set_format(2, PackFormat::Ktx2);
                    c.pack.selected_output = 2;
                }
                8 => {
                    c.pack.select_preset(EnginePreset::UnityUrpHdrp);
                    c.pack.selected_output = 2;
                    c.pack.view.channel = Some(3);
                }
                9 => {
                    c.pack.view = Default::default();
                    c.pack.select_preset(EnginePreset::Unreal);
                    // sRGB base colour, linear data maps, both containers.
                    c.pack.set_format(0, PackFormat::DdsRgba8);
                    c.pack.set_format(1, PackFormat::DdsBc5);
                    c.pack.set_format(2, PackFormat::Ktx2);
                    c.pack.set_format(3, PackFormat::Ktx2Bc4);
                    c.pack.selected_output = 1;
                    c.pack.output_folder = self.pack_output.clone();
                    c.pack.start_export(false).expect("pack snapshot export");
                }
                10 => {
                    c.pack.view = Default::default();
                    c.pack.selected_set = 0;
                    c.pack.selected_output = 0;
                    assert!(c.pack.set_format(0, PackFormat::DdsBc7));
                }
                11 => c.pack.view.compressed = true,
                12 => c.pack.view.difference = true,
                13 => {
                    assert!(c.pack.set_format(0, PackFormat::DdsBc1));
                    c.pack.view.difference = false;
                }
                14 => c.pack.view.difference = true,
                15 => {
                    c.pack.view.difference = false;
                    assert!(c.pack.set_format(0, PackFormat::DdsBc7));
                    assert!(c.pack.set_format(2, PackFormat::Ktx2Astc6x6));
                }
                16 => {
                    let Some(suffix) = c.pack.layout.suffix_fields.first() else {
                        return StepResult::Pending;
                    };
                    let pos = egui::pos2(suffix.right() + 36., suffix.center().y);
                    self.library_input.push_back(egui::Event::PointerMoved(pos));
                    self.library_input.extend([true, false].map(|pressed| {
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        }
                    }));
                    self.library_input
                        .push_back(egui::Event::PointerMoved(pos + egui::vec2(0., 56.)));
                    self.library_input.push_back(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        delta: egui::vec2(0., -1000.),
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                _ => unreachable!(),
            }
            self.step.started = Some(Instant::now());
            return StepResult::Pending;
        }
        let ready = match self.stage {
            0 => true,
            9 => c.pack.summary.is_some() && c.pack.preview_current(),
            _ => !c.pack.busy() && c.pack.preview_current() && c.pack.sets.len() == 4,
        };
        if ready
            && !self.step.requested
            && self
                .step
                .started
                .is_some_and(|t| t.elapsed() > Duration::from_millis(600))
        {
            if self.stage == 9 {
                self.check_pack_export(c);
            }
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    /// Every set was written, and its DDS/KTX2 files parse back.
    fn check_pack_export(&mut self, c: &Controls) {
        let Some(summary) = &c.pack.summary else {
            return;
        };
        if summary.written != 4 || summary.skipped != 0 {
            self.failures
                .push(format!("pack export wrote {summary:?}, expected four sets"));
        }
        let Some(folder) = &c.pack.output_folder else {
            return;
        };
        for set in &c.pack.sets {
            let destination = texelith_io::pack::pack_set_destination(folder, set);
            let Ok(entries) = std::fs::read_dir(&destination) else {
                self.failures
                    .push(format!("missing {}", destination.display()));
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let bytes = std::fs::read(&path).unwrap_or_default();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                // Base colour is sRGB; normals, ORM and height are UNORM data.
                let expected = match name.rsplit_once('_').map(|(_, tail)| tail) {
                    Some("D.dds") => Some(29),
                    Some("N.dds") => Some(83),
                    Some("ORM.ktx2") => Some(37),
                    Some("H.ktx2") => Some(139),
                    _ => None,
                };
                let format = match path.extension().and_then(|e| e.to_str()) {
                    Some("dds") => texelith_io::encoders::read_dds_info(&bytes)
                        .ok()
                        .map(|info| info.dxgi_format),
                    Some("ktx2") => texelith_io::encoders::read_ktx2_info(&bytes)
                        .ok()
                        .map(|info| info.vk_format),
                    _ => continue,
                };
                if format.is_none() || (expected.is_some() && format != expected) {
                    self.failures
                        .push(format!("invalid {} ({format:?})", path.display()));
                }
            }
        }
    }
}
