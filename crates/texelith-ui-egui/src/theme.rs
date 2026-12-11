//! Layer Studio's palette, typography and shared widget treatments (logical points).
use egui::{
    Button, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Frame, Response,
    RichText, Stroke, TextStyle, Ui, vec2,
};

pub(crate) const BACKGROUND: Color32 = Color32::from_rgb(27, 28, 30);
pub(crate) const PANEL: Color32 = Color32::from_rgb(35, 36, 39);
pub(crate) const RAISED: Color32 = Color32::from_rgb(44, 45, 49);
pub(crate) const HOVER: Color32 = Color32::from_rgb(52, 54, 59);
pub(crate) const SEPARATOR: Color32 = Color32::from_rgb(51, 53, 58);
// Raised from the concept for WCAG 4.5:1 contrast, including on hovered controls.
pub(crate) const TEXT: Color32 = Color32::from_gray(238);
pub(crate) const SECONDARY: Color32 = Color32::from_rgb(163, 165, 171);
pub(crate) const DISABLED: Color32 = Color32::from_rgb(92, 94, 99);
// Selected workspace text shares the accent with the primary action and selection markers.
pub(crate) const ACCENT: Color32 = Color32::from_rgb(233, 151, 58);
pub(crate) const ON_ACCENT: Color32 = BACKGROUND;
pub(crate) const SUCCESS: Color32 = Color32::from_rgb(76, 175, 106);

pub(crate) fn layer_tag_colour(tag: texelith_core::TagColour) -> Color32 {
    use texelith_core::TagColour::*;
    match tag {
        Red => Color32::from_rgb(221, 79, 76),
        Orange => Color32::from_rgb(235, 142, 65),
        Yellow => Color32::from_rgb(222, 195, 72),
        Green => Color32::from_rgb(104, 178, 94),
        Teal => Color32::from_rgb(67, 183, 172),
        Blue => Color32::from_rgb(84, 152, 219),
        Purple => Color32::from_rgb(160, 126, 216),
        Pink => Color32::from_rgb(220, 125, 170),
    }
}

pub(crate) const XS: f32 = 4.;
pub(crate) const SM: f32 = 8.;
pub(crate) const MD: f32 = 12.;
pub(crate) const LG: f32 = 16.;
pub(crate) const XL: f32 = 24.;
pub(crate) const ENVIRONMENT_NAME_WIDTH: f32 = 5. * XL;
pub(crate) const RADIUS: u8 = 6;
const PILL_RADIUS: u8 = 10;
const PILL_OPACITY: f32 = 0.85;
const PILL_SHADOW: egui::epaint::Shadow = egui::epaint::Shadow {
    offset: [0, 2],
    blur: 8,
    spread: 0,
    color: Color32::from_black_alpha(65),
};
pub(crate) const BODY: f32 = 15.;
pub(crate) const SMALL: f32 = 13.;
pub(crate) const TITLE: f32 = 18.;
pub(crate) const ICON: f32 = 16.;
pub(crate) const TOOL_ICON: f32 = 20.;
pub(crate) const ICON_STROKE: f32 = 1.25;
pub(crate) const TITLE_BAR_HEIGHT: f32 = 56.;
pub(crate) const CHROME_CONTROL_HEIGHT: f32 = 36.;
pub(crate) const RESIZE_GRIP: f32 = XS;
const REGULAR: &str = "Inter Regular";
const SEMIBOLD: &str = "Inter SemiBold";

pub(crate) fn semibold(ui: &Ui, size: f32) -> FontId {
    FontId::new(size, TextStyle::Heading.resolve(ui.style()).family)
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [
        (
            REGULAR,
            include_bytes!("../assets/fonts/Inter-Regular.ttf").as_slice(),
        ),
        (
            SEMIBOLD,
            include_bytes!("../assets/fonts/Inter-SemiBold.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(bytes).into());
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, REGULAR.into());
    let mut bold = proportional.clone();
    bold.insert(0, SEMIBOLD.into());
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), bold);
    fonts
}

