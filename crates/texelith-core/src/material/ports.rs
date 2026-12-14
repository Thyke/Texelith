//! Node ports and the edges, output references and mask inputs that connect them.

use crate::{MapKind, NodeId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputPort {
    LayerChannel(OutputPort),
    DecalImage,
    Color,
    Height,
    Normal,
    Mask,
    Roughness,
    Metallic,
    /// The stack's detail normal channel (F-6), read from a source port
    /// `Normal`. A layer passes it up the stack; the base's `NormalFromHeight`
    /// combines the height-derived normal with it. Distinct from `Normal`, which
    /// is the normal a node derives from, so the two meanings never mix.
    DetailNormal,
    /// The stack's AO channel (F-6), read from a source port `Ao`. A layer
    /// passes it up the stack; the base's `HorizonAo` multiplies by it.
    DetailAo,
    /// The generated field in a binary mask operation.
    MaskField,
    Clip,
    ChildCoverage(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputPort {
    Albedo,
    Height,
    Normal,
    Ao,
    Curvature,
    Edge,
    Cavity,
    Roughness,
    Metallic,
    Mask,
    /// Per-pixel layer coverage after opacity, mask and clipping. Paint uses
    /// the maximum accumulated channel alpha. Groups use maximum child coverage.
    BlendMask,
}

impl OutputPort {
    pub const fn map_kind(self) -> MapKind {
        match self {
            Self::Albedo => MapKind::Albedo,
            Self::Height => MapKind::Height,
            Self::Normal => MapKind::Normal,
            Self::Ao => MapKind::Ao,
            Self::Curvature => MapKind::Curvature,
            Self::Edge => MapKind::Edge,
            Self::Cavity => MapKind::Cavity,
            Self::Roughness => MapKind::Roughness,
            Self::Metallic => MapKind::Metallic,
            Self::Mask | Self::BlendMask => MapKind::Mask,
        }
    }

    pub const fn input_port(self) -> Option<InputPort> {
        match self {
            Self::Albedo => Some(InputPort::Color),
            Self::Height => Some(InputPort::Height),
            Self::Normal => Some(InputPort::Normal),
            Self::Mask => Some(InputPort::Mask),
            Self::Roughness => Some(InputPort::Roughness),
            Self::Metallic => Some(InputPort::Metallic),
            _ => None,
        }
    }

    /// The input on which a layer reads this stack channel from below, for the
    /// six stack channels: the four named channels read on their semantic
    /// input, the detail normal and AO channels on `DetailNormal`/`DetailAo`.
    pub const fn stack_input(self) -> Option<InputPort> {
        match self {
            Self::Normal => Some(InputPort::DetailNormal),
            Self::Ao => Some(InputPort::DetailAo),
            Self::Albedo | Self::Height | Self::Roughness | Self::Metallic => self.input_port(),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputRef {
    pub node: NodeId,
    pub port: OutputPort,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputEdge {
    pub port: InputPort,
    pub source: OutputRef,
}

/// Resolved optional mask semantics; absence is a defined constant, not a lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskInput {
    ConstantOne,
    Output(OutputRef),
}

/// Named outputs are untrusted in a DTO and validated on conversion to `Graph`.
pub type MaterialOutputs = BTreeMap<MapKind, OutputRef>;
