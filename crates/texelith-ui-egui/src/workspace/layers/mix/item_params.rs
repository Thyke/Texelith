//! Parameter fields of mask items, components and gradient remaps.
use super::*;

#[cfg(test)]
#[path = "b7_evidence.rs"]
mod b7_evidence;
#[cfg(test)]
#[path = "color_id_tests.rs"]
mod color_id_tests;

impl Controls {
    /// The parameters of the open row. Every slider drag is one gesture, so one undo step.
    pub(super) fn mask_item_params(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
        node: NodeId,
        item: &MaskItem,
        has_height: bool,
    ) {
        let (id, kind) = (item.id, &item.kind);
        match *kind {
            MaskItemKind::Component {
                ref source,
                opacity,
                ..
            } => {
                let info = component_info(source);
                self.mask_component_params(ui, graph, (node, id), kind, source, info);
                if info.basis == MaskBasis::Mesh && self.session.model_binding().is_none() {
                    ui.weak(label("mask-mesh-inactive"));
                }
                if info.needs_height && !has_height {
                    ui.weak(label("mask-needs-height"));
                }
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("opacity", opacity, 0.0..=1.0),
                    |v| {
                        let MaskItemKind::Component { source, op, .. } = kind else {
                            return kind.clone();
                        };
                        MaskItemKind::Component {
                            source: source.clone(),
                            op: *op,
                            opacity: v,
                        }
                    },
                );
            }
            MaskItemKind::Modifier(MaskModifier::Levels { low, high }) => {
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-low", low, 0.0..=high.next_down()),
                    |v| MaskItemKind::Modifier(MaskModifier::Levels { low: v, high }),
                );
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-high", high, low.next_up()..=1.0),
                    |v| MaskItemKind::Modifier(MaskModifier::Levels { low, high: v }),
                );
            }
            MaskItemKind::Modifier(MaskModifier::Invert) => {
                ui.weak(label("mask-invert-hint"));
            }
            MaskItemKind::Modifier(MaskModifier::Normalize) => {
                ui.weak(label("mask-normalize-hint"));
            }
            MaskItemKind::Modifier(MaskModifier::GradientRemap { ref stops }) => {
                self.gradient_remap_fields(ui, node, id, stops);
            }
            MaskItemKind::Modifier(MaskModifier::Distort {
                strength,
                scale,
                seed,
                kind,
            }) => {
                let edit = |strength, scale, seed, kind| {
                    MaskItemKind::Modifier(MaskModifier::Distort {
                        strength,
                        scale,
                        seed,
                        kind,
                    })
                };
                ui.horizontal(|ui| {
                    ui.label(label("mask-noise-type"));
                    if let Some(kind) = choice_combo(
                        ui,
                        (node, id, "distort-noise"),
                        kind,
                        &NOISES[..2],
                        theme::XL * 4.,
                    )
                    .1
                    {
                        self.action(UiAction::MaskItemSet {
                            node,
                            id,
                            kind: edit(strength, scale, seed, kind),
                        });
                    }
                });
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-distort-strength", strength, 0.0..=0.25),
                    |v| edit(v, scale, seed, kind),
                );
                self.mask_item_uint(ui, node, id, "mask-noise-scale", scale, 1..=64, |v| {
                    edit(strength, v, seed, kind)
                });
                self.mask_item_uint(ui, node, id, "mask-seed", seed, 0..=u32::MAX, |v| {
                    edit(strength, scale, v, kind)
                });
            }
            MaskItemKind::Modifier(MaskModifier::Projection {
                scale,
                offset,
                rotation,
            }) => {
                let placement = Placement {
                    scale,
                    offset,
                    rotation,
                    ..Default::default()
                };
                ui.push_id((node, id, "projection"), |ui| {
                    placement_fields(ui, placement, |ui, key, next, responses| {
                        let kind = MaskItemKind::Modifier(MaskModifier::Projection {
                            scale: next.scale,
                            offset: next.offset,
                            rotation: next.rotation,
                        });
                        self.apply_item_responses(ui, node, id, key, kind, responses);
                    });
                });
            }
            MaskItemKind::Modifier(MaskModifier::Blur { radius_px }) => {
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-radius", radius_px, 0.0..=100.0),
                    |v| MaskItemKind::Modifier(MaskModifier::Blur { radius_px: v }),
                );
            }
            MaskItemKind::Modifier(MaskModifier::Clamp { min, max }) => {
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-min", min, 0.0..=max),
                    |v| MaskItemKind::Modifier(MaskModifier::Clamp { min: v, max }),
                );
                self.mask_item_float(
                    ui,
                    node,
                    id,
                    MaskSlider::new("mask-max", max, min..=1.0),
                    |v| MaskItemKind::Modifier(MaskModifier::Clamp { min, max: v }),
                );
            }
        }
    }

    fn mask_component_params(
        &mut self,
        ui: &mut egui::Ui,
        graph: &Graph,
        (node, id): (NodeId, u64),
        kind: &MaskItemKind,
        source: &MaskComponent,
        info: &MaskComponentInfo,
    ) {
        use mask_components::Parameter::*;
        if let MaskComponent::MeshId { colour, tolerance } = *source {
            self.color_id_params(ui, (node, id), kind, colour, tolerance);
        }
        let mut current = source.clone();
        if let Some(adjustments) = source.texture_adjustments() {
            let key = match *source {
                MaskComponent::TextureMap { library: true, .. } => "mask-source-library",
                MaskComponent::TextureMap { .. } => "mask-image",
                MaskComponent::Layer { .. } => "mask-from-layer",
                MaskComponent::BaseMap { .. } => "mask-source-base",
                _ => unreachable!("texture mask source"),
            };
            ui.horizontal(|ui| {
                ui.label(label("mask-texture-source"));
                ui.spacing_mut().button_padding.x += theme::SM;
                let button = ui.button(label(key));
                studio::paint_icon(
                    ui,
                    Icon::Chevron,
                    button.rect.right_center() - egui::vec2(theme::SM, 0.),
                    10.,
                    ui.style().interact(&button).fg_stroke.color,
                );
                let popup = button.id.with("mask-texture-source");
                #[cfg(feature = "harness")]
                self.workspace
                    .layout
                    .viewport_popups
                    .insert("mask-texture-source", popup);
                egui::Popup::menu(&button).id(popup).show(|ui| {
                    self.mask_texture_source_entries(ui, node, Some(id));
                });
            });
            let mut value = adjustments;
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut value.normalize, label("mask-normalize"))
                    .changed()
                    | ui.checkbox(&mut value.invert, label("mask-invert"))
                        .changed()
                {
                    let mut next = source.clone();
                    next.set_texture_adjustments(value);
                    self.action(UiAction::MaskItemSet {
                        node,
                        id,
                        kind: edit_component(kind, next),
                    });
                }
            });
            for (key, value, range) in [
                ("mask-range-min", adjustments.min, 0.0..=adjustments.max),
                ("mask-range-max", adjustments.max, adjustments.min..=1.0),
            ] {
                self.mask_item_float(ui, node, id, MaskSlider::new(key, value, range), |value| {
                    let mut next = source.clone();
                    let mut adjust = adjustments;
                    if key == "mask-range-min" {
                        adjust.min = value;
                    } else {
                        adjust.max = value;
                    }
                    next.set_texture_adjustments(adjust);
                    edit_component(kind, next)
                });
            }
        }
        for parameter in info.parameters {
            let selected = match *parameter {
                Float(key, ref range, field) => {
                    self.mask_item_float(
                        ui,
                        node,
                        id,
                        MaskSlider::new(key, *field(&mut current), range.clone()),
                        |value| set_component_field(kind, source, field, value),
                    );
                    None
                }
                UInt(key, ref range, field) => {
                    self.mask_item_uint(
                        ui,
                        node,
                        id,
                        key,
                        *field(&mut current),
                        range.clone(),
                        |value| set_component_field(kind, source, field, value),
                    );
                    None
                }
                Toggle(key, field) => {
                    let mut value = *field(&mut current);
                    ui.checkbox(&mut value, label(key))
                        .changed()
                        .then(|| set_component_field(kind, source, field, value))
                }
                Curvature(field) => {
                    ui.horizontal(|ui| {
                        ui.label(label("mask-curvature-mode"));
                        choice_combo(
                            ui,
                            (node, id, "mode"),
                            *field(&mut current),
                            &CURVATURES,
                            theme::XL * 5.,
                        )
                        .1
                        .map(|value| set_component_field(kind, source, field, value))
                    })
                    .inner
                }
                Noise(field) => {
                    ui.horizontal(|ui| {
                        ui.label(label("mask-noise-type"));
                        choice_combo(
                            ui,
                            (node, id, "noise"),
                            *field(&mut current),
                            &NOISES,
                            theme::XL * 5.,
                        )
                        .1
                        .map(|value| set_component_field(kind, source, field, value))
                    })
                    .inner
                }
                Pattern(field) => choice_combo(
                    ui,
                    (node, id, "pattern"),
                    *field(&mut current),
                    &PATTERNS,
                    theme::XL * 5.,
                )
                .1
                .map(|value| set_component_field(kind, source, field, value)),
                Seed(field) => ui.small_button(label("mask-new-seed")).clicked().then(|| {
                    use std::hash::BuildHasher as _;
                    let seed = *field(&mut current);
                    let next = std::hash::RandomState::new().hash_one(seed) as u32;
                    set_component_field(
                        kind,
                        source,
                        field,
                        if next == seed {
                            seed.wrapping_add(1)
                        } else {
                            next
                        },
                    )
                }),
                ImageChannel(field) => choice_combo(
                    ui,
                    (node, id, "channel"),
                    *field(&mut current),
                    &IMAGE_CHANNELS,
                    theme::XL * 5.,
                )
                .1
                .map(|value| set_component_field(kind, source, field, value)),
                LayerChannel(field) => {
                    let layer = match *source {
                        MaskComponent::Layer { layer, .. } => graph.material_node(layer.node()),
                        _ => None,
                    };
                    let choices: Vec<_> = LAYER_CHANNELS
                        .into_iter()
                        .filter(|(channel, _)| match source {
                            MaskComponent::BaseMap { .. } => *channel != LayerMaskChannel::Coverage,
                            _ => layer.is_some_and(|node| node.has_output(channel.port())),
                        })
                        .collect();
                    choice_combo(
                        ui,
                        (node, id, "channel"),
                        *field(&mut current),
                        &choices,
                        theme::XL * 6.,
                    )
                    .1
                    .map(|value| set_component_field(kind, source, field, value))
                }
                Hint(key) => {
                    ui.weak(label(key));
                    None
                }
                ReplaceImage => {
                    if matches!(source, MaskComponent::TextureMap { library: false, .. })
                        && ui.button(label("mask-replace-image")).clicked()
                    {
                        self.browse_mask_image(node, Some(id));
                    }
                    None
                }
            };
            if let Some(kind) = selected {
                self.action(UiAction::MaskItemSet { node, id, kind });
            }
        }
    }

    /// Color ID: the picked ID colour, the eyedropper on the model and its
    /// tolerance. More colours are further ID items added to the stack.
    fn color_id_params(
        &mut self,
        ui: &mut egui::Ui,
        (node, id): (NodeId, u64),
        kind: &MaskItemKind,
        colour: [f32; 3],
        tolerance: f32,
    ) {
        use crate::watch::labels::text as watch;
        let bytes = colour.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
        ui.horizontal(|ui| {
            ui.label(watch("color-id-colour"));
            let (swatch, _) = ui.allocate_exact_size(egui::vec2(22., 14.), egui::Sense::hover());
            ui.painter().rect_filled(
                swatch,
                2.,
                egui::Color32::from_rgb(bytes[0], bytes[1], bytes[2]),
            );
            ui.small(format!("#{:02X}{:02X}{:02X}", bytes[0], bytes[1], bytes[2]));
        });
        let armed = self.workspace.mix.model.id_pick;
        ui.horizontal(|ui| {
            for (add, key, tip) in [
                (false, "color-id-pick", "color-id-pick-tip"),
                (true, "color-id-add", "color-id-add-tip"),
            ] {
                let target = crate::workspace::model::IdPick {
                    node,
                    item: id,
                    add,
                };
                let button =
                    theme::segment(ui, armed == Some(target), watch(key)).on_hover_text(watch(tip));
                self.workspace
                    .layout
                    .viewport_buttons
                    .insert(key, button.rect);
                if button.clicked() {
                    self.workspace.mix.model.id_pick = (armed != Some(target)).then_some(target);
                }
            }
        });
        if armed.is_some_and(|pick| pick.node == node && pick.item == id) {
            ui.weak(watch("color-id-picking"));
        } else if !self.model_id_map_available() {
            ui.weak(watch("color-id-no-map"));
        }
        let mut value = tolerance;
        let mut responses = Vec::new();
        ui.push_id((node, id, "color-id-tolerance"), |ui| {
            rows::float(
                ui,
                &watch("color-id-tolerance"),
                &mut value,
                0.0..=1.0,
                &mut responses,
            );
        });
        let next = MaskComponent::MeshId {
            colour,
            tolerance: value.clamp(0., 1.),
        };
        self.apply_item_responses(
            ui,
            node,
            id,
            "color-id-tolerance",
            edit_component(kind, next),
            &responses,
        );
    }

    /// Apply an ID colour taken from the model: set the armed item's colour,
    /// or add another ID item right below it that widens the mask (Max).
    pub(crate) fn apply_id_pick(&mut self, colour: [u8; 3]) {
        let Some(pick) = self.workspace.mix.model.id_pick.take() else {
            return;
        };
        let items = self.mask_items(pick.node);
        let Some(index) = items.iter().position(|item| item.id == pick.item) else {
            return;
        };
        let MaskItemKind::Component {
            source: MaskComponent::MeshId { tolerance, .. },
            op,
            opacity,
        } = items[index].kind
        else {
            return;
        };
        let source = MaskComponent::MeshId {
            colour: colour.map(|c| f32::from(c) / 255.),
            tolerance,
        };
        if pick.add {
            let id = items.iter().map(|item| item.id).max().map_or(1, |m| m + 1);
            self.mask_edit(
                pick.node,
                MaskItemEdit::Add {
                    id,
                    index: index + 1,
                    kind: MaskItemKind::Component {
                        source,
                        op: MaskOp::Max,
                        opacity,
                    },
                },
            );
            if self.messages.command.is_empty() {
                self.workspace.mix.mask_item = Some(id);
            }
        } else {
            self.action(UiAction::MaskItemSet {
                node: pick.node,
                id: pick.item,
                kind: MaskItemKind::Component {
                    source,
                    op,
                    opacity,
                },
            });
        }
    }

    fn gradient_remap_fields(
        &mut self,
        ui: &mut egui::Ui,
        node: NodeId,
        id: u64,
        stops: &[GradientStop],
    ) {
        let selected_key = ui.make_persistent_id((node, id, "selected-stop"));
        let drag_key = selected_key.with("drag");
        let mut selected = ui
            .data_mut(|data| data.get_temp::<usize>(selected_key))
            .unwrap_or(0)
            .min(stops.len() - 1);
        let preset = REMAP_PRESETS
            .iter()
            .position(|(i, _)| remap_preset(*i) == stops)
            .unwrap_or(REMAP_PRESETS.len());
        let mut choices = REMAP_PRESETS.to_vec();
        if preset == REMAP_PRESETS.len() {
            choices.push((preset, "mask-remap-custom"));
        }
        let picked = ui
            .horizontal(|ui| {
                ui.label(label("mask-remap-preset"));
                choice_combo(
                    ui,
                    (node, id, "remap-preset"),
                    preset,
                    &choices,
                    theme::XL * 4.,
                )
                .1
            })
            .inner;
        if let Some(picked) = picked {
            ui.data_mut(|data| data.insert_temp(selected_key, 0usize));
            self.action(UiAction::MaskItemSet {
                node,
                id,
                kind: remap_kind(remap_preset(picked).to_vec()),
            });
            return;
        }

        const HANDLE: f32 = 6.0;
        let (rect, mut bar) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(2.0 * HANDLE + 1.0), 30.0),
            egui::Sense::click_and_drag(),
        );
        let strip = egui::Rect::from_min_max(
            rect.min + egui::vec2(HANDLE, 0.0),
            rect.max - egui::vec2(HANDLE, 12.0),
        );
        let position = |x: f32| ((x - strip.left()) / strip.width()).clamp(0.0, 1.0);
        let stop_x = |stop: GradientStop| strip.left() + stop.position * strip.width();
        let hit = |x: f32, selected: usize| {
            let distance = |stop| (stop_x(stop) - x).abs();
            (0..stops.len())
                .map(|step| (selected + step + 1) % stops.len())
                .filter(|&i| distance(stops[i]) <= HANDLE)
                .min_by(|&a, &b| distance(stops[a]).total_cmp(&distance(stops[b])))
        };
        let mut next = stops.to_vec();
        if bar.clicked()
            && let Some(pointer) = bar.interact_pointer_pos()
        {
            if let Some(index) = hit(pointer.x, selected) {
                selected = index;
            } else if next.len() < GradientStop::MAX_COUNT {
                let position = position(pointer.x);
                selected = next.partition_point(|stop| stop.position <= position);
                next.insert(
                    selected,
                    GradientStop::new(position, GradientStop::sample(stops, position)),
                );
                bar.mark_changed();
            }
        }
        if bar.drag_started() {
            let grab = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| hit(p.x, selected));
            ui.data_mut(|data| data.insert_temp(drag_key, grab));
        }
        if (bar.dragged() || bar.drag_stopped())
            && let Some(index) = ui
                .data_mut(|data| data.get_temp::<Option<usize>>(drag_key))
                .flatten()
            && let Some(pointer) = bar.interact_pointer_pos()
        {
            selected = index;
            let range = stop_range(stops, selected);
            let position = position(pointer.x).clamp(*range.start(), *range.end());
            if position != next[selected].position {
                next[selected].position = position;
                bar.mark_changed();
            }
        }
        if bar.drag_stopped() {
            ui.data_mut(|data| data.remove::<Option<usize>>(drag_key));
        }
        paint_remap(ui, strip, &next, selected);
        self.apply_item_responses(
            ui,
            node,
            id,
            "mask-remap-bar",
            remap_kind(next.clone()),
            &[bar],
        );

        let remove = ui
            .add_enabled(next.len() > 1, egui::Button::new("−"))
            .on_hover_text(label("mask-remap-remove"));
        if remove.clicked() {
            next.remove(selected);
            selected = selected.min(next.len() - 1);
            self.action(UiAction::MaskItemSet {
                node,
                id,
                kind: remap_kind(next.clone()),
            });
        }
        ui.data_mut(|data| data.insert_temp(selected_key, selected));
        let stop = next[selected];
        self.mask_item_float(
            ui,
            node,
            id,
            MaskSlider::new(
                "mask-remap-position",
                stop.position,
                stop_range(&next, selected),
            ),
            |v| {
                let mut next = next.clone();
                next[selected].position = v;
                remap_kind(next)
            },
        );
        self.mask_item_float(
            ui,
            node,
            id,
            MaskSlider::new("mask-remap-value", stop.value, 0.0..=1.0),
            |v| {
                let mut next = next.clone();
                next[selected].value = v;
                remap_kind(next)
            },
        );
    }
}

