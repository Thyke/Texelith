//! Pack & optimize IO: find texture sets on disk, decode and pack their maps,
//! encode outputs and publish each set as one transaction.
mod decode;
mod process;
mod publish;
mod sets;

pub use decode::{PackImage, decode_pack_image};
pub use process::{
    PackedImage, PlaneKinds, SourceCache, coverage_mask, dilate, pack_output, resize_plane, to_u8,
};
pub use publish::*;
pub use sets::*;
