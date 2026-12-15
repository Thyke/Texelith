//! Explicit layer document compiled into the material graph.
//!
//! The user edits a simple stack; the engine keeps that stack as an explicit
//! [`LayerDoc`] instead of recovering it from graph shapes. A [`MaterialDocument`]
//! pairs the doc with its base material: the material graph with every layer
//! and layer-owned node removed, whose named outputs are the channels entering
//! the bottom layer. [`compile`] generates the one evaluation graph that preview,
//! caches, export and history replay consume (K1), with exactly the node kinds,
//! edges and parameter values the stack has always produced, so cache keys are
//! unchanged (K8). [`decompile`] is its inverse. It opens schema-1 projects and
//! validates untrusted graph DTOs: a material graph with layers is valid exactly
//! when it is the compilation of a valid document.
//!
//! # Node IDs
//!
//! Each layer, linked image, generator and mask output has a persistent node ID.
//! Mask items also have IDs local to their stack for commands and gestures.
//! Intermediate evaluation stages receive temporary IDs. The last stage always
//! takes the mask's persistent output ID, including when the compiler fuses it.
//!
//! # Coverage and clipping
//!
//! Coverage is the per-pixel weight a layer applied. Material layers use the
//! height blend weight and decals use their sampled alpha. Paint uses the
//! maximum accumulated alpha actually applied to any channel at the pixel.
//! Two half-alpha strokes on different channels therefore cover half a pixel.
//! A group uses the maximum coverage of its children. Opacity, mask and
//! clipping each multiply the weight once. A hidden layer has zero coverage.
//! Consecutive clipped siblings share the nearest unclipped sibling below.
//!
//! Each group adds one multi-output node, with one mix pass per requested
//! channel. For example, the 10-node photo base with 10 paint layers and three
//! nested, unmasked groups compiles to 23 nodes. Clip edges add no nodes.

mod compile;
mod decompile;
mod edit;
mod smart;
pub use smart::SmartMaterial;
mod trim;
pub use trim::*;
mod surface;
pub use surface::{
    LiquidSurface, NoiseSurface, SolidValues, SurfaceBinding, SurfaceMaps, SurfaceProvenance,
    SurfaceSource,
};

pub use compile::compile;
pub(crate) use compile::node_limit;
pub(crate) use compile::{
    compile_for_evaluation, compile_with_model, mask_document_for_mesh, model_map_key,
    restrict_projected_strokes,
};
pub use decompile::decompile;
pub(crate) use edit::*;

mod blend;
pub use blend::*;
mod layer;
pub use layer::*;
mod layer_doc;
pub use layer_doc::*;
mod mask;
pub use mask::*;
mod generator;
mod mask_stack;
pub use generator::{
    GeneratorPreset, GeneratorRecord, PLANE_TILE_METRES, WorldScale, uv_tile_metres,
};
mod adjust;
pub use adjust::*;
mod material_doc;
pub use material_doc::*;

use crate::{CoreError, Graph, SourceDescriptor};
use serde::{Deserialize, Serialize};

mod model;
pub use model::{
    MeshAssetRef, MeshBakeSettings, MeshMapImage, MeshMapKey, MeshMapOrigin, MeshMapSet,
    ModelBinding, ModelGeometry, PositionAxis, Projection,
};
