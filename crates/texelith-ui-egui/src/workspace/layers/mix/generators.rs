//! Generator presets in Mix (A-1): the one-click masked add, the generator
//! picker, the preset controls at the top of a mask stack and world scale.
use super::*;
use texelith_core::{GeneratorPreset, GeneratorRecord, MaskStack, PLANE_TILE_METRES, WorldScale};

/// A generator control being dragged. The value commits as one undo step
/// when the drag ends.
#[derive(Clone, Copy)]
pub(crate) struct ControlDrag {
    node: NodeId,
    key: &'static str,
    value: f32,
}

/// The presets as menu buttons, with a tooltip each; the one clicked.
pub(crate) fn generator_menu_entries(ui: &mut egui::Ui) -> Option<GeneratorPreset> {
    let mut picked = None;
    for preset in GeneratorPreset::ALL {
        let button = ui
            .button(label(preset.key()))
            .on_hover_text(label(&format!("{}-tip", preset.key())));
        if button.clicked() {
            picked = Some(preset);
        }
    }
    picked
}

/// Small embedded previews of each preset, rendered by the daily-loop
/// snapshot scenario on the CC0 brick wall (`assets/generators/`).
pub(crate) fn thumbnail_png(preset: GeneratorPreset) -> &'static [u8] {
    match preset {
        GeneratorPreset::EdgeWear => include_bytes!("../../../../assets/generators/edge-wear.png"),
        GeneratorPreset::DirtInCavities => {
            include_bytes!("../../../../assets/generators/dirt-cavities.png")
        }
        GeneratorPreset::DustOnTop => include_bytes!("../../../../assets/generators/dust-top.png"),
        GeneratorPreset::RustPatches => {
            include_bytes!("../../../../assets/generators/rust-patches.png")
        }
        GeneratorPreset::Leaks => include_bytes!("../../../../assets/generators/leaks.png"),
        GeneratorPreset::WetPuddles => {
            include_bytes!("../../../../assets/generators/wet-puddles.png")
        }
        GeneratorPreset::MossInCrevices => {
            include_bytes!("../../../../assets/generators/moss-crevices.png")
        }
        GeneratorPreset::SnowOnTop => include_bytes!("../../../../assets/generators/snow-top.png"),
    }
}

impl Controls {
    /// World size of one UV tile on the current surface: the 2 m Plane tile
    /// (V-4 repeats it on bigger planes), or the model's texel density.
    pub(crate) fn surface_tile_metres(&self) -> f32 {
        if self.session.model_binding().is_some()
            && let Some(model) = &self.projects.model
            && let Some(metres) = texelith_core::uv_tile_metres(&model.geometry.mesh)
        {
            return metres;
        }
        PLANE_TILE_METRES
    }

    fn on_model(&self) -> bool {
        self.session.model_binding().is_some()
    }

    /// A fresh preset stack for the current surface.
    pub(crate) fn generator_stack(&self, preset: GeneratorPreset) -> MaskStack {
        preset.build(
            GeneratorRecord::new(preset),
            WorldScale::new(self.surface_tile_metres()),
            self.on_model(),
        )
    }

    /// The next material layer add takes a black mask with this generator.
    pub(crate) fn arm_masked_add(&mut self, preset: GeneratorPreset) {
        self.workspace.mix.last_generator = preset;
        self.workspace.mix.masked_add = Some(Box::new(self.generator_stack(preset)));
    }

    /// Open the mask stack of the layer a masked add just installed.
    pub(super) fn open_pending_masked(&mut self) {
        if !self.workspace.mix.open_masked || self.session.masked_add_pending() {
            return;
        }
        self.workspace.mix.open_masked = false;
        let preset = self.workspace.mix.last_generator;
        let Some(node) = self.session.view_state().selected_layer else {
            return;
        };
        let made_here = self
            .session
            .layer_document()
            .and_then(|d| d.layers.layer(LayerId(node.0)))
            .and_then(|l| l.mask.as_ref())
            .and_then(|m| m.generator)
            .is_some_and(|g| g.preset == preset);
        if made_here {
            self.open_mask_view(node);
            self.workspace.mix.mask_item = None;
        }
    }

