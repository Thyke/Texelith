use crate::{command_adapter::UiAction, controls::Controls, theme};
use serde::{Deserialize, Serialize};
use texelith_core::{CommandRequest, MapKind, OutputPort, PreviewMesh, PreviewSetup, ViewMode};
use texelith_gpu::{
    ibl::EnvironmentPreset,
    pbr::{
        Background, DEFAULT_SHADOW_SOFTNESS, DEFAULT_SHADOW_STRENGTH, ShadowResolution, ToneMapping,
    },
};

use super::labels::text;

/// Tabs of the viewport settings popup, in the order they appear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    Setup,
    #[default]
    Display,
    Performance,
}

impl SettingsTab {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Setup, "setup"),
        (Self::Display, "display"),
        (Self::Performance, "performance"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ResolutionScale {
    #[default]
    Full,
    ThreeQuarters,
    Half,
}

impl ResolutionScale {
    pub fn factor(self) -> f32 {
        match self {
            Self::Full => 1.,
            Self::ThreeQuarters => 0.75,
            Self::Half => 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DisplaySettings {
    pub background: Background,
    pub flat_color: [f32; 3],
    pub vertical_fov: f32,
    pub anti_aliasing: bool,
    pub grid: bool,
    pub resolution: ResolutionScale,
    pub moving_resolution: bool,
    pub moving_no_displacement: bool,
    pub moving_no_shadows: bool,
    pub shadow_resolution: ShadowResolution,
    pub shadow_softness: f32,
    pub shadow_strength: f32,
    /// Display curve for the lit material and the sky. Exported maps never use it.
    pub tone_mapping: ToneMapping,
    /// Display exposure in stops, see [`Self::exposure`].
    pub exposure: f32,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            tone_mapping: ToneMapping::Standard,
            exposure: 0.,
            background: Background::default(),
            flat_color: [0.018; 3],
            vertical_fov: 45.,
            anti_aliasing: true,
            grid: false,
            resolution: ResolutionScale::Full,
            moving_resolution: false,
            moving_no_displacement: false,
            moving_no_shadows: false,
            shadow_resolution: ShadowResolution::default(),
            shadow_softness: DEFAULT_SHADOW_SOFTNESS,
            shadow_strength: DEFAULT_SHADOW_STRENGTH,
        }
    }
}

impl DisplaySettings {
    pub const EXPOSURE_RANGE: std::ops::RangeInclusive<f32> = -4.0..=4.0;

    /// The display exposure in stops, kept to the slider range (and finite)
    /// whatever a settings file holds.
    pub fn exposure(&self) -> f32 {
        if self.exposure.is_finite() {
            self.exposure
                .clamp(*Self::EXPOSURE_RANGE.start(), *Self::EXPOSURE_RANGE.end())
        } else {
            0.
        }
    }

    pub fn vertical_fov(&self) -> f32 {
        self.vertical_fov.clamp(15., 100.)
    }

    pub fn render_scale(&self, moving: bool) -> f32 {
        let scale = self.resolution.factor();
        if moving && self.moving_resolution {
            scale.min(0.5)
        } else {
            scale
        }
    }

    pub fn effective_shadow_resolution(&self, moving: bool) -> ShadowResolution {
        if moving && self.moving_no_shadows {
            ShadowResolution::Off
        } else {
            self.shadow_resolution
        }
    }

    pub fn shadow_softness(&self) -> f32 {
        if self.shadow_softness.is_finite() {
            self.shadow_softness.clamp(0., 1.)
        } else {
            DEFAULT_SHADOW_SOFTNESS
        }
    }

    pub fn shadow_strength(&self) -> f32 {
        if self.shadow_strength.is_finite() {
            self.shadow_strength.clamp(0., 1.)
        } else {
            DEFAULT_SHADOW_STRENGTH
        }
    }
}

fn shadow_resolution_label(resolution: ShadowResolution) -> String {
    match resolution {
        ShadowResolution::Off => text("shadow-off"),
        ShadowResolution::K1 => "1K".into(),
        ShadowResolution::K2 => "2K".into(),
        ShadowResolution::K4 => "4K".into(),
    }
}

pub(crate) const PRESETS: [EnvironmentPreset; 7] = {
    use EnvironmentPreset::*;
    [
        Studio,
        Overcast,
        Indoors,
        Sunset,
        NightStreet,
        Fluorescent,
        Desert,
    ]
};

pub(crate) fn preset_label(preset: EnvironmentPreset) -> &'static str {
    use EnvironmentPreset::*;
    match preset {
        Studio => "environment-studio",
        Overcast => "environment-overcast",
        Indoors => "environment-indoors",
        Sunset => "environment-sunset",
        NightStreet => "environment-night-street",
        Fluorescent => "environment-fluorescent",
        Desert => "environment-desert",
    }
}

fn background_label(background: Background) -> &'static str {
    match background {
        Background::Environment => "background-environment",
        Background::Gradient => "background-gradient",
        Background::Flat => "background-flat",
    }
}

