//! Generator presets (A-1): ready-made mask stacks over the existing mask
//! components, with a few exposed controls, and the world-scale record that
//! keeps their noise the same physical size on any plane or model.
//!
//! A preset is only a recipe. [`GeneratorPreset::build`] returns an ordinary
//! [`MaskStack`]: every item stays editable, and the stack remembers which
//! preset made it ([`GeneratorRecord`]) so the panel can show Amount and
//! Sharpness first. Scale lives in the stack's [`WorldScale`].
//!
//! # World scale
//!
//! Noise, pattern and distortion periods are integers per UV tile, so they
//! tile seamlessly. A world-scale stack records the world size of one UV tile
//! (`tile_metres`) its periods were resolved for, and a per-layer `scale`
//! multiplier on feature size. Recalibrating to another tile size or scale
//! multiplies every period by `(new tile / old tile) * (old scale / new
//! scale)`, rounded. Stacks without the record (every project saved before
//! A-1) keep today's UV-relative periods and evaluate exactly as before.
//!
//! The Plane preview keeps the material's texel size and repeats it (V-4), so
//! one UV tile is always [`crate::PreviewSetup::DEFAULT_PLANE_SIZE`] metres on
//! a plane of any size. A model's tile size comes from its texel density:
//! [`uv_tile_metres`].

use super::{
    CurvatureMode, Layer, LayerKind, MaskComponent, MaskItem, MaskItemKind, MaskModifier, MaskOp,
    MaskStack, NoiseKind, PositionAxis, PrivateNode,
};
use crate::{CoreError, MaterialNodeParams as P, NodeId};
use serde::{Deserialize, Serialize};

/// World size of one UV tile on the Plane preview, in metres.
pub const PLANE_TILE_METRES: f32 = crate::PreviewSetup::DEFAULT_PLANE_SIZE;

/// The world size one UV tile of a stack's integer periods stands for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldScale {
    /// World size of one UV tile, in metres, the periods were resolved for.
    pub tile_metres: f32,
    /// Per-layer multiplier on feature size: 2 makes every feature twice as large.
    #[serde(default = "unit")]
    pub scale: f32,
}

const fn unit() -> f32 {
    1.0
}

impl WorldScale {
    pub const MIN_SCALE: f32 = 0.25;
    pub const MAX_SCALE: f32 = 4.0;

    pub fn new(tile_metres: f32) -> Self {
        Self {
            tile_metres,
            scale: 1.0,
        }
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if (0.01..=1000.0).contains(&self.tile_metres)
            && (Self::MIN_SCALE..=Self::MAX_SCALE).contains(&self.scale)
        {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial("invalid mask world scale"))
        }
    }

    /// Integer periods per tile for features `metres` across, at this scale.
    pub fn periods(&self, metres: f32) -> u32 {
        (self.tile_metres / (metres * self.scale))
            .round()
            .clamp(1.0, 64.0) as u32
    }
}

/// The built-in generator presets, in menu order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GeneratorPreset {
    EdgeWear,
    DirtInCavities,
    DustOnTop,
    RustPatches,
    Leaks,
    WetPuddles,
    MossInCrevices,
    SnowOnTop,
}

/// Which preset made a stack and its exposed controls.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratorRecord {
    pub preset: GeneratorPreset,
    /// How much of the surface the mask covers, 0..1.
    pub amount: f32,
    /// How hard its edges are, 0..1.
    pub sharpness: f32,
}

impl GeneratorRecord {
    pub fn new(preset: GeneratorPreset) -> Self {
        Self {
            preset,
            amount: 0.5,
            sharpness: 0.5,
        }
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if (0.0..=1.0).contains(&self.amount) && (0.0..=1.0).contains(&self.sharpness) {
            Ok(())
        } else {
            Err(CoreError::InvalidMaterial("invalid generator controls"))
        }
    }
}

