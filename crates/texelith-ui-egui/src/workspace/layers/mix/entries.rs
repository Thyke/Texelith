//! Mask component and modifier catalogs, labels and combos.
use super::*;

/// What the stack's menus offer, with whether each entry reads the layer's height.
/// The first component starts the mask; later ones multiply into it.
pub(super) fn component_entries(first: bool, model: bool) -> Vec<(String, MaskItemKind, bool)> {
    let op = if first {
        MaskOp::Normal
    } else {
        MaskOp::Multiply
    };
    component_defaults(model)
        .into_iter()
        .map(|(info, source)| {
            (
                info.label(&source),
                MaskItemKind::Component {
                    source,
                    op,
                    opacity: 1.0,
                },
                info.needs_height,
            )
        })
        .collect()
}

#[cfg(test)]
#[test]
fn model_mask_entries_are_first_and_only_offered_to_model_documents() {
    let model = component_entries(true, true);
    let plane = component_entries(true, false);
    let is_mesh = |entry: &(String, MaskItemKind, bool)| matches!(&entry.1, MaskItemKind::Component { source, .. } if source.is_mesh_component());
    let split = model.iter().take_while(|entry| is_mesh(entry)).count();
    assert_eq!(split, 7);
    assert_eq!(model[split..], plane);
    assert!(!plane.iter().any(is_mesh));
}

/// White starts revealed and black hidden. Later in the stack white multiplies
/// (erasing removes) and black adds (painting reveals), so neither changes the
/// mask until painted.
pub(super) fn paint_component(white: bool, first: bool) -> MaskItemKind {
    MaskItemKind::Component {
        source: paint_default(white),
        op: match (first, white) {
            (true, _) => MaskOp::Normal,
            (false, true) => MaskOp::Multiply,
            (false, false) => MaskOp::Add,
        },
        opacity: 1.0,
    }
}

pub(super) fn modifier_entries() -> Vec<(String, MaskItemKind, bool)> {
    [
        MaskModifier::Levels {
            low: 0.2,
            high: 0.8,
        },
        MaskModifier::Invert,
        MaskModifier::Normalize,
        MaskModifier::Blur { radius_px: 4.0 },
        MaskModifier::Clamp { min: 0.0, max: 1.0 },
        MaskModifier::Projection {
            scale: [1.; 2],
            offset: [0.; 2],
            rotation: 0.,
        },
        MaskModifier::GradientRemap {
            stops: remap_preset(0).to_vec(),
        },
        MaskModifier::Distort {
            strength: 0.03,
            scale: 8,
            seed: 1,
            kind: NoiseKind::Perlin,
        },
    ]
    .into_iter()
    .map(|modifier| {
        let kind = MaskItemKind::Modifier(modifier);
        (item_name(&kind), kind, false)
    })
    .collect()
}

pub(super) fn set_component_field<T>(
    kind: &MaskItemKind,
    source: &MaskComponent,
    field: fn(&mut MaskComponent) -> &mut T,
    value: T,
) -> MaskItemKind {
    let mut source = source.clone();
    *field(&mut source) = value;
    edit_component(kind, source)
}

pub(super) fn edit_component(kind: &MaskItemKind, source: MaskComponent) -> MaskItemKind {
    match *kind {
        MaskItemKind::Component { op, opacity, .. } => MaskItemKind::Component {
            op,
            opacity,
            source,
        },
        _ => kind.clone(),
    }
}

/// A drop-down of fixed choices; returns the choice picked this frame.
pub(super) fn choice_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    selected: T,
    choices: &[(T, &str)],
    width: f32,
) -> (egui::Response, Option<T>) {
    let current = choices
        .iter()
        .find(|(value, _)| *value == selected)
        .map_or_else(String::new, |(_, key)| label(key));
    let mut picked = None;
    let response = egui::ComboBox::from_id_salt(salt)
        .width(width)
        .truncate()
        .selected_text(current)
        .show_ui(ui, |ui| {
            for &(value, key) in choices {
                if ui.selectable_label(value == selected, label(key)).clicked() && value != selected
                {
                    picked = Some(value);
                }
            }
        })
        .response;
    (response, picked)
}

pub(super) fn target_label(layer: &texelith_core::Layer) -> (&'static str, Icon) {
    match layer.kind {
        LayerKind::Group { .. } => ("group-layer-name", Icon::Folder),
        LayerKind::Paint { .. } => ("paint-layer-name", Icon::Brush),
        LayerKind::Decal { .. } => ("decal-layer-name", Icon::Image),
        LayerKind::Material {
            source: SurfaceSource::Noise(_),
            ..
        } => ("noise-layer-name", Icon::Layers),
        LayerKind::Material {
            source: SurfaceSource::Liquid(_),
            ..
        } => ("liquid-layer-name", Icon::Layers),
        LayerKind::Material {
            source: SurfaceSource::Imported(ref maps),
            ..
        } if maps.opacity.is_some() => ("atlas-layer-name", Icon::Layers),
        LayerKind::Material { .. } if texelith_core::AdjustSettings::of_layer(layer).is_some() => {
            ("adjust-layer-name", Icon::Settings)
        }
        LayerKind::Material { .. } => ("material-layer-name", Icon::Layers),
    }
}

pub(super) fn item_name(kind: &MaskItemKind) -> String {
    match *kind {
        MaskItemKind::Component { ref source, .. } => component_info(source).label(source),
        MaskItemKind::Modifier(ref modifier) => label(match modifier {
            MaskModifier::Levels { .. } => "mask-levels",
            MaskModifier::Invert => "mask-invert",
            MaskModifier::Blur { .. } => "mask-blur",
            MaskModifier::Clamp { .. } => "mask-clamp",
            MaskModifier::Projection { .. } => "mask-projection",
            MaskModifier::GradientRemap { .. } => "mask-gradient-remap",
            MaskModifier::Distort { .. } => "mask-distort",
            MaskModifier::Normalize => "mask-normalize",
        }),
    }
}