fn remap_kind(stops: Vec<GradientStop>) -> MaskItemKind {
    MaskItemKind::Modifier(MaskModifier::GradientRemap { stops })
}

pub(super) fn remap_preset(index: usize) -> &'static [GradientStop] {
    use GradientStop as Stop;
    const PRESETS: [&[Stop]; REMAP_PRESETS.len()] = [
        &[Stop::new(0.0, 0.0), Stop::new(1.0, 1.0)],
        &[Stop::new(0.0, 1.0), Stop::new(1.0, 0.0)],
        &[
            Stop::new(0.0, 0.0),
            Stop::new(0.5, 1.0),
            Stop::new(1.0, 0.0),
        ],
        &[
            Stop::new(0.0, 0.0),
            Stop::new(1.0 / 3.0, 0.0),
            Stop::new(1.0 / 3.0, 0.5),
            Stop::new(2.0 / 3.0, 0.5),
            Stop::new(2.0 / 3.0, 1.0),
            Stop::new(1.0, 1.0),
        ],
        &[
            Stop::new(0.0, 0.0),
            Stop::new(0.125, 0.043),
            Stop::new(0.25, 0.156),
            Stop::new(0.5, 0.5),
            Stop::new(0.75, 0.844),
            Stop::new(0.875, 0.957),
            Stop::new(1.0, 1.0),
        ],
    ];
    PRESETS[index]
}

