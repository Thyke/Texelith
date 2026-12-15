//! The set list (left) and the output profile (right) of the Pack workspace.
use super::*;
use crate::theme;
use egui::{RichText, Ui};
use texelith_core::{
    Component,
    pack::{
        BlockFormat, NormalTarget, PACK_MAX_SIZES, PackChannel, PackOutput, PackQuality,
        PackSource, PackTap, Padding, ResizePolicy, color_space_issues,
    },
};

const COMPONENTS: [(Component, &str); 4] = [
    (Component::R, "R"),
    (Component::G, "G"),
    (Component::B, "B"),
    (Component::A, "A"),
];

fn role_color(role: FileRole) -> egui::Color32 {
    use egui::Color32;
    match role {
        FileRole::Map(PackMap::BaseColor) => Color32::from_rgb(196, 140, 92),
        FileRole::Map(PackMap::Normal) => Color32::from_rgb(128, 128, 230),
        FileRole::Map(PackMap::Roughness) | FileRole::Gloss => Color32::from_rgb(150, 150, 150),
        FileRole::Map(PackMap::Metallic) => Color32::from_rgb(120, 180, 200),
        FileRole::Map(PackMap::Ao) => Color32::from_rgb(210, 210, 210),
        FileRole::Orm | FileRole::Packed(_) => Color32::from_rgb(190, 120, 170),
        FileRole::Coverage => Color32::from_rgb(100, 200, 170),
        FileRole::Map(PackMap::Height) => Color32::from_rgb(140, 190, 120),
        FileRole::Map(PackMap::Opacity) => Color32::from_rgb(230, 230, 230),
        FileRole::Map(PackMap::Emissive) => Color32::from_rgb(240, 200, 90),
        FileRole::Ignored => theme::DISABLED,
    }
}

/// Input-side channel mapping of a packed file: which map each of its
/// channels holds and whether it is stored inverted. Returns the edited
/// layout when something changed.
fn packed_layout_editor(ui: &mut Ui, layout: PackedLayout) -> Option<PackedLayout> {
    let mut edited = layout;
    ui.separator();
    ui.weak(text("pack-unpack-channels"));
    for (slot, channel) in edited.channels.iter_mut().enumerate() {
        ui.push_id(("pack-unpack", slot), |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(COMPONENTS[slot].1).strong());
                let selected =
                    channel.map_or_else(|| text("pack-unpack-unused"), |t| map_label(t.map));
                egui::ComboBox::from_id_salt("map")
                    .width(110.)
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(channel.is_none(), text("pack-unpack-unused"))
                            .clicked()
                        {
                            *channel = None;
                        }
                        for map in PackMap::ALL {
                            if ui
                                .selectable_label(
                                    channel.is_some_and(|t| t.map == map),
                                    map_label(map),
                                )
                                .clicked()
                            {
                                *channel = Some(PackTap {
                                    map,
                                    invert: channel.is_some_and(|t| t.invert),
                                });
                            }
                        }
                    });
                if let Some(tap) = channel {
                    ui.checkbox(&mut tap.invert, text("pack-invert"));
                }
            });
        });
    }
    (edited != layout).then_some(edited)
}

fn source_label(source: PackSource) -> String {
    match source {
        PackSource::Map(map, _) => map_label(map),
        PackSource::Constant(_) => text("pack-constant"),
    }
}