    /// While a masked add is armed: which generator the next layer gets.
    pub(in crate::workspace::layers) fn masked_add_banner(&mut self, ui: &mut egui::Ui) {
        let Some(preset) = self
            .workspace
            .mix
            .masked_add
            .as_ref()
            .and_then(|m| m.generator)
            .map(|g| g.preset)
        else {
            return;
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut args = FluentArgs::new();
                args.set("generator", label(preset.key()));
                ui.label(labels::format("masked-add-armed", Some(&args)));
                if ui.small_button(label("masked-add-cancel")).clicked() {
                    self.workspace.mix.masked_add = None;
                }
            });
        });
    }

    /// The masked add popup: pick a generator, then where the material comes from.
    pub(in crate::workspace::layers) fn masked_add_choices(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(label("masked-add-generator")).strong());
        if let Some(preset) = self.generator_grid(ui, Some(self.workspace.mix.last_generator)) {
            self.workspace.mix.last_generator = preset;
        }
        theme::separator(ui);
        ui.label(egui::RichText::new(label("masked-add-source")).strong());
        let preset = self.workspace.mix.last_generator;
        for key in [
            "material-source-solid",
            "masked-add-library",
            "material-from-photo",
            "material-from-set",
            "material-source-noise",
            "adjust-layer-type",
        ] {
            if ui.button(label(key)).clicked() {
                ui.close();
                self.arm_masked_add(preset);
                match key {
                    "material-source-solid" => self.add_material_solid(),
                    "masked-add-library" => {
                        self.workspace.library_open = Some(true);
                        self.workspace.library_filter =
                            crate::workspace::library::LibraryFilter::Materials;
                    }
                    "material-from-photo" => {
                        self.browse_layer_photo(LayerPhotoKind::Material, None)
                    }
                    "material-from-set" => self.browse_material_set(),
                    "material-source-noise" => {
                        self.add_library_entry(crate::workspace::library::LibraryDrag::Noise, None)
                    }
                    _ => self.add_adjust_layer(),
                }
                // A cancelled file dialog or a library still to pick from
                // leaves the add armed; the banner shows it and can cancel it.
            }
        }
    }

    /// Preset thumbnails with names; the one clicked.
    pub(crate) fn generator_grid(
        &mut self,
        ui: &mut egui::Ui,
        selected: Option<GeneratorPreset>,
    ) -> Option<GeneratorPreset> {
        let mut picked = None;
        let edge = 52.0;
        for row in GeneratorPreset::ALL.chunks(4) {
            ui.horizontal(|ui| {
                for &preset in row {
                    let response = ui
                        .vertical(|ui| {
                            ui.set_width(edge + theme::XS);
                            let texture = self.generator_texture(ui.ctx(), preset);
                            let image = egui::Image::new((texture, egui::Vec2::splat(edge)))
                                .corner_radius(theme::RADIUS);
                            let response = ui
                                .add(
                                    egui::Button::image(image)
                                        .selected(selected == Some(preset))
                                        .frame(true),
                                )
                                .on_hover_text(format!(
                                    "{}\n{}",
                                    label(preset.key()),
                                    label(&format!("{}-tip", preset.key()))
                                ));
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(label(preset.key())).size(theme::SMALL),
                                )
                                .truncate(),
                            );
                            response
                        })
                        .inner;
                    #[cfg(test)]
                    self.workspace
                        .layout
                        .generator_tiles
                        .insert(preset.id(), response.rect);
                    if response.clicked() {
                        picked = Some(preset);
                    }
                }
            });
        }
        picked
    }

    fn generator_texture(
        &mut self,
        ctx: &egui::Context,
        preset: GeneratorPreset,
    ) -> egui::TextureId {
        let id = format!("generator-{}", preset.id());
        let key = egui::Id::unique(&id);
        ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(key))
            .unwrap_or_else(|| {
                let image = texelith_io::decode_bytes(
                    thumbnail_png(preset),
                    texelith_io::ColorIntent::PhotoSrgb,
                )
                .map(|i| {
                    egui::ColorImage::from_rgba_unmultiplied(
                        [i.width as usize, i.height as usize],
                        &i.rgba8,
                    )
                })
                .unwrap_or_else(|_| egui::ColorImage::filled([4, 4], theme::RAISED));
                let handle = ctx.load_texture(&id, image, egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
                handle
            })
            .id()
    }

    /// Replace a layer's whole mask in one undo step.
    pub(super) fn replace_mask(&mut self, node: NodeId, stack: MaskStack) {
        self.mask_edit(
            node,
            MaskItemEdit::Replace {
                stack: Box::new(stack),
            },
        );
    }

    /// Put a generator on a layer: the layer's mask gains it (multiplied
    /// into what is there), or a layer without a mask gets it as its mask.
    pub(super) fn add_generator(&mut self, node: NodeId, preset: GeneratorPreset) {
        self.workspace.mix.last_generator = preset;
        let fresh = self.generator_stack(preset);
        let current = self
            .session
            .layer_document()
            .and_then(|d| d.layers.layer(LayerId(node.0)))
            .and_then(|l| l.mask.clone());
        let next = match current {
            Some(stack) if !stack.items.is_empty() => stack.appended(&fresh),
            _ => fresh,
        };
        self.replace_mask(node, next);
        if self.messages.command.is_empty() {
            self.open_mask_view(node);
        }
    }

    /// "+ Generator": the presets that append to this mask.
    pub(super) fn mask_generator_menu(&mut self, ui: &mut egui::Ui, node: NodeId) {
        let menu = ui.button(label("mask-add-generator"));
        egui::Popup::menu(&menu)
            .id(menu.id.with("generator-menu"))
            .show(|ui| {
                if let Some(preset) = self.generator_grid(ui, None) {
                    self.add_generator(node, preset);
                    ui.close();
                }
            });
    }

    /// Amount, Sharpness and Scale above a preset's stack; Scale alone for
    /// any other world-scale stack. Each commits once, on release.
    pub(super) fn generator_controls(&mut self, ui: &mut egui::Ui, node: NodeId) {
        let Some(stack) = self
            .session
            .layer_document()
            .and_then(|d| d.layers.layer(LayerId(node.0)))
            .and_then(|l| l.mask.clone())
        else {
            return;
        };
        let Some(world) = stack.world else {
            return;
        };
        let model = self.on_model();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(record) = stack.generator {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(label(record.preset.key())).strong());
                    let switch = ui.small_button(label("generator-change"));
                    egui::Popup::menu(&switch)
                        .id(switch.id.with("generator-switch"))
                        .show(|ui| {
                            if let Some(preset) = self.generator_grid(ui, Some(record.preset)) {
                                let fresh = preset.build(
                                    GeneratorRecord { preset, ..record },
                                    world,
                                    model,
                                );
                                self.replace_mask(node, fresh);
                                ui.close();
                            }
                        });
                });
                for (key, value) in [
                    ("generator-amount", record.amount),
                    ("generator-sharpness", record.sharpness),
                ] {
                    if let Some(value) = self.generator_slider(ui, node, key, value, 0.0..=1.0) {
                        let mut next = record;
                        if key == "generator-amount" {
                            next.amount = value;
                        } else {
                            next.sharpness = value;
                        }
                        if let Some(stack) = stack.with_generator(next, model) {
                            self.replace_mask(node, stack);
                        }
                    }
                }
            }
            if let Some(scale) = self.generator_slider(
                ui,
                node,
                "generator-scale",
                world.scale,
                WorldScale::MIN_SCALE..=WorldScale::MAX_SCALE,
            ) {
                let next = stack.recalibrated(world.tile_metres, scale, model);
                self.replace_mask(node, next);
            }
            let mut args = FluentArgs::new();
            args.set("metres", format!("{:.2}", world.tile_metres));
            ui.weak(labels::format("generator-world-tile", Some(&args)))
                .on_hover_text(label("generator-world-tip"));
        });
    }

    /// The Adjust layer's own controls (A-1): which channels it changes and
    /// how. They write the solid values and channel settings underneath, which
    /// stay editable below as for any solid layer.
    pub(in crate::workspace::layers) fn adjust_properties(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
    ) {
        use texelith_core::{AdjustSettings, AlbedoAdjustment, HeightOp, RoughnessOp};
        let Some((settings, values, channels)) = self
            .session
            .layer_document()
            .and_then(|d| d.layers.layer(LayerId(node.0)))
            .and_then(|layer| {
                let settings = AdjustSettings::of_layer(layer)?;
                let LayerKind::Material {
                    source: SurfaceSource::Solid(values),
                    ..
                } = &layer.kind
                else {
                    return None;
                };
                Some((settings, *values, layer.channels))
            })
        else {
            return;
        };
        let mut next = settings;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(egui::RichText::new(label("adjust-layer-type")).strong());
            ui.weak(label("adjust-layer-hint"));
            // Colour.
            let mut colour = next.colour.is_some();
            if ui.checkbox(&mut colour, label("adjust-colour")).changed() {
                next.colour = colour.then(AlbedoAdjustment::default);
            }
            if let Some(adjustment) = next.colour {
                let mut a = adjustment;
                ui.horizontal(|ui| {
                    ui.label(label("adjust-tint"));
                    let mut tint = egui::Rgba::from_rgb(a.tint[0], a.tint[1], a.tint[2]);
                    if egui::color_picker::color_edit_button_rgba(
                        ui,
                        &mut tint,
                        egui::color_picker::Alpha::Opaque,
                    )
                    .changed()
                    {
                        a.tint = [tint.r(), tint.g(), tint.b()];
                    }
                });
                for (key, value, range) in [
                    ("adjust-brightness", a.brightness, -1.0..=1.0),
                    ("adjust-contrast", a.contrast, 0.0..=2.0),
                    ("adjust-saturation", a.saturation, 0.0..=2.0),
                    ("adjust-hue", a.hue, -180.0..=180.0),
                ] {
                    if let Some(value) = self.generator_slider(ui, node, key, value, range) {
                        match key {
                            "adjust-brightness" => a.brightness = value,
                            "adjust-contrast" => a.contrast = value,
                            "adjust-saturation" => a.saturation = value,
                            _ => a.hue = value,
                        }
                    }
                }
                next.colour = Some(a);
            }
            theme::separator(ui);
            // Roughness.
            let mut roughness = next.roughness.is_some();
            if ui
                .checkbox(&mut roughness, label("adjust-roughness"))
                .changed()
            {
                next.roughness = roughness.then_some((RoughnessOp::Offset, 0.2));
            }
            if let Some((op, value)) = next.roughness {
                let mut op = op;
                ui.horizontal(|ui| {
                    for (choice, key) in [
                        (RoughnessOp::Set, "adjust-set"),
                        (RoughnessOp::Multiply, "adjust-multiply"),
                        (RoughnessOp::Offset, "adjust-offset"),
                    ] {
                        ui.selectable_value(&mut op, choice, label(key));
                    }
                });
                let (range, value) = match op {
                    RoughnessOp::Offset => (-1.0..=1.0, value.clamp(-1.0, 1.0)),
                    _ => (0.0..=1.0, value.clamp(0.0, 1.0)),
                };
                let value = self
                    .generator_slider(ui, node, "adjust-roughness-value", value, range)
                    .unwrap_or(value);
                next.roughness = Some((op, value));
            }
            theme::separator(ui);
            // Height.
            let mut height = next.height.is_some();
            if ui.checkbox(&mut height, label("adjust-height")).changed() {
                next.height = height.then_some((HeightOp::Offset, 0.05));
            }
            if let Some((op, value)) = next.height {
                let mut op = op;
                ui.horizontal(|ui| {
                    for (choice, key) in [
                        (HeightOp::Offset, "adjust-offset"),
                        (HeightOp::Scale, "adjust-scale"),
                    ] {
                        ui.selectable_value(&mut op, choice, label(key));
                    }
                });
                let switched = Some(op) != settings.height.map(|(o, _)| o);
                let (range, value) = match op {
                    HeightOp::Offset if switched => (-0.5..=0.5, 0.05),
                    HeightOp::Scale if switched => (0.0..=2.0, 1.5),
                    HeightOp::Offset => (-0.5..=0.5, value.clamp(-0.5, 0.5)),
                    HeightOp::Scale => (0.0..=2.0, value.clamp(0.0, 2.0)),
                };
                let value = self
                    .generator_slider(ui, node, "adjust-height-value", value, range)
                    .unwrap_or(value);
                next.height = Some((op, value));
            }
        });
        if next == settings {
            return;
        }
        let (next_values, next_channels) = next.layer_values();
        let address = |parameter| ParameterAddress { node, parameter };
        let mut changes = Vec::new();
        if next_channels != channels {
            changes.push((
                address(ParameterId::LayerChannels),
                ParameterValue::LayerChannels(next_channels),
            ));
        }
        if next_values.roughness != values.roughness {
            changes.push((
                address(ParameterId::SolidRoughness),
                ParameterValue::Float(next_values.roughness),
            ));
        }
        if next_values.height != values.height {
            changes.push((
                address(ParameterId::SolidHeight),
                ParameterValue::Float(next_values.height),
            ));
        }
        self.set_parameters_in_one_step(changes);
    }

    /// Several parameters of one layer as one undo step (a grouped gesture).
    fn set_parameters_in_one_step(&mut self, changes: Vec<(ParameterAddress, ParameterValue)>) {
        let [(first, _), ..] = changes.as_slice() else {
            return;
        };
        if changes.len() == 1 {
            let (address, value) = changes.into_iter().next().expect("one change");
            self.action(UiAction::Request(CommandRequest::SetParameter {
                address,
                value,
                gesture: None,
            }));
            return;
        }
        // Outside the adapter's own sequence, which counts up from zero.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX / 2);
        let gesture =
            texelith_core::GestureId(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.action(UiAction::Request(CommandRequest::BeginGesture {
            gesture,
            address: *first,
        }));
        for (address, value) in changes {
            self.action(UiAction::Request(CommandRequest::SetParameter {
                address,
                value,
                gesture: Some(gesture),
            }));
        }
        self.action(UiAction::Request(CommandRequest::CommitGesture { gesture }));
    }

    /// A slider whose value is committed when the drag ends (or at once for a
    /// click or typed value); `Some` on commit.
    fn generator_slider(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        key: &'static str,
        stored: f32,
        range: std::ops::RangeInclusive<f32>,
    ) -> Option<f32> {
        let drag = self
            .workspace
            .mix
            .generator_drag
            .filter(|d| d.node == node && d.key == key);
        let mut value = drag.map_or(stored, |d| d.value);
        let response = ui
            .horizontal(|ui| {
                ui.label(label(key));
                ui.add(
                    egui::Slider::new(&mut value, range)
                        .logarithmic(key == "generator-scale")
                        .max_decimals(2),
                )
            })
            .inner;
        #[cfg(test)]
        self.workspace
            .layout
            .generator_sliders
            .insert(key, response.rect);
        if response.dragged() {
            self.workspace.mix.generator_drag = Some(ControlDrag { node, key, value });
            return None;
        }
        let commit = response.drag_stopped() || (response.changed() && drag.is_none());
        if drag.is_some() && !response.dragged() {
            self.workspace.mix.generator_drag = None;
        }
        (commit && value != stored).then_some(value)
    }
}
