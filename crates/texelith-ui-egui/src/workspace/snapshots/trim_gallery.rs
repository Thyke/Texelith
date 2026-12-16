//! The README trim sheet, built from four Material documents and three solids.
use super::*;
use crate::library::{BakeJob, BakePurpose};

const MATERIALS: [(&str, &str, usize); 4] = [
    ("Red brick", "red_brick_03_diff_2k.jpg", 1),
    ("Rock wall", "rock_wall_08_diff_2k.jpg", 3),
    ("Wood planks", "wood_planks_diff_2k.jpg", 5),
    ("Rusty metal", "rusty_metal_02_diff_2k.jpg", 6),
];
const STRIPS: [&str; 7] = [
    "Dark grout",
    "Red brick",
    "Bronze edge",
    "Rock wall",
    "Charcoal rail",
    "Wood planks",
    "Rusty metal",
];
const BUILD: usize = MATERIALS.len();
const FILL: usize = BUILD + 1;
const VIEW: usize = FILL + MATERIALS.len();
pub(super) const STAGES: usize = VIEW + 1;

impl Driver {
    pub(super) fn gallery_trim(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        ctx.request_repaint_after(Duration::from_millis(33));
        if self.capture_complete(captures, "trim-sheet") {
            return StepResult::Complete;
        }
        if c.document_busy() || (c.session.has_document() && !settled) {
            return StepResult::Pending;
        }
        let library = c
            .library
            .default_folder
            .clone()
            .expect("trim gallery library");
        let project = |name| library.join(format!("{name}.texelith"));
        let extent = Extent::square(2048);

        if self.stage < BUILD {
            let (name, photo, _) = MATERIALS[self.stage];
            let path = project(name);
            match self.sub_step {
                0 => {
                    c.start_screen = false;
                    self.last_capture_at = Some(Instant::now());
                    eprintln!("Trim gallery: generating {name}");
                    let photos = config.gallery_trim.as_ref().expect("trim gallery photos");
                    c.open_image(photos.join(photo));
                    self.sub_step = 1;
                }
                1 if c.map_thumbnails_current() => {
                    c.save_project_copy_to(path)
                        .expect("save trim source project");
                    self.sub_step = 2;
                }
                2 => {
                    assert!(path.is_file(), "missing saved Material project: {path:?}");
                    self.sub_step = 0;
                    return StepResult::Advance;
                }
                _ => {}
            }
        } else if self.stage == BUILD {
            c.create_new_mix("Workshop trims", extent);
            let mut layout = TrimLayout::weighted(extent, &[1, 4, 1, 4, 1, 4, 3]).unwrap();
            for boundary in 0..STRIPS.len() - 1 {
                layout
                    .set_edge(
                        boundary,
                        StripEdge {
                            profile: TrimProfile::Bevel,
                            width: 22,
                            depth: 0.27,
                        },
                    )
                    .unwrap();
            }
            c.build_trim_sheet(layout, false);
            let strips = trim_nodes(c);
            for (node, name) in strips.into_iter().zip(STRIPS) {
                c.action(UiAction::Request(CommandRequest::RenameLayer {
                    node,
                    name: name.into(),
                }));
            }
            for (index, albedo, metallic, roughness) in [
                (0, [0.06, 0.053, 0.046], 0.0, 0.88),
                (2, [0.40, 0.24, 0.10], 0.75, 0.34),
                (4, [0.049, 0.054, 0.060], 0.25, 0.48),
            ] {
                c.session
                    .fill_trim_strip(
                        strips[index],
                        SurfaceSource::Solid(SolidValues {
                            albedo,
                            metallic,
                            roughness,
                            height: 0.53,
                        }),
                    )
                    .expect("fill trim solid");
            }
            c.sync_adapter();
            c.render_revision += 1;
            self.last_capture_at = Some(Instant::now());
            return StepResult::Advance;
        } else if self.stage < VIEW {
            let (name, _, index) = MATERIALS[self.stage - FILL];
            let node = trim_nodes(c)[index];
            if self.sub_step == 0 {
                self.last_capture_at = Some(Instant::now());
                eprintln!("Trim gallery: baking {name} into the sheet");
                c.queue_bake(BakeJob {
                    source: project(name),
                    purpose: BakePurpose::Update { node },
                });
                self.sub_step = 1;
            } else {
                assert!(
                    c.layer_provenance(node).is_some(),
                    "bake of {name} failed: {}",
                    c.library.feedback
                );
                self.sub_step = 0;
                return StepResult::Advance;
            }
        } else if self.step.started.is_none() {
            c.workspace.library_open = Some(true);
            c.workspace.inspector_open = Some(true);
            c.workspace.mix.trim_guides = true;
            c.library.feedback.clear();
            c.action(UiAction::Request(CommandRequest::SelectLayer {
                node: Some(trim_nodes(c)[3]),
            }));
            super::gallery::gallery_view(
                c,
                PreviewMesh::Plane,
                Camera {
                    yaw: 0.14,
                    pitch: 0.97,
                    distance: 3.08,
                    ..Default::default()
                },
            );
            c.library.settings.viewport.exposure = 0.80;
            c.action(UiAction::Request(CommandRequest::SetLight {
                light: Light {
                    direction: [-0.25, 0.72, 1.0],
                    intensity: 2.65,
                    ..Default::default()
                },
            }));
            c.action(UiAction::Request(CommandRequest::SetDisplacement {
                displacement: Displacement {
                    enabled: true,
                    strength: 0.035,
                    ..Default::default()
                },
            }));
            self.step.started = Some(Instant::now());
            self.last_capture_at = self.step.started;
        } else {
            c.messages.toast = None;
            let ready = c.inspectors.plane.is_some()
                && c.map_thumbnails_current()
                && self
                    .step
                    .started
                    .is_some_and(|start| start.elapsed() >= Duration::from_millis(1500));
            self.capture_when(ctx, captures, "trim-sheet", ready);
        }
        StepResult::Pending
    }
}

fn trim_nodes(c: &Controls) -> [NodeId; STRIPS.len()] {
    TrimLayout::authored(
        &c.session
            .layer_document()
            .expect("trim Mix document")
            .layers,
    )
    .map(|(id, _, _)| id.node())
    .collect::<Vec<_>>()
    .try_into()
    .expect("seven named trim strips")
}