fn stop_range(stops: &[GradientStop], index: usize) -> RangeInclusive<f32> {
    let low = index
        .checked_sub(1)
        .map_or(0.0, |previous| stops[previous].position);
    let high = stops.get(index + 1).map_or(1.0, |next| next.position);
    low..=high
}

fn paint_remap(ui: &egui::Ui, strip: egui::Rect, stops: &[GradientStop], selected: usize) {
    let x = |position| strip.left() + position * strip.width();
    let gray = |value: f32| egui::Color32::from_gray((value * 255.0).round() as u8);
    let painter = ui.painter();
    const SAMPLES: u32 = 64;
    for i in 0..SAMPLES {
        let from = i as f32 / SAMPLES as f32;
        let to = (i + 1) as f32 / SAMPLES as f32;
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x(from), strip.top()),
                egui::pos2(x(to), strip.bottom()),
            ),
            0.0,
            gray(GradientStop::sample(stops, (from + to) * 0.5)),
        );
    }
    painter.rect_stroke(
        strip,
        0.0,
        egui::Stroke::new(1.0, theme::SEPARATOR),
        egui::StrokeKind::Inside,
    );
    for (index, stop) in stops
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != selected)
        .chain(std::iter::once((selected, &stops[selected])))
    {
        let center = x(stop.position);
        let y = strip.bottom();
        let outline = if index == selected {
            theme::ACCENT
        } else {
            ui.visuals().text_color()
        };
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(center, y),
                egui::pos2(center + 5.0, y + 6.0),
                egui::pos2(center + 5.0, y + 11.0),
                egui::pos2(center - 5.0, y + 11.0),
                egui::pos2(center - 5.0, y + 6.0),
            ],
            gray(stop.value),
            egui::Stroke::new(1.0, outline),
        ));
    }
}
