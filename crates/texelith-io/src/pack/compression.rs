//! CPU colour encoders and the decoders used by Pack's compressed preview.
use super::encode_blocks_with_transfer;
use crate::IoError;
use rustbcx::bc7e::{Bc7e, CompressBlockParams};
use rusty_dds::{
    Dds, DecodeContent, EncodeLayout, EncodeQuality,
    astc::{self, AstcEncodeOptions, AstcFootprint, AstcPreset, AstcProfile, Ktx2View},
};
use std::sync::LazyLock;
use texelith_core::pack::{BlockFormat, PACK_MAX_AXIS, PackFormat, PackQuality};

fn bc_content(format: BlockFormat) -> Option<DecodeContent> {
    match format {
        BlockFormat::Bc1 => Some(DecodeContent::Bc1),
        BlockFormat::Bc3 => Some(DecodeContent::Bc3),
        BlockFormat::Bc7 => Some(DecodeContent::Bc7),
        _ => None,
    }
}

fn astc_footprint(format: BlockFormat) -> Option<AstcFootprint> {
    match format {
        BlockFormat::Astc4x4 => Some(AstcFootprint::B4X4),
        BlockFormat::Astc6x6 => Some(AstcFootprint::B6X6),
        BlockFormat::Astc8x8 => Some(AstcFootprint::B8X8),
        _ => None,
    }
}

fn codec_error(error: rusty_dds::Error) -> IoError {
    IoError::Io(std::io::Error::other(error.to_string()))
}

fn encode_bc7(width: usize, height: usize, pixels: &[[u8; 4]], quality: PackQuality) -> Vec<u8> {
    static ENCODER: LazyLock<Bc7e> = LazyLock::new(Bc7e::new);
    // Uniform channel weights preserve packed material data, including alpha.
    let settings = match quality {
        PackQuality::Fast => CompressBlockParams::fast(false),
        PackQuality::Normal => CompressBlockParams::basic(false),
        PackQuality::Best => CompressBlockParams::slowest(false),
    };
    let row_bytes = width.div_ceil(4) * 16;
    let rows = height.div_ceil(4);
    let mut out = vec![0; rows * row_bytes];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rows_per_strip = rows.div_ceil(threads).max(4);
    std::thread::scope(|scope| {
        for (strip, dst) in out.chunks_mut(row_bytes * rows_per_strip).enumerate() {
            let settings = &settings;
            scope.spawn(move || {
                for (row, dst) in dst.chunks_exact_mut(row_bytes).enumerate() {
                    let by = strip * rows_per_strip + row;
                    for (bx, block) in dst.as_chunks_mut::<16>().0.iter_mut().enumerate() {
                        let pixels = std::array::from_fn(|i| {
                            let x = (bx * 4 + i % 4).min(width - 1);
                            let y = (by * 4 + i / 4).min(height - 1);
                            pixels[y * width + x]
                        });
                        ENCODER.compress_block(block, &pixels, settings);
                    }
                }
            });
        }
    });
    out
}

/// Encode one level of BC1, BC3, BC7 or ASTC from RGBA8. BC1 requires opaque input.
pub fn encode_rgba_blocks(
    format: PackFormat,
    srgb: bool,
    quality: PackQuality,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, IoError> {
    let block = format.block_format().ok_or(IoError::UnsupportedFormat)?;
    if crate::bounded_pixels(width, height, 4, PACK_MAX_AXIS)? != rgba.len() {
        return Err(IoError::InvalidPixels);
    }
    let pixels = rgba.as_chunks::<4>().0;
    if block == BlockFormat::Bc7 {
        return Ok(encode_bc7(width as usize, height as usize, pixels, quality));
    }
    if let Some(content) = bc_content(block) {
        if block == BlockFormat::Bc1 && pixels.iter().any(|pixel| pixel[3] != 255) {
            return Err(IoError::InvalidPixels);
        }
        let effort = match quality {
            PackQuality::Fast => EncodeQuality::Fast,
            PackQuality::Normal | PackQuality::Best => EncodeQuality::Quality,
        };
        let layout = EncodeLayout::flat_2d(content, width, height).with_quality(effort);
        let dds = Dds::encode_from_rgba8(rgba, layout).map_err(codec_error)?;
        return Ok(dds.get_data(0).map_err(codec_error)?.to_vec());
    }
    let footprint = astc_footprint(block).ok_or(IoError::UnsupportedFormat)?;
    let profile = if srgb {
        AstcProfile::LdrSrgb
    } else {
        AstcProfile::Ldr
    };
    let preset = match quality {
        PackQuality::Fast => AstcPreset::Fast,
        PackQuality::Normal => AstcPreset::Medium,
        PackQuality::Best => AstcPreset::Thorough,
    };
    let options = AstcEncodeOptions::new(footprint, profile)
        .with_preset(preset)
        .with_decode_unorm8(true);
    astc::encode_rgba8(rgba, width, height, &options).map_err(codec_error)
}

/// Decode one block-compressed colour level to RGBA8 for preview.
pub fn decode_rgba_blocks(
    format: PackFormat,
    srgb: bool,
    width: u32,
    height: u32,
    data: Vec<u8>,
) -> Result<Vec<u8>, IoError> {
    crate::bounded_pixels(width, height, 4, PACK_MAX_AXIS)?;
    let block = format.block_format().ok_or(IoError::UnsupportedFormat)?;
    if let Some(content) = bc_content(block) {
        return rusty_dds::reference::reference_rgba8(content, &data, width, height, 1)
            .map_err(codec_error);
    }
    if astc_footprint(block).is_none() {
        return Err(IoError::UnsupportedFormat);
    }
    let file = encode_blocks_with_transfer(format, srgb, width, height, &[data])?;
    let ktx = Ktx2View::parse(&file).map_err(codec_error)?;
    let surface = ktx.astc_surface(0, 0, 0).map_err(codec_error)?;
    Ok(surface
        .decode_rgba8(surface.default_profile())
        .map_err(codec_error)?
        .pixels)
}
