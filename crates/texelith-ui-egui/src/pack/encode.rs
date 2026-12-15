//! Turn a packed output into file bytes and preview pixels.
use texelith_core::pack::{BlockFormat, PackOutput, PackQuality};
use texelith_gpu::bc5::{decode_bc4_image, decode_bc5_image, encode_bc4_image, encode_bc5_image};
use texelith_io::{
    IoError,
    pack::{
        PackedImage, PlaneKinds, decode_rgba_blocks, encode_blocks_with_transfer,
        encode_rgba_blocks, encode_uncompressed,
    },
};

fn rg(level: &PackedImage) -> Vec<u8> {
    let (r, g) = (level.plane_u8(0), level.plane_u8(1));
    r.into_iter().zip(g).flat_map(|(r, g)| [r, g]).collect()
}

/// Encode one level using the same settings for both export and preview.
fn blocks(
    output: &PackOutput,
    quality: PackQuality,
    level: &PackedImage,
) -> Result<Vec<u8>, IoError> {
    let (w, h) = (level.width, level.height);
    match output.format.block_format() {
        Some(BlockFormat::Bc4) => Ok(encode_bc4_image(w, h, &level.plane_u8(0))),
        Some(BlockFormat::Bc5) => Ok(encode_bc5_image(w, h, &rg(level))),
        _ => encode_rgba_blocks(
            output.format,
            output.writes_srgb(),
            quality,
            w,
            h,
            &level.rgba8(),
        ),
    }
}

/// The complete file for `output`, with its mip chain when the format has one.
pub(crate) fn encode_output(
    output: &PackOutput,
    quality: PackQuality,
    image: PackedImage,
) -> Result<Vec<u8>, IoError> {
    let kinds = PlaneKinds::of(output);
    let (width, height) = (image.width, image.height);
    let levels = if output.mips && output.format.has_mips() {
        image.mip_chain(&kinds)
    } else {
        vec![image]
    };
    if output.format.is_block_compressed() {
        let encoded = levels
            .iter()
            .map(|level| blocks(output, quality, level))
            .collect::<Result<Vec<_>, _>>()?;
        encode_blocks_with_transfer(output.format, output.writes_srgb(), width, height, &encoded)
    } else {
        // Data maps are always linear, whatever the sRGB box says.
        encode_uncompressed(output.format, output.writes_srgb(), &levels)
    }
}

/// RGBA8 for display. Two-channel normals get their Z rebuilt so they read
/// as normal maps; single channels show as grey.
pub(crate) fn display_rgba(image: &PackedImage, normal: bool) -> Vec<u8> {
    let mut rgba = image.rgba8();
    if normal && image.channels() == 2 {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let x = f32::from(pixel[0]) / 127.5 - 1.;
            let y = f32::from(pixel[1]) / 127.5 - 1.;
            let z = (1. - x * x - y * y).max(0.).sqrt();
            pixel[2] = ((z * 0.5 + 0.5) * 255.).round() as u8;
        }
    }
    rgba
}

/// The output after block compression and decoding, as RGBA8 for display.
pub(crate) fn compressed_rgba(
    output: &PackOutput,
    quality: PackQuality,
    image: &PackedImage,
) -> Result<Option<Vec<u8>>, IoError> {
    let Some(format) = output.format.block_format() else {
        return Ok(None);
    };
    let (w, h) = (image.width, image.height);
    let encoded = blocks(output, quality, image)?;
    let decoded = match format {
        BlockFormat::Bc4 => PackedImage {
            width: w,
            height: h,
            planes: vec![
                decode_bc4_image(w, h, &encoded)
                    .into_iter()
                    .map(|v| u16::from(v) * 257)
                    .collect(),
            ],
        },
        BlockFormat::Bc5 => {
            let pairs = decode_bc5_image(w, h, &encoded);
            let plane = |c: usize| {
                pairs
                    .iter()
                    .skip(c)
                    .step_by(2)
                    .map(|&v| u16::from(v) * 257)
                    .collect()
            };
            PackedImage {
                width: w,
                height: h,
                planes: vec![plane(0), plane(1)],
            }
        }
        _ => {
            return decode_rgba_blocks(output.format, output.writes_srgb(), w, h, encoded)
                .map(Some);
        }
    };
    Ok(Some(display_rgba(&decoded, output.normal)))
}
