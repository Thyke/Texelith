//! Presentation metadata for authored mask components.
//! The serialized component variants remain the project-file contract.

use super::{FluentArgs, label, labels, noise_preview};
use std::ops::RangeInclusive;
use texelith_core::{
    CurvatureMode, LayerMaskChannel, MaskChannel, MaskComponent, NoiseKind, PatternKind,
    PositionAxis,
};

pub(crate) const NOISES: [(NoiseKind, &str); 3] = [
    (NoiseKind::Value, "mask-noise-value"),
    (NoiseKind::Perlin, "mask-noise-perlin"),
    (NoiseKind::Worley, "mask-noise-worley"),
];
pub(super) const CURVATURES: [(CurvatureMode, &str); 2] = [
    (CurvatureMode::Edges, "mask-edges"),
    (CurvatureMode::Cavities, "mask-cavities"),
];
pub(super) const IMAGE_CHANNELS: [(MaskChannel, &str); 5] = [
    (MaskChannel::Luminance, "mask-luma"),
    (MaskChannel::Red, "mask-red"),
    (MaskChannel::Green, "mask-green"),
    (MaskChannel::Blue, "mask-blue"),
    (MaskChannel::Alpha, "mask-alpha"),
];
pub(super) const LAYER_CHANNELS: [(LayerMaskChannel, &str); 5] = [
    (LayerMaskChannel::Coverage, "mask-coverage"),
    (LayerMaskChannel::Height, "mask-height"),
    (LayerMaskChannel::AlbedoLuminance, "mask-albedo-luma"),
    (LayerMaskChannel::Roughness, "material-solid-roughness"),
    (LayerMaskChannel::Metallic, "material-solid-metallic"),
];
pub(super) const PATTERNS: [(PatternKind, &str); 5] = [
    (PatternKind::Stripes, "mask-pattern-stripes"),
    (PatternKind::Checker, "mask-pattern-checker"),
    (PatternKind::Bricks, "mask-pattern-bricks"),
    (PatternKind::Dots, "mask-pattern-dots"),
    (PatternKind::Hexagons, "mask-pattern-hexagons"),
];

type Field<T> = fn(&mut MaskComponent) -> &mut T;

macro_rules! field {
    ($variant:ident, $field:ident) => {
        |source| {
            let MaskComponent::$variant { $field, .. } = source else {
                unreachable!("parameter accessed on the wrong component");
            };
            $field
        }
    };
}

