//! Pack & optimize IO: find texture sets on disk, decode and pack their maps,
//! encode outputs and publish each set as one transaction.
mod compression;
mod decode;
mod process;
mod publish;
mod sets;

pub use compression::{decode_rgba_blocks, encode_rgba_blocks};
pub use decode::{PackImage, decode_pack_image};
pub(crate) use decode::{decode_exr, decode_tiff, exr_scalar_names};
pub use process::{
    PackedImage, PlaneKinds, SourceCache, coverage_mask, dilate, pack_output, resize_plane, to_u8,
};
pub use publish::*;
pub use sets::*;