/// The item ID of the final coverage Levels every preset ends with. Amount and
/// Sharpness drive it.
const COVERAGE: u64 = 100;
/// Placeholder private node IDs. Installing a stack always reallocates them.
const PLACEHOLDER: u64 = 1 << 40;

impl GeneratorPreset {
    pub const ALL: [Self; 8] = [
        Self::EdgeWear,
        Self::DirtInCavities,
        Self::DustOnTop,
        Self::RustPatches,
        Self::Leaks,
        Self::WetPuddles,
        Self::MossInCrevices,
        Self::SnowOnTop,
    ];

    /// The localization key of the preset's name.
    pub fn key(self) -> &'static str {
        match self {
            Self::EdgeWear => "generator-edge-wear",
            Self::DirtInCavities => "generator-dirt-cavities",
            Self::DustOnTop => "generator-dust-top",
            Self::RustPatches => "generator-rust-patches",
            Self::Leaks => "generator-leaks",
            Self::WetPuddles => "generator-wet-puddles",
            Self::MossInCrevices => "generator-moss-crevices",
            Self::SnowOnTop => "generator-snow-top",
        }
    }

    /// A stable lower-case identifier, used for thumbnail files.
    pub fn id(self) -> &'static str {
        match self {
            Self::EdgeWear => "edge-wear",
            Self::DirtInCavities => "dirt-cavities",
            Self::DustOnTop => "dust-top",
            Self::RustPatches => "rust-patches",
            Self::Leaks => "leaks",
            Self::WetPuddles => "wet-puddles",
            Self::MossInCrevices => "moss-crevices",
            Self::SnowOnTop => "snow-top",
        }
    }

    /// Coverage-Levels centre at Amount 0 and 1, and its width at Sharpness 0 and 1.
    fn coverage(self) -> ([f32; 2], [f32; 2]) {
        match self {
            // Centres at Amount 0.5 sit near the 65th-80th percentile of each
            // stack's field on CC0 brick and rock walls (see the GPU tests).
            Self::EdgeWear => ([0.95, 0.5], [0.34, 0.04]),
            Self::DirtInCavities => ([0.62, 0.22], [0.5, 0.06]),
            Self::DustOnTop => ([0.55, 0.15], [0.26, 0.04]),
            Self::RustPatches => ([0.95, 0.55], [0.4, 0.04]),
            Self::Leaks => ([0.8, 0.4], [0.44, 0.06]),
            Self::WetPuddles => ([0.95, 0.68], [0.3, 0.02]),
            Self::MossInCrevices => ([0.7, 0.3], [0.46, 0.06]),
            Self::SnowOnTop => ([0.45, 0.05], [0.4, 0.04]),
        }
    }

    /// The coverage Levels for these controls: a band whose centre falls as
    /// Amount rises and whose width shrinks as Sharpness rises.
    fn levels(self, record: &GeneratorRecord) -> MaskModifier {
        let ([c0, c1], [w0, w1]) = self.coverage();
        let centre = c0 + (c1 - c0) * record.amount.clamp(0.0, 1.0);
        let width = w0 + (w1 - w0) * record.sharpness.clamp(0.0, 1.0);
        let low = (centre - width * 0.5).clamp(0.0, 0.98);
        let high = (centre + width * 0.5).clamp(low + 0.01, 1.0);
        MaskModifier::Levels { low, high }
    }

    /// The mask stack for these controls. `model` selects the baked mesh
    /// components; a plane uses the image-space ones over the stack height.
    pub fn build(self, record: GeneratorRecord, world: WorldScale, model: bool) -> MaskStack {
        let items = self.items(&record, world, model);
        let mut stack = MaskStack {
            items,
            output: PrivateNode {
                id: NodeId(PLACEHOLDER),
                params: P::SmartMask {
                    source: crate::MaskSource::Cavities,
                    detail: super::default_detail(),
                    invert: false,
                    low: 0.2,
                    high: 0.6,
                    breakup: 0.0,
                    noise_scale: 8,
                    seed: 1,
                    document: None,
                },
            },
            world: Some(world),
            generator: Some(record),
        };
        let mut next = PLACEHOLDER;
        for item in &mut stack.items {
            item.derived = derived_nodes(&item.kind, &mut next);
        }
        stack.sync_detail();
        stack
    }

    fn items(self, record: &GeneratorRecord, world: WorldScale, model: bool) -> Vec<MaskItem> {
        use MaskComponent as C;
        let noise = |kind, metres: f32, octaves, seed| C::Noise {
            kind,
            scale: world.periods(metres),
            octaves,
            seed,
        };
        let edges = if model {
            C::MeshCurvature {
                mode: CurvatureMode::Edges,
            }
        } else {
            C::Curvature {
                mode: CurvatureMode::Edges,
                detail: 0.65,
            }
        };
        let normalize = || modifier(MaskModifier::Normalize);
        // Cavities and occlusion come from the stack height on planes and
        // models alike: a convex model's baked maps have none, while its
        // material's grooves do. Models add their baked occlusion on top.
        let cavities = |detail| C::Curvature {
            mode: CurvatureMode::Cavities,
            detail,
        };
        let occlusion = |detail| C::AmbientOcclusion { detail };
        let baked_occlusion = |opacity| component(C::MeshAo, MaskOp::Max, opacity);
        // Surfaces facing up: world +Y on a model, the top of the texture on a plane.
        let facing_up = |threshold: f32, softness: f32| {
            if model {
                C::MeshNormalDirection {
                    direction: [0.0, 1.0, 0.0],
                    threshold,
                    softness,
                }
            } else {
                C::NormalDirection {
                    angle: 90.0,
                    tilt: 4.0,
                    softness: softness.min(1.0),
                }
            }
        };
        let mut items: Vec<(u64, MaskItemKind)> = match self {
            Self::EdgeWear => vec![
                (1, component(edges, MaskOp::Normal, 1.0)),
                (2, normalize()),
                // A model's bevels are wide and evenly curved: keep their
                // sharpest part and break it up harder.
                (
                    3,
                    modifier(if model {
                        MaskModifier::Levels {
                            low: 0.2,
                            high: 0.75,
                        }
                    } else {
                        MaskModifier::Levels {
                            low: 0.08,
                            high: 0.5,
                        }
                    }),
                ),
                (
                    4,
                    component(
                        noise(NoiseKind::Perlin, 0.06, 4, 173),
                        MaskOp::Multiply,
                        if model { 0.7 } else { 0.55 },
                    ),
                ),
                (
                    5,
                    modifier(MaskModifier::Distort {
                        strength: 0.004,
                        scale: world.periods(0.12),
                        seed: 31,
                        kind: NoiseKind::Perlin,
                    }),
                ),
            ],
            Self::DirtInCavities => vec![
                (1, component(occlusion(0.54), MaskOp::Normal, 1.0)),
                (2, component(cavities(0.5), MaskOp::Max, 0.7)),
                (3, normalize()),
                (
                    4,
                    component(
                        noise(NoiseKind::Perlin, 0.3, 4, 212),
                        MaskOp::Multiply,
                        0.45,
                    ),
                ),
                (
                    5,
                    component(noise(NoiseKind::Value, 0.04, 3, 77), MaskOp::Multiply, 0.2),
                ),
            ],
            Self::DustOnTop => vec![
                (
                    1,
                    if model {
                        component(facing_up(0.35, 0.45), MaskOp::Normal, 1.0)
                    } else {
                        component(C::Height, MaskOp::Normal, 1.0)
                    },
                ),
                (2, normalize()),
                (
                    3,
                    if model {
                        component(C::Height, MaskOp::Multiply, 0.35)
                    } else {
                        component(facing_up(0.0, 0.9), MaskOp::Add, 0.25)
                    },
                ),
                (
                    4,
                    component(noise(NoiseKind::Value, 0.025, 4, 9), MaskOp::Multiply, 0.7),
                ),
                (
                    5,
                    component(
                        noise(NoiseKind::Perlin, 0.45, 3, 58),
                        MaskOp::Multiply,
                        0.55,
                    ),
                ),
            ],
            Self::RustPatches => vec![
                (
                    1,
                    // On a model the patches run across UV seams (world-space noise).
                    if model {
                        component(
                            C::MeshNoise {
                                scale: 5,
                                octaves: 5,
                                seed: 404,
                            },
                            MaskOp::Normal,
                            1.0,
                        )
                    } else {
                        component(noise(NoiseKind::Perlin, 0.28, 5, 404), MaskOp::Normal, 1.0)
                    },
                ),
                (
                    2,
                    modifier(MaskModifier::Distort {
                        strength: 0.03,
                        scale: world.periods(0.2),
                        seed: 5,
                        kind: NoiseKind::Perlin,
                    }),
                ),
                (3, normalize()),
                (4, component(edges, MaskOp::Add, 0.35)),
                (5, component(occlusion(0.4), MaskOp::Add, 0.2)),
                (
                    6,
                    component(noise(NoiseKind::Value, 0.03, 3, 66), MaskOp::Multiply, 0.3),
                ),
            ],
            Self::Leaks => {
                // Own formula: value noise stretched along V into long drips,
                // bent by a little distortion, fading downwards from the top
                // (position gradient) and seeded at edges.
                let fade = if model {
                    C::MeshPositionGradient {
                        axis: PositionAxis::Y,
                        offset: 0.35,
                        softness: 0.6,
                    }
                } else {
                    C::PositionGradient {
                        angle: 90.0,
                        offset: -0.2,
                        softness: 1.0,
                        mirror: true,
                    }
                };
                vec![
                    (
                        1,
                        component(noise(NoiseKind::Value, 0.05, 4, 821), MaskOp::Normal, 1.0),
                    ),
                    (
                        2,
                        modifier(MaskModifier::Projection {
                            scale: [1.0, 0.125],
                            offset: [0.0, 0.0],
                            rotation: 0.0,
                        }),
                    ),
                    (
                        3,
                        modifier(MaskModifier::Distort {
                            strength: 0.012,
                            scale: world.periods(0.25),
                            seed: 17,
                            kind: NoiseKind::Perlin,
                        }),
                    ),
                    (4, component(fade, MaskOp::Multiply, 0.6)),
                    (5, component(edges, MaskOp::Max, 0.3)),
                    (
                        6,
                        component(noise(NoiseKind::Perlin, 0.6, 3, 310), MaskOp::Multiply, 0.4),
                    ),
                    (7, normalize()),
                ]
            }
            Self::WetPuddles => vec![
                (1, component(C::Height, MaskOp::Normal, 1.0)),
                (2, normalize()),
                (3, modifier(MaskModifier::Invert)),
                (
                    4,
                    component(
                        noise(NoiseKind::Perlin, 0.9, 3, 1207),
                        MaskOp::Multiply,
                        0.75,
                    ),
                ),
                (5, modifier(MaskModifier::Blur { radius_px: 6.0 })),
                (6, normalize()),
            ],
            Self::MossInCrevices => vec![
                (1, component(occlusion(0.45), MaskOp::Normal, 1.0)),
                (2, component(cavities(0.4), MaskOp::Max, 0.6)),
                (3, normalize()),
                (4, component(facing_up(0.1, 0.6), MaskOp::Add, 0.2)),
                (
                    5,
                    component(
                        noise(NoiseKind::Perlin, 0.18, 5, 913),
                        MaskOp::Multiply,
                        0.6,
                    ),
                ),
                (
                    6,
                    component(noise(NoiseKind::Value, 0.02, 3, 4), MaskOp::Multiply, 0.25),
                ),
            ],
            Self::SnowOnTop => vec![
                (
                    1,
                    if model {
                        component(facing_up(0.25, 0.3), MaskOp::Normal, 1.0)
                    } else {
                        component(C::Height, MaskOp::Normal, 1.0)
                    },
                ),
                (2, normalize()),
                (
                    3,
                    if model {
                        component(C::Height, MaskOp::Add, 0.2)
                    } else {
                        component(facing_up(0.0, 1.0), MaskOp::Add, 0.45)
                    },
                ),
                (
                    4,
                    component(noise(NoiseKind::Perlin, 0.35, 4, 61), MaskOp::Subtract, 0.2),
                ),
            ],
        };
        if self == Self::DustOnTop {
            // Dust is thin: its breakup decides the coverage on a model's
            // flat top as much as on a photo's relief.
            items.push((6, normalize()));
        }
        if model && matches!(self, Self::DirtInCavities | Self::MossInCrevices) {
            // Before the normalize, so the baked corners join the grooves.
            items.insert(2, (9, baked_occlusion(0.6)));
        }
        items.push((COVERAGE, modifier(self.levels(record))));
        items
            .into_iter()
            .map(|(id, kind)| MaskItem::new(id, kind))
            .collect()
    }
}