fn tone_mapping_label(mode: ToneMapping) -> &'static str {
    match mode {
        ToneMapping::Standard => "tone-mapping-standard",
        ToneMapping::AcesFilmic => "tone-mapping-aces",
        ToneMapping::Neutral => "tone-mapping-neutral",
    }
}

fn map_name(map: MapKind) -> String {
    crate::material_ui::labels::text(crate::material_ui::map_label(map))
}

impl Controls {
    pub(crate) fn view_mode_menu(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let Some(maps) = snapshot.graph.material_outputs() else {
            return;
        };
        let view = self.session.view_state();
        let is_3d = view.mode == ViewMode::ThreeD;
        let layer = view.selected_layer;
        let coverage = layer.filter(|layer| {
            snapshot
                .graph
                .material_node(*layer)
                .is_some_and(|node| node.has_output(OutputPort::BlendMask))
        });
        let active_mask = self
            .workspace
            .mix
            .mask_view
            .filter(|node| Some(*node) == layer)
            .and_then(|node| snapshot.graph.layer_mask_output(node));
        let selected_map = if is_3d {
            super::runtime::inspect_map(self)
        } else {
            Some(snapshot.graph.selected_output_ref().port.map_kind())
        };
        let blend = self.blend_view.is_some() && self.mask_view_active();
        let mask = self.mask_view.is_some()
            && self.mask_view_active()
            && (!is_3d
                || selected_map == Some(MapKind::Mask)
                || !self.viewing_bound_model()
                || self.model_uv_visible()
                || self.mask_paint_target().is_none());
        let pbr = is_3d && selected_map.is_none() && !blend && !mask;
        let title = if blend {
            text("view-layer-mask")
        } else if mask {
            text("view-active-mask")
        } else {
            selected_map.map_or_else(|| text("view-pbr"), map_name)
        };
        let response = ui
            .menu_button(title, |ui| {
                if ui.selectable_label(pbr, text("view-pbr")).clicked() {
                    self.end_mask_view();
                    self.blend_view = None;
                    self.preview.inspect_map = None;
                    if !is_3d {
                        self.action(UiAction::Request(CommandRequest::SetMode {
                            mode: ViewMode::ThreeD,
                        }));
                    }
                    ui.close();
                }
                for map in [
                    MapKind::Albedo,
                    MapKind::Roughness,
                    MapKind::Metallic,
                    MapKind::Normal,
                    MapKind::Height,
                    MapKind::Ao,
                    MapKind::Edge,
                    MapKind::Curvature,
                ] {
                    if maps.contains_key(&map)
                        && ui
                            .selectable_label(
                                !mask && !blend && selected_map == Some(map),
                                map_name(map),
                            )
                            .clicked()
                    {
                        self.end_mask_view();
                        self.blend_view = None;
                        self.preview.inspect_map = Some(map);
                        self.action(UiAction::Request(CommandRequest::SelectMap { map }));
                        ui.close();
                    }
                }
                if let Some(layer) = coverage
                    && ui
                        .selectable_label(blend, text("view-layer-mask"))
                        .clicked()
                {
                    self.end_mask_view();
                    self.blend_view = Some(layer);
                    ui.close();
                }
                if let Some(output) = active_mask
                    && ui
                        .selectable_label(mask, text("view-active-mask"))
                        .clicked()
                {
                    self.blend_view = None;
                    self.select_mask_view(output);
                    self.preview.inspect_map = Some(MapKind::Mask);
                    ui.close();
                }
            })
            .response;
        #[cfg(feature = "harness")]
        self.workspace
            .layout
            .viewport_popups
            .insert("view-mode", egui::Popup::default_response_id(&response));
        self.workspace
            .layout
            .viewport_buttons
            .insert("view-mode", response.rect);
        response.on_hover_text(text("view-mode"));
    }

