//! GPU memory estimate for packed outputs.
//!
//! For a W×H texture with L levels:
//!
//! ```text
//! bytes = Σ_{l=0}^{L-1} size(max(1, W >> l), max(1, H >> l))
//! L     = floor(log2(max(W, H))) + 1   with mipmaps, else 1
//! size(w, h) = w · h · bytes_per_pixel                   (uncompressed)
//!            = ceil(w / edge) · ceil(h / edge) · bytes_per_block
//! ```
//!
//! Uncompressed formats are counted as the GPU stores them: three channels pad
//! to four (GPUs have no 24-bit formats), 16-bit files keep 16 bits per channel
//! and EXR keeps 32-bit floats. PNG, TGA, TIFF and EXR files carry no mips, but
//! engines build them on import, so their mip toggle only changes the estimate.
use super::{PackFormat, PackOutput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuLayout {
    Uncompressed { bytes_per_pixel: u32 },
    Block { edge: u32, bytes_per_block: u32 },
}

impl GpuLayout {
    pub fn of(format: PackFormat, channels: usize) -> Self {
        if let Some(block) = format.block_format() {
            let (edge, bytes_per_block) = block.layout();
            return Self::Block {
                edge,
                bytes_per_block,
            };
        }
        let padded = match channels {
            0 | 1 => 1,
            2 => 2,
            _ => 4,
        };
        match format {
            PackFormat::DdsRgba8 => Self::Uncompressed { bytes_per_pixel: 4 },
            PackFormat::Png16 | PackFormat::Tiff16 => Self::Uncompressed {
                bytes_per_pixel: 2 * padded,
            },
            PackFormat::Exr32 => Self::Uncompressed {
                bytes_per_pixel: 4 * padded,
            },
            PackFormat::Png8 | PackFormat::Tga8 | PackFormat::Tiff8 | PackFormat::Ktx2 => {
                Self::Uncompressed {
                    bytes_per_pixel: padded,
                }
            }
            _ => unreachable!("block formats were handled above"),
        }
    }

    pub fn level_bytes(self, width: u32, height: u32) -> u64 {
        match self {
            Self::Uncompressed { bytes_per_pixel } => {
                u64::from(width) * u64::from(height) * u64::from(bytes_per_pixel)
            }
            Self::Block {
                edge,
                bytes_per_block,
            } => {
                u64::from(width.div_ceil(edge))
                    * u64::from(height.div_ceil(edge))
                    * u64::from(bytes_per_block)
            }
        }
    }
}

/// Number of levels in a full chain down to 1×1.
pub fn mip_count([width, height]: [u32; 2]) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

/// Level extents with floor halving, as DDS and KTX2 store them.
pub fn mip_extents(extent: [u32; 2], mips: bool) -> Vec<[u32; 2]> {
    let count = if mips { mip_count(extent) } else { 1 };
    (0..count)
        .map(|level| extent.map(|d| (d >> level).max(1)))
        .collect()
}

pub fn texture_bytes(layout: GpuLayout, extent: [u32; 2], mips: bool) -> u64 {
    mip_extents(extent, mips)
        .into_iter()
        .map(|[w, h]| layout.level_bytes(w, h))
        .sum()
}

/// Estimated GPU memory for one output at `extent`.
pub fn output_vram(output: &PackOutput, extent: [u32; 2]) -> u64 {
    texture_bytes(
        GpuLayout::of(output.format, output.channels.len()),
        extent,
        output.mips,
    )
}