fn component(source: MaskComponent, op: MaskOp, opacity: f32) -> MaskItemKind {
    MaskItemKind::Component {
        source,
        op,
        opacity,
    }
}

fn modifier(modifier: MaskModifier) -> MaskItemKind {
    MaskItemKind::Modifier(modifier)
}

/// The private nodes an item's component owns, with placeholder IDs.
pub(super) fn derived_nodes(kind: &MaskItemKind, next: &mut u64) -> Vec<PrivateNode> {
    let mut node = |params| {
        *next += 1;
        PrivateNode {
            id: NodeId(*next),
            params,
        }
    };
    match kind {
        MaskItemKind::Component {
            source: MaskComponent::Curvature { .. },
            ..
        } => {
            let curvature = node(crate::material::curvature());
            let normal = node(crate::material::normal_from_height(true));
            vec![curvature, normal]
        }
        MaskItemKind::Component {
            source: MaskComponent::AmbientOcclusion { .. },
            ..
        } => vec![node(crate::material::horizon_ao())],
        MaskItemKind::Component {
            source: MaskComponent::NormalDirection { .. },
            ..
        } => vec![node(crate::material::normal_from_height(false))],
        _ => Vec::new(),
    }
}

/// The integer period of a noise, pattern or distortion item.
fn period_mut(kind: &mut MaskItemKind) -> Option<&mut u32> {
    match kind {
        MaskItemKind::Component {
            source: MaskComponent::Noise { scale, .. } | MaskComponent::Pattern { scale, .. },
            ..
        }
        | MaskItemKind::Modifier(MaskModifier::Distort { scale, .. }) => Some(scale),
        _ => None,
    }
}