    /// The viewport settings popup: Setup, Display and Performance tabs.
    pub(crate) fn display_panel(&mut self, ui: &mut egui::Ui) {
        ui.set_width(285.);
        ui.horizontal(|ui| {
            for (tab, key) in SettingsTab::ALL {
                let response = theme::segment(ui, self.preview.settings_tab == tab, text(key));
                self.workspace
                    .layout
                    .viewport_buttons
                    .insert(key, response.rect);
                if response.clicked() {
                    self.preview.settings_tab = tab;
                }
            }
        });
        ui.separator();
        let mut settings = self.library.settings.viewport.clone();
        match self.preview.settings_tab {
            SettingsTab::Setup => self.setup_panel(ui),
            SettingsTab::Display => self.display_tab(ui, &mut settings),
            SettingsTab::Performance => performance_tab(ui, &mut settings),
        }
        if settings.background != self.library.settings.viewport.background
            && settings.background == Background::Environment
        {
            self.preview.background_visible = true;
        }
        if settings != self.library.settings.viewport {
            self.library.settings.viewport = settings;
            self.library.save_settings();
        }
    }

    /// Model, plane size, double sided and the working resolution. The plane
    /// size and double sided toggle are stored in the project.
    pub(crate) fn setup_panel(&mut self, ui: &mut egui::Ui) {
        let view = self.session.view_state().clone();
        let shape = self.mix_preview_mesh().clone();
        let has_document = self.session.has_document();
        let in_mix = self.model_preview_active();
        let custom_name = if in_mix {
            self.projects
                .model
                .as_ref()
                .and_then(|model| model.path().file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .or_else(|| {
                    self.session
                        .model_binding()
                        .map(|binding| binding.mesh.relative_path.clone())
                })
        } else {
            self.preview
                .imported_mesh
                .as_ref()
                .map(|_| self.preview.imported_mesh_name.clone())
                .filter(|name| !name.is_empty())
        };
        let custom_selected = matches!(shape, PreviewMesh::Custom(_));
        let primitives = [
            (PreviewMesh::Plane, "plane"),
            (PreviewMesh::Sphere, "sphere"),
            (PreviewMesh::Cube, "cube"),
        ];
        let current = primitives
            .iter()
            .find(|(mesh, _)| *mesh == shape)
            .map(|(_, key)| text(key))
            .unwrap_or_else(|| {
                if custom_selected {
                    custom_name
                        .clone()
                        .unwrap_or_else(|| text("setup-custom-model"))
                } else {
                    crate::controls::builtin_mesh_label(&shape)
                }
            });
        let mut setup = view.setup;
        egui::Grid::new("setup-settings").show(ui, |ui| {
            ui.label(text("setup-model"));
            let combo = ui
                .add_enabled_ui(has_document, |ui| {
                    egui::ComboBox::from_id_salt("setup-model")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (primitive, key) in primitives {
                                if ui.selectable_label(shape == primitive, text(key)).clicked() {
                                    self.set_mix_preview_shape(Some(primitive));
                                }
                            }
                            if let Some(name) = &custom_name
                                && ui.selectable_label(custom_selected, name).clicked()
                            {
                                if in_mix {
                                    self.set_mix_preview_shape(None);
                                } else if let Some(mesh) = self.preview.imported_mesh.clone() {
                                    self.action(UiAction::Request(CommandRequest::SetMesh {
                                        mesh,
                                    }));
                                }
                            }
                            ui.separator();
                            if ui.button(text("setup-import-model")).clicked() {
                                self.browse_preview_asset(true);
                                ui.close();
                            }
                        })
                        .response
                })
                .inner;
            self.workspace
                .layout
                .viewport_buttons
                .insert("setup-model", combo.rect);
            ui.end_row();
            ui.label(text("setup-plane-size"));
            let plane = shape == PreviewMesh::Plane;
            let size = ui
                .add_enabled_ui(has_document && plane, |ui| {
                    theme::slider(
                        ui,
                        egui::Slider::new(
                            &mut setup.plane_size,
                            PreviewSetup::MIN_PLANE_SIZE..=PreviewSetup::MAX_PLANE_SIZE,
                        )
                        .step_by(0.5)
                        .suffix(" m"),
                    )
                })
                .inner;
            self.workspace
                .layout
                .viewport_buttons
                .insert("setup-plane-size", size.rect);
            size.on_hover_text(text("setup-plane-size-tip"))
                .on_disabled_hover_text(text("setup-plane-size-disabled"));
            ui.end_row();
            ui.label(text("setup-resolution"));
            let resolution = self
                .session
                .snapshot()
                .and_then(|snapshot| {
                    snapshot
                        .graph
                        .material_output_extent(snapshot.graph.selected_output_ref())
                        .ok()
                })
                .map_or_else(|| "—".to_owned(), |extent| format!("{} px", extent.width));
            ui.label(resolution)
                .on_hover_text(text("setup-resolution-tip"));
            ui.end_row();
        });
        let double_sided = ui
            .add_enabled(
                has_document,
                egui::Checkbox::new(&mut setup.double_sided, text("setup-double-sided")),
            )
            .on_hover_text(text("setup-double-sided-tip"));
        self.workspace
            .layout
            .viewport_buttons
            .insert("setup-double-sided", double_sided.rect);
        if has_document && setup.is_valid() && setup != view.setup {
            self.action(UiAction::Request(CommandRequest::SetPreviewSetup { setup }));
            // A new plane size reframes the camera so the whole plane shows.
            if setup.plane_size != view.setup.plane_size && self.session.view_state().setup == setup
            {
                self.reset_viewport_camera();
            }
        }
    }

    fn display_tab(&mut self, ui: &mut egui::Ui, settings: &mut DisplaySettings) {
        let mut light = self.session.view_state().light.clone();
        egui::Grid::new("display-settings").show(ui, |ui| {
            ui.label(text("background"));
            egui::ComboBox::from_id_salt("viewport-background")
                .selected_text(text(background_label(settings.background)))
                .show_ui(ui, |ui| {
                    for mode in [
                        Background::Environment,
                        Background::Gradient,
                        Background::Flat,
                    ] {
                        ui.selectable_value(
                            &mut settings.background,
                            mode,
                            text(background_label(mode)),
                        );
                    }
                });
            ui.end_row();
            if settings.background == Background::Flat {
                ui.label(text("background-color"));
                ui.color_edit_button_rgb(&mut settings.flat_color);
                ui.end_row();
            }
            ui.label(text("field-of-view"));
            theme::slider(
                ui,
                egui::Slider::new(&mut settings.vertical_fov, 15.0..=100.0).suffix("°"),
            );
            ui.end_row();
            ui.label(text("tone-mapping"))
                .on_hover_text(text("tone-mapping-tip"));
            let tone = egui::ComboBox::from_id_salt("viewport-tone-mapping")
                .selected_text(text(tone_mapping_label(settings.tone_mapping)))
                .show_ui(ui, |ui| {
                    for mode in ToneMapping::ALL {
                        ui.selectable_value(
                            &mut settings.tone_mapping,
                            mode,
                            text(tone_mapping_label(mode)),
                        )
                        .on_hover_text(text(&format!("{}-tip", tone_mapping_label(mode))));
                    }
                })
                .response
                .on_hover_text(text("tone-mapping-tip"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("tone-mapping", tone.rect);
            ui.end_row();
            ui.label(text("display-exposure"))
                .on_hover_text(text("display-exposure-tip"));
            let exposure = theme::slider(
                ui,
                egui::Slider::new(&mut settings.exposure, DisplaySettings::EXPOSURE_RANGE)
                    .step_by(0.1)
                    .suffix(" EV"),
            )
            .on_hover_text(text("display-exposure-tip"));
            self.workspace
                .layout
                .viewport_buttons
                .insert("display-exposure", exposure.rect);
            ui.end_row();
            ui.label(text("light-intensity"));
            let intensity = theme::slider(ui, egui::Slider::new(&mut light.intensity, 0.0..=10.));
            self.workspace
                .layout
                .viewport_buttons
                .insert("light-intensity", intensity.rect);
            ui.end_row();
            ui.label(text("light-rotation"));
            theme::slider(
                ui,
                egui::Slider::new(&mut self.preview.environment_rotation, 0.0..=360.).suffix("°"),
            );
            ui.end_row();
            ui.label(text("shadow-resolution"));
            let resolution = egui::ComboBox::from_id_salt("viewport-shadow-resolution")
                .selected_text(shadow_resolution_label(settings.shadow_resolution))
                .show_ui(ui, |ui| {
                    use ShadowResolution::*;
                    for resolution in [Off, K1, K2, K4] {
                        ui.selectable_value(
                            &mut settings.shadow_resolution,
                            resolution,
                            shadow_resolution_label(resolution),
                        );
                    }
                })
                .response;
            self.workspace
                .layout
                .viewport_buttons
                .insert("shadow-resolution", resolution.rect);
            ui.end_row();
            ui.label(text("shadow-softness"));
            let softness = ui
                .add_enabled_ui(settings.shadow_resolution != ShadowResolution::Off, |ui| {
                    theme::slider(
                        ui,
                        egui::Slider::new(&mut settings.shadow_softness, 0.0..=1.0).step_by(0.01),
                    )
                })
                .inner;
            self.workspace
                .layout
                .viewport_buttons
                .insert("shadow-softness", softness.rect);
            ui.end_row();
            ui.label(text("shadow-strength"))
                .on_hover_text(text("shadow-strength-tip"));
            let strength = ui
                .add_enabled_ui(settings.shadow_resolution != ShadowResolution::Off, |ui| {
                    theme::slider(
                        ui,
                        egui::Slider::new(&mut settings.shadow_strength, 0.0..=1.0).step_by(0.01),
                    )
                })
                .inner;
            self.workspace
                .layout
                .viewport_buttons
                .insert("shadow-strength", strength.rect);
            ui.end_row();
        });
        if light != self.session.view_state().light.clone() {
            self.action(UiAction::Request(CommandRequest::SetLight { light }));
        }
        ui.checkbox(&mut settings.anti_aliasing, text("anti-aliasing"));
        ui.checkbox(&mut settings.grid, text("grid"));
        self.surface_controls(ui);
        ui.separator();
        ui.add(egui::Label::new(egui::RichText::new(text("orbit")).weak()).wrap());
    }
}

fn performance_tab(ui: &mut egui::Ui, settings: &mut DisplaySettings) {
    ui.horizontal(|ui| {
        ui.label(text("viewport-resolution"));
        egui::ComboBox::from_id_salt("viewport-resolution")
            .selected_text(match settings.resolution {
                ResolutionScale::Full => text("resolution-full"),
                ResolutionScale::ThreeQuarters => "75%".into(),
                ResolutionScale::Half => "50%".into(),
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut settings.resolution,
                    ResolutionScale::Full,
                    text("resolution-full"),
                );
                ui.selectable_value(
                    &mut settings.resolution,
                    ResolutionScale::ThreeQuarters,
                    "75%",
                );
                ui.selectable_value(&mut settings.resolution, ResolutionScale::Half, "50%");
            });
    });
    ui.checkbox(&mut settings.moving_resolution, text("moving-resolution"));
    ui.checkbox(
        &mut settings.moving_no_displacement,
        text("moving-displacement"),
    );
    ui.checkbox(&mut settings.moving_no_shadows, text("moving-shadows"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_preferences_persist_in_app_settings_and_default_for_legacy_settings() {
        let mut controls = Controls::new_material();
        let settings = DisplaySettings {
            background: Background::Flat,
            flat_color: [0.14, 0.25, 0.31],
            vertical_fov: 62.,
            grid: true,
            anti_aliasing: false,
            resolution: ResolutionScale::ThreeQuarters,
            moving_resolution: true,
            moving_no_displacement: true,
            moving_no_shadows: true,
            shadow_resolution: ShadowResolution::K4,
            shadow_softness: 0.75,
            shadow_strength: 0.55,
            tone_mapping: ToneMapping::AcesFilmic,
            exposure: -1.5,
        };
        let path =
            std::env::temp_dir().join(format!("texelith-display-{}.json", std::process::id()));
        controls.load_library_settings(Some(path.clone()));
        controls.library.settings.viewport = settings.clone();
        controls.library.save_settings();
        let mut reopened = Controls::new_material();
        reopened.load_library_settings(Some(path.clone()));
        std::fs::remove_file(path).unwrap();
        assert_eq!(reopened.library.settings.viewport, settings);
        assert_eq!(settings.render_scale(false), 0.75);
        assert_eq!(settings.render_scale(true), 0.5);
        assert_eq!(
            reopened
                .library
                .settings
                .viewport
                .effective_shadow_resolution(false),
            ShadowResolution::K4
        );
        assert_eq!(
            reopened
                .library
                .settings
                .viewport
                .effective_shadow_resolution(true),
            ShadowResolution::Off
        );
        let legacy: crate::library::Settings = serde_json::from_str("{}").unwrap();
        assert!(!legacy.viewport.moving_no_displacement);
        assert_eq!(legacy.viewport.render_scale(true), 1.);
        assert_eq!(
            legacy.viewport.effective_shadow_resolution(true),
            ShadowResolution::K2
        );
        assert_eq!(legacy.viewport.shadow_softness(), DEFAULT_SHADOW_SOFTNESS);
        assert_eq!(legacy.viewport.shadow_strength(), DEFAULT_SHADOW_STRENGTH);
        // Older settings files open with today's Standard curve at 0 EV.
        assert_eq!(legacy.viewport.tone_mapping, ToneMapping::Standard);
        assert_eq!(legacy.viewport.exposure(), 0.);
        let wild = DisplaySettings {
            exposure: 9.,
            ..Default::default()
        };
        assert_eq!(wild.exposure(), 4.);
    }
}
