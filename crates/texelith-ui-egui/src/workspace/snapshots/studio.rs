//! Studio scenarios: the default matrix, panel cleanup and send to Mix.
use super::*;

impl Driver {
    pub(super) fn studio(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &Config,
        captures: &Captures,
    ) -> StepResult {
        let material = config.input.is_some();
        let requested_size = config.studio_snapshot_size;
        let map_states = 4 + crate::material_ui::MAPS.len();
        let states = studio_state_count(config);
        // A 3D capture needs a settled viewport render at the current extent.
        // Finish the resize probe in the initial 2D state before taking any
        // of the 19 captures or switching to a size-dependent material view.
        if config.studio_resize_smoke
            && self.step.started.is_some()
            && self.held_since_frame.is_none()
        {
            return StepResult::Pending;
        }
        if material && c.session().snapshot().is_none() {
            return StepResult::Pending;
        }
        let [width, height] =
            requested_size.unwrap_or([[1600, 1000], [1280, 800], [960, 600]][self.stage / states]);
        let state = self.stage % states;
        let smart = config.snapshot_smart.filter(|_| state == states - 1);
        let decal = config
            .snapshot_decal
            .as_ref()
            .filter(|_| state == map_states + 8);
        let material_stage = map_states + 8 + usize::from(config.snapshot_decal.is_some());
        let material_photo = config
            .snapshot_material
            .as_ref()
            .filter(|_| state == material_stage);
        let mask_properties = config.snapshot_mask && state == material_stage + 1;
        let mask_view = config.snapshot_mask && state == material_stage + 2;
        // Four Mix captures follow the mask ones, on the same material layer and mask.
        // The mask stack capture shows three items; the last capture shows the
        // blend diagnostic in the viewport.
        let mix_default = config.snapshot_mask && state == material_stage + 3;
        let mix_collapsed = config.snapshot_mask && state == material_stage + 4;
        let mix_mask_view = config.snapshot_mask && state == material_stage + 5;
        let mix_blend = config.snapshot_mask && state == material_stage + 6;
        let mix_stage = mix_default || mix_collapsed || mix_mask_view || mix_blend;
        let mask_stage = mask_properties || mask_view || mix_stage;
        let layer_photo = decal.is_some() || material_photo.is_some();
        // Set up the Mix with the same source image as a generated layer.
        if (smart.is_some() || (config.snapshot_mask && material_photo.is_some()))
            && c.active == crate::controls::DocumentFamily::Material
            && let Some(base) = &config.input
        {
            c.activate_document(crate::controls::DocumentFamily::Mix);
            c.request_layer_photo(LayerPhotoKind::Material, base.clone(), None);
            return StepResult::Pending;
        }
        if c.batch.interactive_import.is_some() && self.step.started.is_none() {
            return StepResult::Pending;
        }
        let review = config.readme_snapshots
            && state >= map_states + 4
            && !layer_photo
            && !mask_stage
            && smart.is_none();
        let paint = material
            && ((!config.readme_snapshots && state == map_states)
                || (review && state == map_states + 6)
                || layer_photo
                || mask_stage);
        // Fixed-size review captures specify physical pixels, including at 150% DPI.
        let scale = if requested_size.is_some() {
            ctx.pixels_per_point()
        } else {
            1.
        };
        let desired_size = egui::vec2(width as f32, height as f32) / scale;
        if self.probe_width.is_none()
            && self.step.started.is_none()
            && (ctx.content_rect().size() - desired_size).abs().max_elem() > 1.
        {
            // Resize only between settled states, before requesting new GPU work.
            // Reissuing InnerSize for every map also reconfigured unchanged surfaces.
            if !material || settled {
                eprintln!(
                    "Snapshot resize before state {state}: {:?} -> {desired_size:?}",
                    ctx.content_rect().size()
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired_size));
            }
            return StepResult::Pending;
        }
        let smart_name = smart.map(|index| format!("workspace-mix-{}", BUILTINS[index].id));
        let name = format!(
            "studio-{}-{width}x{height}",
            if config.mix_snapshots {
                ["mix-start", "mix-solid-smart", "generate-solid"][state]
            } else if let Some(name) = &smart_name {
                name
            } else if material {
                match state {
                    0..=3 => ["2d", "3d", "split", "export-options"][state],
                    _ if decal.is_some() => "workspace-decal",
                    _ if material_photo.is_some_and(|path| path.is_dir()) => {
                        "workspace-material-set"
                    }
                    _ if material_photo.is_some() => "workspace-material",
                    _ if mix_default => "workspace-mix",
                    _ if mix_collapsed => "workspace-mix-library-collapsed",
                    _ if mix_mask_view => "workspace-mix-maskview",
                    _ if mix_blend => "workspace-mix-blend",
                    _ if mask_properties => "workspace-mask",
                    _ if mask_view => "workspace-maskview",
                    _ if review => [
                        "workspace-generate",
                        "workspace-tile",
                        "workspace-paint",
                        "workspace-export",
                    ][state - map_states - 4],
                    _ if paint => "paint-layer",
                    11 => "seams-before",
                    12 => "seams-after",
                    13 => "tiled-before",
                    14 => "tiled-after",
                    _ => crate::material_ui::map_label(crate::material_ui::MAPS[state - 4]),
                }
            } else {
                "empty"
            }
        );
        if self.step.started.is_none() {
            eprintln!("Starting snapshot {name}");
            if config.readme_snapshots && self.stage == 0 {
                c.export.options.destination = r"C:\Textures\Texelith".into();
                c.export.options.material_name = match config
                    .input
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                {
                    Some("rock_wall_08_diff_2k") => "Rock_Wall_PBR",
                    Some("wood_planks_diff_2k") => "Wood_Planks_PBR",
                    Some("rusty_metal_02_diff_2k") => "Rusty_Metal_PBR",
                    _ => "Red_Brick_PBR",
                }
                .into();
                // Bare metal is selected by color; the rusty orange stays dielectric.
                if config
                    .input
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .is_some_and(|s| s == "rusty_metal_02_diff_2k")
                {
                    // An empty painted mask is zero. Subtracting it preserves
                    // the color selection instead of the photo default of zero metal.
                    c.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                        seamless: false,
                        painted_mask: true,
                    }));
                    let snapshot = c.session().snapshot().unwrap();
                    let node = snapshot.graph.material_outputs().unwrap()[&MapKind::Metallic].node;
                    let normal = snapshot.graph.material_outputs().unwrap()[&MapKind::Normal].node;
                    for (parameter, value) in [
                        (
                            ParameterId::PickedColor,
                            ParameterValue::Color([0.4, 0.4, 0.4]),
                        ),
                        (ParameterId::Radius, ParameterValue::Float(0.12)),
                        (ParameterId::Threshold, ParameterValue::Float(0.45)),
                    ] {
                        c.action(UiAction::Request(CommandRequest::SetParameter {
                            address: ParameterAddress { node, parameter },
                            value,
                            gesture: None,
                        }));
                    }
                    c.action(UiAction::Request(CommandRequest::SetParameter {
                        address: ParameterAddress {
                            node: normal,
                            parameter: ParameterId::Strength,
                        },
                        value: ParameterValue::Float(0.3),
                        gesture: None,
                    }));
                }
            }
            c.close_palette();
            c.preview.split_view = review || paint || smart.is_some() || matches!(state, 2 | 3);
            c.preview.revision += 1;
            c.workspace.inspector_open = paint.then_some(true);
            if config.mix_snapshots {
                let mode = if state == 2 {
                    WorkspaceMode::Generate
                } else {
                    WorkspaceMode::Mix
                };
                c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
                c.workspace.inspector_open = Some(true);
                c.workspace.library_filter = crate::workspace::library::LibraryFilter::Smart;
                if state == 1 {
                    c.add_library_entry(
                        crate::workspace::library::LibraryDrag::BuiltinSmart(2),
                        None,
                    );
                    c.preview.split_view = true;
                    c.action(UiAction::Request(CommandRequest::SetMode {
                        mode: ViewMode::ThreeD,
                    }));
                }
            } else if material {
                let mode = if review {
                    [
                        WorkspaceMode::Generate,
                        WorkspaceMode::Tile,
                        WorkspaceMode::Paint,
                        WorkspaceMode::Export,
                    ][state - map_states - 4]
                } else if mix_stage || smart.is_some() {
                    WorkspaceMode::Mix
                } else if paint {
                    WorkspaceMode::Paint
                } else if state == 3 {
                    WorkspaceMode::Export
                } else {
                    WorkspaceMode::Generate
                };
                c.action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
                if review && state == map_states + 4 {
                    c.action(UiAction::Request(CommandRequest::SetTiles {
                        tiles: Tiles::default(),
                    }));
                }
                if let Some(index) = smart {
                    if config.smart_thumbnail_dir.is_some()
                        && let Some(node) = c.session.view_state().selected_layer
                    {
                        let mut channels = LayerChannels::default();
                        channels.albedo.saturation = 0.0;
                        channels.albedo.brightness = 0.30;
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::LayerChannels,
                            },
                            value: ParameterValue::LayerChannels(channels),
                        });
                    }
                    let plane_sample = config.studio_snapshot_only.is_some()
                        && BUILTINS[index].id == "moss-in-crevices";
                    if (plane_sample || config.smart_thumbnail_dir.is_some())
                        && let Some(node) = c.session.view_state().selected_layer
                    {
                        // Use the brick photo as the opaque ground under the moss.
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node,
                                parameter: ParameterId::HeightBlend,
                            },
                            value: ParameterValue::Bool(false),
                        });
                    }
                    c.insert_builtin_smart(index, None)
                        .expect("insert the built-in smart material for this snapshot");
                    c.workspace.library_open = Some(true);
                    if plane_sample {
                        c.preview.split_view = false;
                        c.set_mix_preview_shape(Some(PreviewMesh::Plane));
                        if let Some(child) =
                            c.session.view_state().selected_layer.and_then(|group| {
                                let layer =
                                    c.session.layer_document()?.layers.layer(LayerId(group.0))?;
                                let LayerKind::Group { children } = &layer.kind else {
                                    return None;
                                };
                                children.first().map(|child| child.id.node())
                            })
                        {
                            c.action(UiAction::Request(CommandRequest::SelectLayer {
                                node: Some(child),
                            }));
                        }
                    } else {
                        c.workspace.library_filter =
                            crate::workspace::library::LibraryFilter::Smart;
                    }
                } else if mask_stage {
                    let layer = c
                        .session()
                        .view_state()
                        .selected_layer
                        .expect("snapshot material layer");
                    if mask_properties {
                        c.action(UiAction::Request(CommandRequest::AddMask { node: layer }));
                        if let Some(source) = config.snapshot_mask_source {
                            c.action(UiAction::Request(CommandRequest::SetMaskSource {
                                node: layer,
                                source,
                            }));
                        }
                    }
                    let snapshot = c.session().snapshot().expect("snapshot document");
                    let output = snapshot
                        .graph
                        .layer_mask_output(layer)
                        .expect("snapshot layer mask");
                    if mask_properties && let Some(breakup) = config.snapshot_mask_breakup {
                        c.action(UiAction::Change {
                            address: ParameterAddress {
                                node: output.node,
                                parameter: ParameterId::MaskBreakup,
                            },
                            value: ParameterValue::Float(breakup),
                        });
                    }
                    if mask_view {
                        c.select_mask_view(output);
                    }
                    if mix_mask_view || mix_blend {
                        snapshot_mask_stack(c, layer);
                    }
                    if mix_stage {
                        c.workspace.library_open = Some(!mix_collapsed);
                        c.workspace.mix.mask_view = mix_mask_view.then_some(layer);
                    }
                } else if paint {
                    if let Some(path) = material_photo {
                        if path.is_dir() {
                            if let Err(error) = c.request_snapshot_material_set(path) {
                                eprintln!("Snapshot material set {}: {error}", path.display());
                            }
                        } else {
                            c.request_layer_photo(LayerPhotoKind::Material, path.clone(), None);
                        }
                    } else {
                        c.add_paint_layer();
                        if let Some(path) = decal {
                            c.request_layer_photo(LayerPhotoKind::Decal, path.clone(), None);
                        } else if config.readme_snapshots {
                            paint_moss(c);
                        }
                    }
                } else if state >= 11 && !review {
                    c.action(UiAction::Request(CommandRequest::ConfigureMaterial {
                        seamless: matches!(state, 12 | 14),
                        painted_mask: false,
                    }));
                    c.action(UiAction::Request(CommandRequest::SetTiles {
                        tiles: Tiles {
                            count: 3,
                            ..Default::default()
                        },
                    }));
                    c.action(UiAction::Request(CommandRequest::InspectSeams {
                        enabled: state <= 12,
                    }));
                }
                if !mask_view {
                    c.action(UiAction::Request(CommandRequest::SelectMap {
                        map: if (review && paint)
                            || layer_photo
                            || mask_properties
                            || smart.is_some()
                        {
                            MapKind::Albedo
                        } else if review {
                            MapKind::Normal
                        } else if state >= 11 {
                            MapKind::Albedo
                        } else if state < 4 {
                            texelith_core::MapKind::Normal
                        } else {
                            crate::material_ui::MAPS[state - 4]
                        },
                    }));
                }
                c.action(UiAction::Request(CommandRequest::SetMode {
                    mode: if review || paint || smart.is_some() || matches!(state, 1..=3) {
                        ViewMode::ThreeD
                    } else {
                        ViewMode::TwoD
                    },
                }));
                if mix_blend {
                    // After the map selection above, which ends any blend view.
                    c.blend_view = c.session().view_state().selected_layer;
                }
            }
            self.step.started = Some(Instant::now());
        } else if self.step.requested {
            if self.capture_complete(captures, &name) {
                self.last_capture_at = Some(Instant::now());
                // The last Mix capture removes the layer the earlier ones share.
                let keep_layer = config.snapshot_mask
                    && (material_photo.is_some() || (mask_stage && !mix_blend));
                if mix_stage {
                    c.workspace.library_open = None;
                    c.workspace.mix.mask_view = None;
                    c.blend_view = None;
                }
                if paint
                    && !keep_layer
                    && let Some(node) = c.session().view_state().selected_layer
                {
                    c.action(UiAction::Request(CommandRequest::RemoveLayer { node }));
                    c.set_brush_enabled(false);
                }
                return StepResult::Advance;
            }
        } else if (decal.is_none() || c.selected_decal())
            && (material_photo.is_none() || c.selected_material_layer())
            && (!(material || (config.mix_snapshots && state == 1))
                || (settled && c.map_thumbnails_current()))
            && self.step.started.unwrap().elapsed() > Duration::from_millis(800)
        {
            if let (Some(index), Some(dir)) = (smart, &config.smart_thumbnail_dir) {
                use crate::library::{shaded_tile, write_thumbnail};
                let previews = &c.workspace.library_previews;
                let albedo = previews
                    .get(&MapKind::Albedo)
                    .expect("current albedo swatch");
                let height = previews
                    .get(&MapKind::Height)
                    .expect("current height swatch");
                let path = dir.join(format!("{}.png", BUILTINS[index].id));
                write_thumbnail(&path, &shaded_tile(albedo, Some(height)))
                    .expect("write rendered smart-material thumbnail");
            }
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    pub(super) fn panel_cleanup(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        config: &crate::startup::Config,
        captures: &Captures,
    ) -> StepResult {
        let names = [
            "mix-properties-height-off",
            "mix-properties-height-on",
            "export-default",
            "export-customise-packing",
            "library-smart-materials",
            "layers-rename-duplicate",
        ];
        let Some(&name) = names.get(self.stage) else {
            return StepResult::Complete;
        };
        let desired = egui::vec2(1920., 1080.) / ctx.pixels_per_point();
        if (ctx.content_rect().size() - desired).abs().max_elem() > 1. {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(desired));
            return StepResult::Pending;
        }
        if c.active == crate::controls::DocumentFamily::Material {
            c.activate_document(crate::controls::DocumentFamily::Mix);
            c.request_layer_photo(
                LayerPhotoKind::Material,
                config.input.clone().expect("snapshot reference photo"),
                None,
            );
            return StepResult::Pending;
        }
        let Some(node) = c.session.view_state().selected_layer else {
            return StepResult::Pending;
        };
        if self.step.started.is_none() {
            c.workspace.inspector_open = Some(true);
            match self.stage {
                0 | 1 | 4 => c.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::HeightBlend,
                    },
                    value: ParameterValue::Bool(self.stage == 1),
                }),
                2 | 3 => {
                    c.workspace.export_open = true;
                    c.export_options_mut().material_name = "Stone".into();
                    c.export_options_mut().destination = "C:/Textures/Stone".into();
                    c.export.packing.advanced = self.stage == 3;
                }
                5 => {
                    c.action(UiAction::Request(CommandRequest::RenameLayer {
                        node,
                        name: "Weathered stone".into(),
                    }));
                    c.duplicate_selected_layer();
                }
                _ => unreachable!(),
            }
            if self.stage == 1 {
                c.action(UiAction::Change {
                    address: ParameterAddress {
                        node,
                        parameter: ParameterId::HeightOffset,
                    },
                    value: ParameterValue::Float(0.35),
                });
            }
            if self.stage == 4 {
                c.workspace.export_open = false;
                c.export.packing.advanced = false;
                c.workspace.library_open = Some(true);
                c.workspace.library_filter = crate::workspace::library::LibraryFilter::Smart;
            }
            self.step.started = Some(Instant::now());
        } else if self.step.requested {
            if self.capture_complete(captures, name) {
                return StepResult::Advance;
            }
        } else if settled && self.step.started.unwrap().elapsed() > Duration::from_millis(450) {
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }

    pub(super) fn send_to_mix(
        &mut self,
        ctx: &egui::Context,
        c: &mut Controls,
        settled: bool,
        captures: &Captures,
    ) -> StepResult {
        let name = if self.stage == 0 { "generate" } else { "mix" };
        if self.capture_complete(captures, name) {
            if self.stage == 1 {
                return StepResult::Complete;
            }
            self.last_capture_at = Some(Instant::now());
            c.send_to_mix();
            return StepResult::Advance;
        } else if !self.step.requested
            && settled
            && !c.document_busy()
            && c.session.has_document()
            && (self.stage == 0
                || c.active == crate::controls::DocumentFamily::Mix
                    && c.session.view_state().selected_layer.is_some())
        {
            c.workspace.inspector_open = Some(true);
            self.request_capture(ctx, captures, name);
        }
        StepResult::Pending
    }
}