pub(super) enum Parameter {
    Float(&'static str, RangeInclusive<f32>, Field<f32>),
    UInt(&'static str, RangeInclusive<u32>, Field<u32>),
    Toggle(&'static str, Field<bool>),
    Curvature(Field<CurvatureMode>),
    Noise(Field<NoiseKind>),
    Pattern(Field<PatternKind>),
    Seed(Field<u32>),
    ImageChannel(Field<MaskChannel>),
    LayerChannel(Field<LayerMaskChannel>),
    Hint(&'static str),
    ReplaceImage,
}

const fn float(key: &'static str, range: RangeInclusive<f32>, field: Field<f32>) -> Parameter {
    // The shared inspector row derives smooth slider speed from the range.
    Parameter::Float(key, range, field)
}

#[derive(PartialEq, Eq)]
pub(super) enum MaskBasis {
    Image,
    Mesh,
}

enum Decoration {
    None,
    Curvature {
        cavities: &'static str,
        mode: Field<CurvatureMode>,
    },
    Noise(Field<NoiseKind>),
    Pattern(Field<PatternKind>),
    Paint(Field<bool>),
}

pub(super) struct MaskComponentInfo {
    key: &'static str,
    pub(super) basis: MaskBasis,
    pub(super) needs_height: bool,
    pub(super) parameters: &'static [Parameter],
    pub(super) preview: fn(&MaskComponent, f32, f32) -> f32,
    defaults: &'static [(usize, MaskComponent)],
    decoration: Decoration,
}

impl MaskComponentInfo {
    pub(super) fn label(&self, source: &MaskComponent) -> String {
        let mut source = source.clone();
        match self.decoration {
            Decoration::None => label(self.key),
            Decoration::Curvature { cavities, mode } => {
                label(if *mode(&mut source) == CurvatureMode::Cavities {
                    cavities
                } else {
                    self.key
                })
            }
            Decoration::Noise(kind) => {
                let kind = *kind(&mut source);
                let key = NOISES
                    .iter()
                    .find(|(noise, _)| *noise == kind)
                    .map_or("mask-noise-value", |(_, key)| *key);
                let mut args = FluentArgs::new();
                args.set("kind", label(key));
                labels::format(self.key, Some(&args))
            }
            Decoration::Paint(white) => label(if *white(&mut source) {
                "mask-paint-white"
            } else {
                self.key
            }),
            Decoration::Pattern(kind) => label(PATTERNS[*kind(&mut source) as usize].1),
        }
    }
}

pub(super) fn component_defaults(model: bool) -> Vec<(&'static MaskComponentInfo, MaskComponent)> {
    let mut entries = MASK_COMPONENTS
        .iter()
        .copied()
        .filter(|info| model || info.basis != MaskBasis::Mesh)
        .flat_map(|info| {
            info.defaults
                .iter()
                .filter(|(order, _)| *order != usize::MAX)
                .map(move |(order, source)| (*order, info, source.clone()))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|(order, _, _)| *order);
    entries
        .into_iter()
        .map(|(_, info, source)| (info, source))
        .collect()
}

pub(super) fn paint_default(white: bool) -> MaskComponent {
    PAINT.defaults[usize::from(white)].1.clone()
}

pub(super) fn component_info(source: &MaskComponent) -> &'static MaskComponentInfo {
    match source {
        MaskComponent::MeshCurvature { .. } => &MESH_CURVATURE,
        MaskComponent::MeshAo => &MESH_AO,
        MaskComponent::MeshNormalDirection { .. } => &MESH_NORMAL_DIRECTION,
        MaskComponent::MeshPositionGradient { .. } => &MESH_POSITION_GRADIENT,
        MaskComponent::MeshId { .. } => &MESH_ID,
        MaskComponent::MeshNoise { .. } => &MESH_NOISE,
        MaskComponent::Curvature { .. } => &CURVATURE,
        MaskComponent::AmbientOcclusion { .. } => &AMBIENT_OCCLUSION,
        MaskComponent::Height => &HEIGHT,
        MaskComponent::Noise { .. } => &NOISE,
        MaskComponent::Pattern { .. } => &PATTERN,
        MaskComponent::Solid { .. } => &SOLID,
        MaskComponent::PositionGradient { .. } => &POSITION_GRADIENT,
        MaskComponent::NormalDirection { .. } => &NORMAL_DIRECTION,
        MaskComponent::Paint { .. } => &PAINT,
        MaskComponent::TextureMap { .. } => &TEXTURE_MAP,
        MaskComponent::Layer { .. } => &LAYER,
        MaskComponent::BaseMap { .. } => &BASE_MAP,
    }
}

const MASK_COMPONENTS: &[&MaskComponentInfo] = &[
    &MESH_CURVATURE,
    &MESH_AO,
    &MESH_NORMAL_DIRECTION,
    &MESH_POSITION_GRADIENT,
    &MESH_ID,
    &MESH_NOISE,
    &CURVATURE,
    &AMBIENT_OCCLUSION,
    &HEIGHT,
    &NOISE,
    &SOLID,
    &POSITION_GRADIENT,
    &NORMAL_DIRECTION,
    &PAINT,
    &TEXTURE_MAP,
    &LAYER,
];

const fn noise(kind: NoiseKind) -> MaskComponent {
    MaskComponent::Noise {
        kind,
        scale: 8,
        octaves: 3,
        seed: 1,
    }
}

fn checker(_: &MaskComponent, u: f32, v: f32) -> f32 {
    if (((u * 3.) as u32 + (v * 3.) as u32) & 1) == 0 {
        0.35
    } else {
        0.6
    }
}

const MESH_CURVATURE: MaskComponentInfo = MaskComponentInfo {
    key: "mask-mesh-edges",
    basis: MaskBasis::Mesh,
    needs_height: false,
    parameters: &[],
    preview: checker,
    defaults: &[
        (
            0,
            MaskComponent::MeshCurvature {
                mode: CurvatureMode::Edges,
            },
        ),
        (
            5,
            MaskComponent::MeshCurvature {
                mode: CurvatureMode::Cavities,
            },
        ),
    ],
    decoration: Decoration::Curvature {
        cavities: "mask-mesh-cavities",
        mode: field!(MeshCurvature, mode),
    },
};

const MESH_AO: MaskComponentInfo = MaskComponentInfo {
    key: "mask-mesh-ao",
    basis: MaskBasis::Mesh,
    needs_height: false,
    parameters: &[],
    preview: checker,
    defaults: &[(1, MaskComponent::MeshAo)],
    decoration: Decoration::None,
};

const MESH_NORMAL_DIRECTION: MaskComponentInfo = MaskComponentInfo {
    key: "mask-mesh-normal",
    basis: MaskBasis::Mesh,
    needs_height: false,
    parameters: &[],
    preview: checker,
    defaults: &[(
        2,
        MaskComponent::MeshNormalDirection {
            direction: [0., 1., 0.],
            threshold: 0.5,
            softness: 0.1,
        },
    )],
    decoration: Decoration::None,
};

const MESH_POSITION_GRADIENT: MaskComponentInfo = MaskComponentInfo {
    key: "mask-mesh-position",
    basis: MaskBasis::Mesh,
    needs_height: false,
    parameters: &[],
    preview: checker,
    defaults: &[(
        3,
        MaskComponent::MeshPositionGradient {
            axis: PositionAxis::Y,
            offset: 0.5,
            softness: 0.15,
        },
    )],
    decoration: Decoration::None,
};

const MESH_ID: MaskComponentInfo = MaskComponentInfo {
    key: "mask-mesh-id",
    basis: MaskBasis::Mesh,
    needs_height: false,
    parameters: &[],
    preview: checker,
    defaults: &[(
        4,
        MaskComponent::MeshId {
            colour: [121. / 255., 55. / 255., 158. / 255.],
            tolerance: 0.01,
        },
    )],
    decoration: Decoration::None,
};

/// World-space noise on a model (A-1): no seams across UV islands.
const MESH_NOISE: MaskComponentInfo = MaskComponentInfo {
    key: "mask-mesh-noise",
    basis: MaskBasis::Mesh,
    needs_height: false,
    parameters: &[
        Parameter::UInt("mask-noise-scale", 1..=64, field!(MeshNoise, scale)),
        Parameter::UInt("mask-octaves", 1..=8, field!(MeshNoise, octaves)),
        Parameter::Seed(field!(MeshNoise, seed)),
    ],
    preview: |source, u, v| {
        let MaskComponent::MeshNoise { seed, .. } = *source else {
            unreachable!()
        };
        noise_preview(NoiseKind::Value, seed, u, v)
    },
    defaults: &[(
        // Last of the mesh entries (after the mesh ID, by catalog order).
        4,
        MaskComponent::MeshNoise {
            scale: 6,
            octaves: 4,
            seed: 1,
        },
    )],
    decoration: Decoration::None,
};

const CURVATURE: MaskComponentInfo = MaskComponentInfo {
    key: "mask-edges",
    basis: MaskBasis::Image,
    needs_height: true,
    parameters: &[
        Parameter::Curvature(field!(Curvature, mode)),
        float("mask-detail", 0.0..=1.0, field!(Curvature, detail)),
    ],
    preview: |source, u, v| match *source {
        MaskComponent::Curvature {
            mode: CurvatureMode::Edges,
            ..
        } => {
            let line = |t: f32| ((t * 2.).fract() - 0.5).abs() < 0.12;
            if line(u) || line(v) { 0.9 } else { 0.12 }
        }
        MaskComponent::Curvature {
            mode: CurvatureMode::Cavities,
            ..
        } => {
            let d = (((u * 2.).fract() - 0.5).powi(2) + ((v * 2.).fract() - 0.5).powi(2)).sqrt();
            0.1 + 0.8 * (1. - d * 2.).max(0.)
        }
        _ => unreachable!(),
    },
    defaults: &[
        (
            6,
            MaskComponent::Curvature {
                mode: CurvatureMode::Edges,
                detail: 0.5,
            },
        ),
        (
            7,
            MaskComponent::Curvature {
                mode: CurvatureMode::Cavities,
                detail: 0.5,
            },
        ),
    ],
    decoration: Decoration::Curvature {
        cavities: "mask-cavities",
        mode: field!(Curvature, mode),
    },
};

const AMBIENT_OCCLUSION: MaskComponentInfo = MaskComponentInfo {
    key: "mask-ambient-occlusion",
    basis: MaskBasis::Image,
    needs_height: true,
    parameters: &[float(
        "mask-detail",
        0.0..=1.0,
        field!(AmbientOcclusion, detail),
    )],
    preview: |_, u, v| (((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 1.8).clamp(0.1, 0.9),
    defaults: &[(8, MaskComponent::AmbientOcclusion { detail: 0.5 })],
    decoration: Decoration::None,
};

const HEIGHT: MaskComponentInfo = MaskComponentInfo {
    key: "mask-height",
    basis: MaskBasis::Image,
    needs_height: true,
    parameters: &[Parameter::Hint("mask-height-hint")],
    preview: |_, u, v| 0.15 + 0.7 * (u * 0.6 + v * 0.4),
    defaults: &[(9, MaskComponent::Height)],
    decoration: Decoration::None,
};

const NOISE: MaskComponentInfo = MaskComponentInfo {
    key: "mask-item-noise",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[
        Parameter::Noise(field!(Noise, kind)),
        Parameter::UInt("mask-noise-scale", 1..=64, field!(Noise, scale)),
        Parameter::UInt("mask-octaves", 1..=8, field!(Noise, octaves)),
        Parameter::Seed(field!(Noise, seed)),
    ],
    preview: |source, u, v| {
        let MaskComponent::Noise { kind, seed, .. } = *source else {
            unreachable!()
        };
        noise_preview(kind, seed, u, v)
    },
    defaults: &[
        (10, noise(NoiseKind::Value)),
        (11, noise(NoiseKind::Perlin)),
        (12, noise(NoiseKind::Worley)),
    ],
    decoration: Decoration::Noise(field!(Noise, kind)),
};

const SOLID: MaskComponentInfo = MaskComponentInfo {
    key: "mask-item-solid",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[float("mask-value", 0.0..=1.0, field!(Solid, value))],
    preview: |source, _, _| {
        let MaskComponent::Solid { value } = *source else {
            unreachable!()
        };
        value
    },
    defaults: &[(13, MaskComponent::Solid { value: 0.5 })],
    decoration: Decoration::None,
};

pub(super) fn pattern_default(kind: PatternKind) -> MaskComponent {
    MaskComponent::Pattern {
        kind,
        scale: 8,
        angle: 0.0,
        width: 0.45,
        softness: 0.05,
        offset_x: 0.0,
        offset_y: 0.0,
        seed: 0,
    }
}

const PATTERN: MaskComponentInfo = MaskComponentInfo {
    key: "mask-pattern",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[
        Parameter::Pattern(field!(Pattern, kind)),
        Parameter::UInt("mask-noise-scale", 1..=64, field!(Pattern, scale)),
        float("mask-angle", 0.0..=360.0, field!(Pattern, angle)),
        float("mask-pattern-width", 0.0..=1.0, field!(Pattern, width)),
        float("mask-softness", 0.0..=1.0, field!(Pattern, softness)),
        float("mask-offset-u", -1.0..=1.0, field!(Pattern, offset_x)),
        float("mask-offset-v", -1.0..=1.0, field!(Pattern, offset_y)),
        Parameter::Seed(field!(Pattern, seed)),
    ],
    preview: checker,
    defaults: &[],
    decoration: Decoration::Pattern(field!(Pattern, kind)),
};

const POSITION_GRADIENT: MaskComponentInfo = MaskComponentInfo {
    key: "mask-position-gradient",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[
        float("mask-angle", 0.0..=360.0, field!(PositionGradient, angle)),
        float(
            "mask-gradient-offset",
            -1.0..=1.0,
            field!(PositionGradient, offset),
        ),
        float(
            "mask-softness",
            0.0..=1.0,
            field!(PositionGradient, softness),
        ),
        Parameter::Toggle("mask-mirror", field!(PositionGradient, mirror)),
    ],
    preview: |source, u, v| {
        let MaskComponent::PositionGradient {
            angle,
            offset,
            softness,
            mirror,
        } = *source
        else {
            unreachable!()
        };
        {
            let (sin, cos) = angle.to_radians().sin_cos();
            let axis = ((2. * u - 1.) * cos - (2. * v - 1.) * sin) / (cos.abs() + sin.abs());
            let distance = if mirror { axis.abs() } else { axis } - offset;
            if softness == 0.0 {
                if distance >= 0.0 { 1.0 } else { 0.0 }
            } else if mirror {
                distance / softness
            } else {
                0.5 + distance / (2.0 * softness)
            }
        }
    },
    defaults: &[(
        14,
        MaskComponent::PositionGradient {
            angle: 0.0,
            offset: 0.0,
            softness: 1.0,
            mirror: false,
        },
    )],
    decoration: Decoration::None,
};

const NORMAL_DIRECTION: MaskComponentInfo = MaskComponentInfo {
    key: "mask-normal-direction",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[
        float("mask-angle", 0.0..=360.0, field!(NormalDirection, angle)),
        float("mask-tilt", 0.0..=90.0, field!(NormalDirection, tilt)),
        float(
            "mask-softness",
            0.0..=1.0,
            field!(NormalDirection, softness),
        ),
    ],
    preview: |source, u, v| {
        let MaskComponent::NormalDirection { angle, .. } = *source else {
            unreachable!()
        };
        {
            let (sin, cos) = angle.to_radians().sin_cos();
            0.5 + ((u - 0.5) * cos - (v - 0.5) * sin) * 1.4
        }
    },
    defaults: &[(
        15,
        MaskComponent::NormalDirection {
            angle: 90.0,
            tilt: 15.0,
            softness: 0.25,
        },
    )],
    decoration: Decoration::None,
};

const PAINT: MaskComponentInfo = MaskComponentInfo {
    key: "mask-paint-black",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[Parameter::Hint("mask-paint-hint")],
    preview: |source, u, v| {
        let MaskComponent::Paint { white } = *source else {
            unreachable!()
        };
        {
            if ((u - v).abs() < 0.2) != white {
                0.9
            } else {
                0.12
            }
        }
    },
    defaults: &[
        (usize::MAX, MaskComponent::Paint { white: false }),
        (usize::MAX, MaskComponent::Paint { white: true }),
    ],
    decoration: Decoration::Paint(field!(Paint, white)),
};

const TEXTURE_MAP: MaskComponentInfo = MaskComponentInfo {
    key: "mask-item-texture",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[
        Parameter::ImageChannel(field!(TextureMap, channel)),
        Parameter::UInt("mask-tiles", 1..=16, field!(TextureMap, tiling)),
        float("mask-offset-u", -1.0..=1.0, |source| {
            let MaskComponent::TextureMap { offset, .. } = source else {
                unreachable!()
            };
            &mut offset[0]
        }),
        float("mask-offset-v", -1.0..=1.0, |source| {
            let MaskComponent::TextureMap { offset, .. } = source else {
                unreachable!()
            };
            &mut offset[1]
        }),
        Parameter::ReplaceImage,
    ],
    preview: checker,
    defaults: &[],
    decoration: Decoration::None,
};

const LAYER: MaskComponentInfo = MaskComponentInfo {
    key: "mask-item-texture",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[Parameter::LayerChannel(field!(Layer, channel))],
    preview: checker,
    defaults: &[],
    decoration: Decoration::None,
};

const BASE_MAP: MaskComponentInfo = MaskComponentInfo {
    key: "mask-item-texture",
    basis: MaskBasis::Image,
    needs_height: false,
    parameters: &[Parameter::LayerChannel(field!(BaseMap, channel))],
    preview: checker,
    defaults: &[],
    decoration: Decoration::None,
};