impl MaskStack {
    /// The stack with new generator controls. Only the items the preset owns
    /// change: the coverage Levels, and the periods of the preset's noise
    /// items, taken exactly from a fresh build at this stack's world scale.
    /// Everything else the user added or edited is kept.
    pub fn with_generator(&self, record: GeneratorRecord, model: bool) -> Option<MaskStack> {
        let world = self.world?;
        self.generator?;
        let fresh = record.preset.build(record, world, model);
        let mut next = self.clone();
        next.generator = Some(record);
        for item in &mut next.items {
            let Some(source) = fresh.items.iter().find(|f| f.id == item.id) else {
                continue;
            };
            let mut fresh_kind = source.kind.clone();
            if item.id == COVERAGE
                && matches!(
                    item.kind,
                    MaskItemKind::Modifier(MaskModifier::Levels { .. })
                )
            {
                item.kind = fresh_kind;
            } else if let (Some(period), Some(fresh)) =
                (period_mut(&mut item.kind), period_mut(&mut fresh_kind))
            {
                *period = *fresh;
            }
        }
        Some(next)
    }

    /// The stack recalibrated to a new tile size and scale. Every period is
    /// multiplied by the change in periods per tile; a generator's own items
    /// then take their exact values. A UV-relative stack is unchanged.
    pub fn recalibrated(&self, tile_metres: f32, scale: f32, model: bool) -> MaskStack {
        let mut next = self.clone();
        let Some(old) = self.world else {
            return next;
        };
        let world = WorldScale { tile_metres, scale };
        if old == world || world.validate().is_err() {
            return next;
        }
        let ratio = (tile_metres / old.tile_metres) * (old.scale / scale);
        for item in &mut next.items {
            if let Some(period) = period_mut(&mut item.kind) {
                *period = (*period as f32 * ratio).round().clamp(1.0, 64.0) as u32;
            }
        }
        next.world = Some(world);
        if let Some(record) = next.generator
            && let Some(exact) = next.with_generator(record, model)
        {
            next = exact;
        }
        next
    }

