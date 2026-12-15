//! Schema-2 material DTOs. Only validated graphs expose these values as live state.

use serde::{Deserialize, Serialize};

mod accessors;
mod blend;
mod builder;
mod defaults;
mod dto;
mod mask;
mod node;
mod params;
mod ports;
mod seamless;
mod validate;
mod white_balance;

pub use blend::*;
pub use builder::*;
pub(crate) use defaults::*;
pub use dto::*;
pub use mask::*;
pub use node::*;
pub use params::*;
pub use ports::*;
pub use seamless::*;
use validate::*;
pub use white_balance::*;

pub const MATERIAL_GRAPH_SCHEMA_VERSION: u32 = 2;
/// Compiled nodes, including every layer's private nodes.
pub const MAX_MATERIAL_NODES: usize = 1024;
pub const MAX_PYRAMID_BANDS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boundary {
    Clamp,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalConvention {
    OpenGl,
    DirectX,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NormalFilter {
    Central,
    Sobel,
    Scharr,
}