pub(crate) fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.text_styles.extend([
            (TextStyle::Small, FontId::proportional(SMALL)),
            (TextStyle::Body, FontId::proportional(BODY)),
            (TextStyle::Button, FontId::proportional(BODY)),
            (TextStyle::Monospace, FontId::proportional(BODY)),
            (
                TextStyle::Heading,
                FontId::new(TITLE, FontFamily::Name(SEMIBOLD.into())),
            ),
        ]);
        style.spacing.item_spacing = vec2(SM, XS);
        style.spacing.button_padding = vec2(SM, XS);
        style.spacing.interact_size.y = 28.;
        style.spacing.slider_rail_height = XS;
        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::dark();
        visuals.panel_fill = PANEL;
        visuals.window_fill = PANEL;
        visuals.window_corner_radius = RADIUS.into();
        visuals.menu_corner_radius = RADIUS.into();
        visuals.window_stroke = Stroke::new(1., SEPARATOR);
        visuals.extreme_bg_color = BACKGROUND;
        visuals.faint_bg_color = RAISED;
        visuals.code_bg_color = RAISED;
        visuals.hyperlink_color = TEXT;
        visuals.warn_fg_color = TEXT;
        visuals.error_fg_color = TEXT;
        visuals.override_text_color = Some(TEXT);
        visuals.weak_text_color = Some(SECONDARY);
        // egui fades the whole disabled widget. This blends TEXT to the disabled grey on PANEL.
        visuals.disabled_alpha = (DISABLED.r() - PANEL.r()) as f32 / (TEXT.r() - PANEL.r()) as f32;
        visuals.selection.bg_fill = HOVER;
        visuals.selection.stroke = Stroke::new(1., ACCENT);
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Circle;
        let widgets = &mut visuals.widgets;
        for (state, fill) in [
            (&mut widgets.noninteractive, PANEL),
            (&mut widgets.inactive, RAISED),
            (&mut widgets.hovered, HOVER),
            (&mut widgets.active, HOVER),
            (&mut widgets.open, HOVER),
        ] {
            state.corner_radius = RADIUS.into();
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1., SEPARATOR);
            state.fg_stroke = Stroke::new(1., TEXT);
            state.expansion = 0.;
        }
        widgets.active.fg_stroke.color = Color32::WHITE;
        widgets.active.bg_stroke.color = SECONDARY;
    });
}

fn section_caps(label: &str) -> String {
    if crate::material_ui::labels::is_turkish() {
        label.replace('i', "İ").to_uppercase()
    } else {
        label.to_uppercase()
    }
}

pub(crate) fn section_label(ui: &mut Ui, label: String) -> Response {
    ui.label(
        RichText::new(section_caps(&label))
            .font(semibold(ui, SMALL))
            .extra_letter_spacing(1.),
    )
}

pub(crate) fn panel_title(ui: &Ui, label: String) -> egui::CollapsingHeader {
    let title = RichText::new(label)
        .font(semibold(ui, SMALL))
        .extra_letter_spacing(1.)
        .color(SECONDARY);
    egui::CollapsingHeader::new(title)
}

pub(crate) fn segment(ui: &mut Ui, selected: bool, label: impl Into<String>) -> Response {
    let mut label = RichText::new(label).color(TEXT);
    if selected {
        label = label.font(semibold(ui, BODY));
    }
    ui.selectable_label(selected, label)
}

pub(crate) fn accent_segment(ui: &mut Ui, selected: bool, label: String, radius: u8) -> Response {
    let text = RichText::new(label).color(if selected { ON_ACCENT } else { TEXT });
    ui.add(
        Button::selectable(selected, text)
            .frame_when_inactive(true)
            .corner_radius(radius)
            .fill(if selected { ACCENT } else { RAISED }),
    )
}

pub(crate) enum PrimaryButtonStyle {
    Panel,
    Title,
    Icon,
}