    /// Append another stack's items below this one's, renumbering their IDs
    /// after this stack's largest. The first appended component multiplies
    /// what is already there unless this stack has no component yet. The
    /// result is a plain stack: it keeps this stack's world scale, and keeps a
    /// generator record only when this stack had none of its own items.
    pub fn appended(&self, other: &MaskStack) -> MaskStack {
        let mut next = self.clone();
        let base = self.items.iter().map(|i| i.id).max().unwrap_or(0);
        let has_component = self
            .items
            .iter()
            .any(|i| matches!(i.kind, MaskItemKind::Component { .. }));
        let mut first = true;
        for item in &other.items {
            let mut item = item.clone();
            item.id += base;
            if first
                && has_component
                && let MaskItemKind::Component { op, .. } = &mut item.kind
            {
                *op = MaskOp::Multiply;
                first = false;
            } else if matches!(item.kind, MaskItemKind::Component { .. }) {
                first = false;
            }
            next.items.push(item);
        }
        if self.items.is_empty() {
            next.world = other.world;
            next.generator = other.generator;
        } else {
            next.generator = None;
            next.world = self.world.or(other.world);
        }
        next
    }
}

impl Layer {
    /// Recalibrate every world-scale mask in this subtree to a destination
    /// tile size, keeping each layer's own scale override.
    pub fn calibrate_world_scale(&mut self, tile_metres: f32, model: bool) {
        if let Some(mask) = &mut self.mask
            && let Some(world) = mask.world
        {
            *mask = mask.recalibrated(tile_metres, world.scale, model);
        }
        if let LayerKind::Group { children } = &mut self.kind {
            for child in children {
                child.calibrate_world_scale(tile_metres, model);
            }
        }
    }