impl Controls {
    pub(super) fn show_pack_sets(&mut self, root: &mut Ui) {
        let screen = root.ctx().content_rect().width();
        let panel = egui::Panel::left("pack-sets")
            .default_size((screen * 0.22).clamp(260., 380.))
            .min_size(240.)
            .max_size(480.)
            .show(root, |ui| {
                crate::workspace::bounded_panel_contents(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = theme::XS;
                    theme::section_label(ui, text("pack-sets"));
                    ui.horizontal_wrapped(|ui| {
                        let add = ui.button(text("pack-add-folder"));
                        self.pack.layout.add_folder = Some(add.rect);
                        if add.clicked() {
                            self.pack_add_folder();
                        }
                        if ui.button(text("pack-add-files")).clicked() {
                            self.pack_add_files();
                        }
                        if ui
                            .add_enabled(
                                !self.pack.inputs.is_empty() && self.pack.run.is_none(),
                                egui::Button::new(text("pack-clear")),
                            )
                            .clicked()
                        {
                            self.pack.clear();
                        }
                    });
                    if ui
                        .checkbox(&mut self.pack.recursive, text("pack-subfolders"))
                        .changed()
                    {
                        self.pack.rescan();
                    }
                    if self.pack.scanning {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(text("pack-scanning"));
                        });
                    }
                    if self.pack.unrecognized > 0 {
                        ui.weak(with(
                            "pack-unrecognized",
                            &[("count", FluentValue::from(self.pack.unrecognized))],
                        ));
                    }
                    theme::separator(ui);
                    if self.pack.sets.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(text("pack-drop-hint")).weak()).wrap(),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("pack-set-list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for index in 0..self.pack.sets.len() {
                                self.pack_set_row(ui, index);
                            }
                        });
                });
            });
        self.pack.layout.left = Some(panel.response.rect);
    }

    fn pack_set_row(&mut self, ui: &mut Ui, index: usize) {
        let selected = index == self.pack.selected_set;
        let set = self.pack.sets[index].clone();
        let warnings = self.pack.set_warnings(&set);
        let mut role_change = None;
        let mut normal_change = None;
        let mut header_clicked = false;
        let frame = egui::Frame::new()
            .fill(if selected {
                theme::RAISED
            } else {
                theme::PANEL
            })
            .stroke(egui::Stroke::new(
                1.,
                if selected {
                    theme::ACCENT
                } else {
                    theme::SEPARATOR
                },
            ))
            .corner_radius(theme::RADIUS)
            .inner_margin(theme::SM)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let header = ui.horizontal(|ui| {
                    ui.label(RichText::new(&set.name).font(theme::semibold(ui, theme::BODY)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some([w, h]) = set.extent() {
                            ui.weak(format!("{w}×{h}"));
                        }
                    });
                });
                // Only the header selects, so chips keep their own clicks.
                header_clicked = ui
                    .interact(
                        header.response.rect,
                        egui::Id::unique(("pack-set-header", index)),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(theme::XS, theme::XS);
                    let duplicates = set.duplicates();
                    for (file_index, file) in set.files.iter().enumerate() {
                        let mut label = role_label(file.role);
                        if file.role == FileRole::Map(PackMap::Normal)
                            && let Some(convention) = file.convention
                        {
                            label.push_str(match convention {
                                NormalConvention::OpenGl => " GL",
                                NormalConvention::DirectX => " DX",
                            });
                        }
                        let dim = file.role == FileRole::Ignored
                            || duplicates.contains(&file_index)
                            || file.error.is_some();
                        let color = role_color(file.role);
                        let chip = egui::Button::new(
                            RichText::new(label).size(theme::SMALL).color(if dim {
                                theme::DISABLED
                            } else {
                                theme::TEXT
                            }),
                        )
                        .fill(color.gamma_multiply(if dim { 0.12 } else { 0.28 }))
                        .stroke(egui::Stroke::new(1., color.gamma_multiply(0.7)))
                        .corner_radius(10);
                        let name = file
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let response = ui
                            .add(chip)
                            .on_hover_text(format!("{name}\n{}", text("pack-chip-tip")));
                        self.pack
                            .layout
                            .chips
                            .push((index, file_index, response.rect));
                        header_clicked |= response.clicked();
                        egui::Popup::menu(&response)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| {
                                ui.weak(&name);
                                for role in FileRole::ALL {
                                    if ui
                                        .selectable_label(file.role == role, role_label(role))
                                        .clicked()
                                    {
                                        role_change = Some((file_index, role));
                                        // Packed roles stay open for their mapping.
                                        if !matches!(role, FileRole::Packed(_)) {
                                            ui.close();
                                        }
                                    }
                                }
                                if let FileRole::Packed(layout) = file.role
                                    && let Some(layout) = packed_layout_editor(ui, layout)
                                {
                                    role_change = Some((file_index, FileRole::Packed(layout)));
                                }
                            });
                    }
                });
                if set.resolve(PackMap::Normal).is_some() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(text("pack-normal-source"));
                        for (value, label) in [
                            (None, text("pack-auto")),
                            (Some(NormalConvention::OpenGl), "GL".into()),
                            (Some(NormalConvention::DirectX), "DX".into()),
                        ] {
                            if ui
                                .selectable_label(set.normal_source == value, label)
                                .clicked()
                                && set.normal_source != value
                            {
                                normal_change = Some(value);
                            }
                        }
                    });
                }
                for warning in &warnings {
                    ui.label(
                        RichText::new(format!("⚠ {}", warning_text(warning)))
                            .size(theme::SMALL)
                            .color(ui.visuals().warn_fg_color),
                    );
                }
            });
        self.pack.layout.set_rows.push(frame.response.rect);
        if header_clicked {
            self.pack.selected_set = index;
        }
        if let Some((file, role)) = role_change {
            self.pack.set_role(index, file, role);
            self.pack.selected_set = index;
        }
        if let Some(value) = normal_change {
            self.pack.set_normal_source(index, value);
        }
        ui.add_space(theme::XS);
    }

    pub(super) fn show_pack_profile(&mut self, root: &mut Ui) {
        // Wide enough on common screens for the longest preset map name in
        // the outputs table; narrower windows truncate it with a tooltip.
        let screen = root.ctx().content_rect().width();
        let panel = egui::Panel::right("pack-profile")
            .default_size((screen * 0.33).clamp(380., 560.))
            .min_size(360.)
            .max_size(620.)
            .show(root, |ui| {
                crate::workspace::bounded_panel_contents(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("pack-profile-scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = theme::XS;
                            self.pack_profile_settings(ui);
                            theme::separator(ui);
                            self.pack_outputs(ui);
                            theme::separator(ui);
                            self.pack_file_preview(ui);
                            theme::separator(ui);
                            self.pack_run(ui);
                        });
                });
            });
        self.pack.layout.right = Some(panel.response.rect);
    }

    fn pack_profile_settings(&mut self, ui: &mut Ui) {
        theme::section_label(ui, text("pack-profile"));
        let profile = &mut self.pack.profile;
        let mut preset = profile.preset;
        ui.horizontal(|ui| {
            ui.label(text("pack-engine"));
            let combo = egui::ComboBox::from_id_salt("pack-engine")
                .width(ui.available_width())
                .selected_text(engine_label(preset))
                .show_ui(ui, |ui| {
                    for value in EnginePreset::ALL {
                        ui.selectable_value(&mut preset, value, engine_label(value));
                    }
                });
            self.pack.layout.engine = Some(combo.response.rect);
        });
        if preset != self.pack.profile.preset {
            self.pack.select_preset(preset);
        }
        let profile = &mut self.pack.profile;
        ui.horizontal_wrapped(|ui| {
            ui.label(text("pack-normal-target"));
            for (value, label) in [
                (
                    NormalTarget::Auto,
                    format!(
                        "{} ({})",
                        text("pack-auto"),
                        match profile.preset.normal_convention() {
                            NormalConvention::OpenGl => "GL",
                            NormalConvention::DirectX => "DX",
                        }
                    ),
                ),
                (NormalTarget::DirectX, "DirectX".into()),
                (NormalTarget::OpenGl, "OpenGL".into()),
            ] {
                ui.selectable_value(&mut profile.normal, value, label);
            }
        });
        ui.checkbox(&mut profile.convert_gloss, text("pack-convert-gloss"));
        if profile.outputs.iter().any(|output| {
            output.enabled
                && matches!(
                    output.format.block_format(),
                    Some(
                        BlockFormat::Bc1
                            | BlockFormat::Bc3
                            | BlockFormat::Bc7
                            | BlockFormat::Astc4x4
                            | BlockFormat::Astc6x6
                            | BlockFormat::Astc8x8
                    )
                )
        }) {
            ui.horizontal_wrapped(|ui| {
                ui.label(text("pack-quality"))
                    .on_hover_text(text("pack-quality-tip"));
                for (quality, key) in [
                    (PackQuality::Fast, "pack-quality-fast"),
                    (PackQuality::Normal, "pack-quality-normal"),
                    (PackQuality::Best, "pack-quality-best"),
                ] {
                    ui.selectable_value(&mut profile.quality, quality, text(key));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(text("pack-resize"));
            let max = matches!(profile.resize, ResizePolicy::MaxSize(_));
            if ui
                .selectable_label(
                    profile.resize == ResizePolicy::Keep,
                    text("pack-resize-keep"),
                )
                .clicked()
            {
                profile.resize = ResizePolicy::Keep;
            }
            if ui.selectable_label(max, text("pack-resize-max")).clicked() && !max {
                profile.resize = ResizePolicy::MaxSize(2048);
            }
            if ui
                .selectable_label(
                    profile.resize == ResizePolicy::NearestPowerOfTwo,
                    text("pack-resize-pot"),
                )
                .clicked()
            {
                profile.resize = ResizePolicy::NearestPowerOfTwo;
            }
        });
        if let ResizePolicy::MaxSize(limit) = &mut profile.resize {
            ui.horizontal(|ui| {
                ui.add_space(theme::LG);
                for size in PACK_MAX_SIZES {
                    ui.selectable_value(limit, size, size.to_string());
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(text("pack-padding"))
                .on_hover_text(text("pack-padding-tip"));
            for value in Padding::ALL {
                let chip = ui.selectable_value(&mut profile.padding, value, value.label());
                self.pack.layout.padding.push(chip.rect);
            }
            ui.weak(text("pack-padding-px"));
        });
        ui.horizontal(|ui| {
            ui.label(text("pack-naming"));
            ui.add(egui::TextEdit::singleline(&mut profile.naming).desired_width(f32::INFINITY));
        });
        ui.weak(text("pack-naming-hint"));
    }

    fn pack_outputs(&mut self, ui: &mut Ui) {
        theme::section_label(ui, text("pack-outputs"));
        let custom = self.pack.profile.preset == EnginePreset::Custom;
        let mut format_change = None;
        // Column widths come from their content each frame: the suffix fits
        // its longest value (at least four characters), the format its
        // longest name, and the map name takes the rest.
        let font = egui::TextStyle::Body.resolve(ui.style());
        let measure = |ui: &Ui, text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), theme::TEXT)
                .size()
                .x
        };
        let padding = 2. * ui.spacing().button_padding.x + 4.;
        let suffix_width = self
            .pack
            .profile
            .outputs
            .iter()
            .map(|output| measure(ui, &output.suffix))
            .fold(measure(ui, "MMMM"), f32::max)
            + padding;
        let format_width = PackFormat::ALL
            .iter()
            .map(|format| measure(ui, format.label()))
            .fold(0., f32::max)
            + padding
            + ui.spacing().icon_width;
        let check = ui.spacing().interact_size.y;
        let gap = theme::XS;
        let label_width =
            (ui.available_width() - 2. * check - suffix_width - format_width - 4. * gap).max(60.);
        let row = |ui: &mut Ui, contents: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                contents(ui);
            });
        };
        row(ui, &mut |ui| {
            ui.add_space(check);
            ui.add_sized(
                [label_width, 18.],
                egui::Label::new(RichText::new(text("pack-outputs")).weak()),
            );
            ui.add_sized(
                [suffix_width, 18.],
                egui::Label::new(RichText::new(text("pack-suffix")).weak()),
            );
            ui.add_sized(
                [format_width, 18.],
                egui::Label::new(RichText::new(text("pack-format")).weak()),
            );
            ui.add_sized(
                [check, 18.],
                egui::Label::new(RichText::new(text("pack-mips")).weak()),
            );
        });
        for index in 0..self.pack.profile.outputs.len() {
            row(ui, &mut |ui| {
                let output = &mut self.pack.profile.outputs[index];
                ui.add_sized(
                    [check, check],
                    egui::Checkbox::without_text(&mut output.enabled),
                );
                let name = output_label(&output.label);
                let truncated = measure(ui, &name) + padding > label_width;
                let label = ui.add_sized(
                    [label_width, 20.],
                    egui::Button::selectable(
                        self.pack.selected_output == index,
                        (RichText::new(name.clone()), egui::Atom::grow()),
                    )
                    .truncate(),
                );
                let label = if truncated {
                    label.on_hover_text(name)
                } else {
                    label
                };
                self.pack.layout.output_labels.push((label.rect, truncated));
                if label.clicked() {
                    self.pack.selected_output = index;
                }
                let output = &mut self.pack.profile.outputs[index];
                let suffix = ui.add_sized(
                    [suffix_width, 20.],
                    egui::TextEdit::singleline(&mut output.suffix),
                );
                self.pack.layout.suffix_fields.push(suffix.rect);
                let current = output.format;
                egui::ComboBox::from_id_salt(("pack-format", index))
                    .width(format_width)
                    .selected_text(current.label())
                    .show_ui(ui, |ui| {
                        for format in PackFormat::ALL {
                            let fits = self.pack.format_fits(index, format);
                            if ui
                                .add_enabled(
                                    fits,
                                    egui::Button::selectable(format == current, format.label()),
                                )
                                .clicked()
                                && format != current
                            {
                                format_change = Some((index, format));
                            }
                        }
                    });
                let output = &mut self.pack.profile.outputs[index];
                ui.add_sized(
                    [check, check],
                    egui::Checkbox::without_text(&mut output.mips),
                );
            });
            // Channel slots, each a 1−x toggle, and the padding switch.
            let mut invert = None;
            row(ui, &mut |ui| {
                ui.add_space(check);
                let output = &self.pack.profile.outputs[index];
                for (slot, channel) in output.channels.iter().enumerate() {
                    let source = match channel.source {
                        PackSource::Map(map, _) => map_short(map),
                        PackSource::Constant(value) => format!("{value:.2}"),
                    };
                    let label = if channel.invert {
                        format!("{} 1−{source}", COMPONENTS[slot].1)
                    } else {
                        format!("{} {source}", COMPONENTS[slot].1)
                    };
                    let chip = ui
                        .add(
                            egui::Button::selectable(
                                channel.invert,
                                RichText::new(label).size(theme::SMALL),
                            )
                            .min_size(egui::vec2(0., 18.)),
                        )
                        .on_hover_text(text("pack-invert-tip"));
                    self.pack.layout.invert_chips.push((index, slot, chip.rect));
                    if chip.clicked() {
                        invert = Some(slot);
                    }
                }
                let output = &mut self.pack.profile.outputs[index];
                ui.checkbox(
                    &mut output.dilate,
                    RichText::new(text("pack-pad")).size(theme::SMALL),
                )
                .on_hover_text(text("pack-pad-tip"));
            });
            if let Some(slot) = invert {
                self.pack.toggle_invert(index, slot);
            }
        }
        if let Some((index, format)) = format_change {
            self.pack.set_format(index, format);
        }
        self.pack_color_space(ui);
        if custom {
            self.pack_channel_editor(ui);
        } else {
            ui.weak(text("pack-custom-only"));
        }
    }

    /// Channel layout of the selected output, for the Custom target. The rows
    /// mirror the material export's packing editor: source, component, invert.
    fn pack_channel_editor(&mut self, ui: &mut Ui) {
        let index = self
            .pack
            .selected_output
            .min(self.pack.profile.outputs.len().saturating_sub(1));
        theme::section_label(ui, text("pack-channels"));
        let Some(output) = self.pack.profile.outputs.get_mut(index) else {
            return;
        };
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut output.label).desired_width(160.));
            ui.checkbox(&mut output.normal, text("pack-normal-output"));
        });
        let srgb_allowed = output.format.allows_srgb(output.channels.len());
        ui.add_enabled_ui(srgb_allowed, |ui| {
            ui.checkbox(&mut output.srgb, text("pack-srgb"));
        });
        if !srgb_allowed {
            output.srgb = false;
        }
        for (slot, channel) in output.channels.iter_mut().enumerate() {
            ui.push_id(("pack-channel", index, slot), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(COMPONENTS[slot].1).strong());
                    egui::ComboBox::from_id_salt("source")
                        .width(110.)
                        .selected_text(source_label(channel.source))
                        .show_ui(ui, |ui| {
                            for map in PackMap::ALL {
                                let component = match channel.source {
                                    PackSource::Map(_, component) => component,
                                    PackSource::Constant(_) => Component::R,
                                };
                                if ui
                                    .selectable_label(
                                        matches!(channel.source, PackSource::Map(m, _) if m == map),
                                        map_label(map),
                                    )
                                    .clicked()
                                {
                                    channel.source = PackSource::Map(map, component);
                                }
                            }
                            if ui
                                .selectable_label(
                                    matches!(channel.source, PackSource::Constant(_)),
                                    text("pack-constant"),
                                )
                                .clicked()
                            {
                                channel.source = PackSource::Constant(1.0);
                            }
                        });
                    match &mut channel.source {
                        PackSource::Map(_, component) => {
                            for (value, name) in COMPONENTS {
                                ui.selectable_value(component, value, name);
                            }
                        }
                        PackSource::Constant(value) => {
                            ui.add(egui::DragValue::new(value).range(0.0..=1.0).speed(0.01));
                        }
                    }
                    ui.checkbox(&mut channel.invert, text("pack-invert"));
                });
            });
        }
        let count = output.channels.len();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    count < 4 && output.format.allows_channels(count + 1),
                    egui::Button::new(text("pack-add-channel")),
                )
                .clicked()
            {
                output.channels.push(PackChannel::constant(1.0));
            }
            if ui
                .add_enabled(
                    count > 1 && output.format.allows_channels(count - 1),
                    egui::Button::new(text("pack-remove-channel")),
                )
                .clicked()
            {
                output.channels.pop();
            }
        });
        let mut add = false;
        let mut remove = false;
        ui.horizontal(|ui| {
            add = ui.button(text("pack-add-output")).clicked();
            remove = ui
                .add_enabled(
                    self.pack.profile.outputs.len() > 1,
                    egui::Button::new(text("pack-remove-output")),
                )
                .clicked();
        });
        if add {
            let number = self.pack.profile.outputs.len() + 1;
            self.pack.profile.outputs.push(PackOutput {
                label: format!("Output {number}"),
                suffix: format!("OUT{number}"),
                channels: vec![PackChannel::map(PackMap::Roughness, Component::R)],
                format: PackFormat::Png8,
                srgb: false,
                normal: false,
                mips: true,
                enabled: true,
                optional: false,
                dilate: false,
            });
            self.pack.selected_output = self.pack.profile.outputs.len() - 1;
        } else if remove {
            self.pack.profile.outputs.remove(index);
            self.pack.selected_output = index.saturating_sub(1);
        }
    }

    /// Colour-space warnings: one line per output that an engine would read
    /// in the wrong space, each with the reason.
    fn pack_color_space(&mut self, ui: &mut Ui) {
        let issues = color_space_issues(&self.pack.profile);
        if issues.is_empty() {
            return;
        }
        let block = ui.vertical(|ui| {
            ui.add_space(theme::XS);
            ui.label(RichText::new(text("pack-color-space")).weak());
            for (index, issue) in issues {
                let output = &self.pack.profile.outputs[index];
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("⚠ {}", color_space_text(output, issue)))
                            .size(theme::SMALL)
                            .color(ui.visuals().warn_fg_color),
                    )
                    .wrap(),
                );
            }
        });
        self.pack.layout.color_space = Some(block.response.rect);
    }

    /// Engine import checklist for the selected set, shown beside the export
    /// summary and optionally written as `IMPORT.txt` into each set folder.
    fn pack_checklist(&mut self, ui: &mut Ui) {
        let set = self.pack.selected().cloned();
        let extent = set
            .as_ref()
            .and_then(|set| worker::output_extent(set, &self.pack.profile));
        let lines = checklist_lines(&self.pack.profile, set.as_ref().zip(extent));
        let frame = egui::Frame::new()
            .fill(theme::RAISED)
            .corner_radius(theme::RADIUS)
            .inner_margin(theme::SM)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(with(
                        "pack-check-title",
                        &[(
                            "set",
                            FluentValue::from(engine_label(self.pack.profile.preset)),
                        )],
                    ))
                    .strong(),
                );
                for line in &lines {
                    ui.add(
                        egui::Label::new(RichText::new(format!("• {line}")).size(theme::SMALL))
                            .wrap(),
                    );
                }
                ui.checkbox(
                    &mut self.pack.profile.import_notes,
                    RichText::new(text("pack-check-write")).size(theme::SMALL),
                );
            });
        self.pack.layout.checklist = Some(frame.response.rect);
        if std::mem::take(&mut self.pack.scroll_to_checklist) {
            ui.scroll_to_rect(frame.response.rect, Some(egui::Align::Max));
        }
    }

    fn pack_file_preview(&mut self, ui: &mut Ui) {
        theme::section_label(ui, text("pack-file-names"));
        if let Err(error) = self.pack.profile.validate() {
            ui.colored_label(ui.visuals().error_fg_color, profile_error_text(error));
            return;
        }
        let Some(set) = self.pack.selected().cloned() else {
            return;
        };
        let Some(extent) = worker::output_extent(&set, &self.pack.profile) else {
            return;
        };
        let vram: HashMap<usize, u64> = self.pack.set_vram(&set).into_iter().collect();
        for (index, output) in self.pack.profile.outputs.iter().enumerate() {
            if set.skips(output) {
                continue;
            }
            let name = texelith_io::pack::pack_file_name(&self.pack.profile, &set, output, extent)
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.monospace(RichText::new(name).size(theme::SMALL));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(mebibytes(vram.get(&index).copied().unwrap_or(0)));
                });
            });
        }
        ui.weak(format!("{}×{}", extent[0], extent[1]));
    }

    fn pack_run(&mut self, ui: &mut Ui) {
        theme::section_label(ui, text("pack-output-folder"));
        ui.horizontal(|ui| {
            if ui.button(text("pack-choose-folder")).clicked() {
                self.pack_choose_output();
            }
            match &self.pack.output_folder {
                Some(folder) => {
                    ui.add(
                        egui::Label::new(RichText::new(folder.display().to_string()).small())
                            .truncate(),
                    );
                }
                None => {
                    ui.weak(text("pack-no-folder"));
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button(text("pack-profile-save")).clicked() {
                self.pack_save_profile();
            }
            if ui.button(text("pack-profile-load")).clicked() {
                self.pack_load_profile();
            }
        });
        let count = self.pack.sets.len();
        let ready = count > 0
            && self.pack.output_folder.is_some()
            && self.pack.run.is_none()
            && !self.pack.scanning
            && self.pack.profile.validate().is_ok();
        let export = theme::primary_button(
            ui,
            with("pack-export-sets", &[("count", FluentValue::from(count))]),
            ready,
            crate::workspace::studio::Icon::Export,
            theme::PrimaryButtonStyle::Panel,
        );
        self.pack.layout.export = Some(export.rect);
        if export.clicked() {
            self.pack_export();
        }
        if let Some(run) = &self.pack.run {
            let finished = run.outcomes.iter().filter(|o| o.is_some()).count();
            let fraction = (finished as f32
                + if run.total > 0 {
                    run.done as f32 / run.total as f32
                } else {
                    0.
                })
                / run.names.len().max(1) as f32;
            ui.add(egui::ProgressBar::new(fraction.min(1.)).show_percentage());
            for (index, name) in run.names.iter().enumerate() {
                let line = match &run.outcomes[index] {
                    Some(SetOutcome::Written { files, .. }) => {
                        format!("✔ {name} ({})", files.len())
                    }
                    Some(SetOutcome::Exists) => with(
                        "pack-skipped-exists",
                        &[("set", FluentValue::from(name.as_str()))],
                    ),
                    Some(SetOutcome::Failed(error)) => with(
                        "pack-failed",
                        &[
                            ("set", FluentValue::from(name.as_str())),
                            ("error", FluentValue::from(error.as_str())),
                        ],
                    ),
                    Some(SetOutcome::Cancelled) => format!("✖ {name}"),
                    None if index == run.current && run.total > 0 => with(
                        "pack-progress",
                        &[
                            ("set", FluentValue::from(name.as_str())),
                            ("done", FluentValue::from(run.done)),
                            ("total", FluentValue::from(run.total)),
                        ],
                    ),
                    None => format!("… {name}"),
                };
                ui.label(RichText::new(line).size(theme::SMALL));
            }
            if ui.button(text("pack-cancel")).clicked() {
                self.pack.cancel_export();
            }
        }
        if let Some(summary) = &self.pack.summary {
            egui::Frame::new()
                .fill(theme::RAISED)
                .corner_radius(theme::RADIUS)
                .inner_margin(theme::SM)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(text(if summary.cancelled {
                            "pack-summary-cancelled"
                        } else {
                            "pack-summary-title"
                        }))
                        .strong(),
                    );
                    ui.label(with(
                        "pack-summary",
                        &[
                            ("sets", FluentValue::from(summary.written)),
                            ("files", FluentValue::from(summary.files)),
                            ("skipped", FluentValue::from(summary.skipped)),
                            ("warnings", FluentValue::from(summary.warnings)),
                        ],
                    ));
                    for line in &summary.lines {
                        ui.label(RichText::new(line).size(theme::SMALL));
                    }
                });
        }
        if !self.pack.feedback.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.pack.feedback);
        }
        self.pack_checklist(ui);
    }
}
