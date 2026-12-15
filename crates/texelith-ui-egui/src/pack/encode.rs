//! Turn a packed output into file bytes and preview pixels. Block formats use
//! the BC4/BC5 codec of `texelith-gpu`; containers come from `texelith-io`.
use texelith_core::pack::{PackFormat, PackOutput};
use texelith_gpu::bc5::{decode_bc4_image, decode_bc5_image, encode_bc4_image, encode_bc5_image};
use texelith_io::{
    IoError,
    pack::{PackedImage, PlaneKinds, encode_blocks, encode_uncompressed},
};

fn is_bc4(format: PackFormat) -> bool {
    matches!(format, PackFormat::DdsBc4 | PackFormat::Ktx2Bc4)
}

fn rg(level: &PackedImage) -> Vec<u8> {
    let (r, g) = (level.plane_u8(0), level.plane_u8(1));
    r.into_iter().zip(g).flat_map(|(r, g)| [r, g]).collect()
}

/// Encoded blocks of one level of a BC4 (one plane) or BC5 (two planes) output.
fn blocks(format: PackFormat, level: &PackedImage) -> Vec<u8> {
    if is_bc4(format) {
        encode_bc4_image(level.width, level.height, &level.plane_u8(0))
    } else {
        encode_bc5_image(level.width, level.height, &rg(level))
    }
}

/// The complete file for `output`, with its mip chain when the format has one.
pub(crate) fn encode_output(output: &PackOutput, image: PackedImage) -> Result<Vec<u8>, IoError> {
    let kinds = PlaneKinds::of(output);
    let (width, height) = (image.width, image.height);
    let levels = if output.mips && output.format.has_mips() {
        image.mip_chain(&kinds)
    } else {
        vec![image]
    };
    if output.format.is_block_compressed() {
        let encoded: Vec<Vec<u8>> = levels
            .iter()
            .map(|level| blocks(output.format, level))
            .collect();
        encode_blocks(output.format, width, height, &encoded)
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
pub(crate) fn compressed_rgba(output: &PackOutput, image: &PackedImage) -> Option<Vec<u8>> {
    if !output.format.is_block_compressed() {
        return None;
    }
    let (w, h) = (image.width, image.height);
    let encoded = blocks(output.format, image);
    let decoded = if is_bc4(output.format) {
        PackedImage {
            width: w,
            height: h,
            planes: vec![
                decode_bc4_image(w, h, &encoded)
                    .into_iter()
                    .map(|v| u16::from(v) * 257)
                    .collect(),
            ],
        }
    } else {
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
    };
    Some(display_rgba(&decoded, output.normal))
}