    /// Record that this subtree's UV-relative masks were authored for
    /// `tile_metres`, so they can be calibrated to another surface. Used for
    /// the asset-free built-in smart materials, authored on the 2 m plane.
    pub fn assume_world_scale(&mut self, tile_metres: f32) {
        if let Some(mask) = &mut self.mask
            && mask.world.is_none()
        {
            mask.world = Some(WorldScale::new(tile_metres));
        }
        if let LayerKind::Group { children } = &mut self.kind {
            for child in children {
                child.assume_world_scale(tile_metres);
            }
        }
    }
}

/// World size of one UV tile on a mesh, in metres, from its texel density:
/// the square root of the ratio of surface area to UV area, so a tile covers
/// the same area on the mesh as the mesh's UV layout gives it. `None` for a
/// mesh without usable UVs. Positions are taken as metres.
pub fn uv_tile_metres(mesh: &crate::MeshData) -> Option<f32> {
    let mut surface = 0.0f64;
    let mut uv = 0.0f64;
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| &mesh.vertices[i as usize]);
        let p = [a, b, c].map(|v| v.position.map(f64::from));
        let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
        let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
        let cross = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        surface += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
        let t = [a, b, c].map(|v| v.uv.map(f64::from));
        uv += 0.5
            * ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1])
                - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1]))
                .abs();
    }
    let metres = (surface / uv).sqrt() as f32;
    (uv > 1e-9 && metres.is_finite() && metres > 0.0).then(|| metres.clamp(0.01, 1000.0))
}