pub(crate) fn primary_button(
    ui: &mut Ui,
    label: String,
    enabled: bool,
    icon: crate::workspace::studio::Icon,
    style: PrimaryButtonStyle,
) -> Response {
    let (fill, text) = if enabled {
        (ACCENT, ON_ACCENT)
    } else {
        (RAISED, TEXT)
    };
    let title = RichText::new(&label).font(semibold(ui, TITLE)).color(text);
    let glyph = egui::Atom::paint(egui::Vec2::splat(ICON), move |ui, args| {
        crate::workspace::studio::paint_icon(ui, icon, args.rect.center(), ICON, text)
    });
    let button = match style {
        PrimaryButtonStyle::Panel => {
            Button::new((egui::Atom::grow(), glyph, title, egui::Atom::grow()))
                .min_size(vec2(ui.available_width(), 42.))
        }
        PrimaryButtonStyle::Title => {
            Button::new(title).min_size(vec2(XL * 2., CHROME_CONTROL_HEIGHT))
        }
        PrimaryButtonStyle::Icon => {
            Button::new(glyph).min_size(egui::Vec2::splat(CHROME_CONTROL_HEIGHT))
        }
    };
    let response = ui.add_enabled(enabled, button.fill(fill));
    if matches!(style, PrimaryButtonStyle::Icon) {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
        response.on_hover_text(label)
    } else {
        response
    }
}

/// Floating viewport controls use the same panel finish with a larger corner radius.
pub(crate) fn pill_frame() -> Frame {
    Frame::new()
        .fill(RAISED.gamma_multiply(PILL_OPACITY))
        .stroke(Stroke::new(1., SEPARATOR))
        .corner_radius(PILL_RADIUS)
        .shadow(PILL_SHADOW)
        .inner_margin(XS)
}

pub(crate) fn separator(ui: &mut Ui) {
    ui.add(egui::Separator::default().spacing(SM));
}

/// egui shares the slider fill with text selection and the resting thumb with the rail.
/// Scope the accent to the track, outlining the resting thumb and filling the active thumb.
pub(crate) fn slider(ui: &mut Ui, slider: egui::Slider<'_>) -> Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.selection.bg_fill = ACCENT;
        visuals.widgets.inactive.bg_fill = HOVER;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.5, ACCENT);
        visuals.widgets.hovered.bg_fill = ACCENT;
        visuals.widgets.active.bg_fill = ACCENT;
        for state in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            state.expansion = -2.;
        }
        ui.add(slider)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_installs_inter_and_the_accessible_palette() {
        let ctx = Context::default();
        apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            ui.fonts_mut(|fonts| {
                for (family, name) in [
                    (FontFamily::Proportional, REGULAR),
                    (FontFamily::Name(SEMIBOLD.into()), SEMIBOLD),
                ] {
                    let chain = &fonts.definitions().families[&family];
                    assert_eq!(chain[0], name);
                    assert!(chain.len() > 1);
                    assert!(fonts.has_glyphs(&FontId::new(BODY, family), "çğıİöşü"));
                }
            });
            let visuals = ui.visuals();
            assert_eq!(visuals.panel_fill, PANEL);
            assert_eq!(visuals.extreme_bg_color, BACKGROUND);
            assert_eq!(visuals.widgets.inactive.bg_fill, RAISED);
            assert_eq!(visuals.widgets.hovered.bg_fill, HOVER);
            assert_eq!(visuals.text_color(), TEXT);
            assert_eq!(visuals.weak_text_color(), SECONDARY);
            assert_eq!(visuals.selection.stroke.color, ACCENT);
            assert_eq!(visuals.selection.bg_fill, HOVER);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn studio_chrome_uses_theme_colours() {
        macro_rules! check_files {
            ($($name:literal),+ $(,)?) => {$(
                for line in include_str!($name).lines() {
                    // These two pixels are material input data for previews and diagnostics.
                    let data = $name == "workspace/mod.rs" && matches!(line.trim(),
                        "MapKind::Normal => egui::Color32::from_rgb(128, 128, 255)," |
                        "let image = egui::ColorImage::filled([256, 128], egui::Color32::from_rgb(20, 40, 80));"
                    );
                    assert!(!line.contains("AMBER") && (data || !line.contains("Color32::from_rgb(")),
                        "{} contains an unthemed colour: {}", $name, line);
                }
            )+};
        }
        check_files!(
            "workspace/studio.rs",
            "workspace/title_bar.rs",
            "workspace/mod.rs",
            "workspace/cards.rs",
            "workspace/layers.rs",
            "inspectors/rows.rs",
            "inspectors/gestures.rs",
            "export_jobs/panel.rs",
            "compare/runtime.rs",
            "project_batch/panel.rs",
            "startup.rs"
        );
    }
}
