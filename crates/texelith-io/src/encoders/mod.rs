use crate::IoError;
use exr::prelude::{
    Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage,
};
use image::ImageEncoder;
use std::io::Cursor;

mod containers;
pub use containers::*;

/// Encoders accept 8K, the Pack module's largest output; material exports are
/// bounded earlier by the core export plan.
const ENCODE_AXIS: u32 = 8192;

fn pixels(width: u32, height: u32, channels: usize) -> Result<usize, IoError> {
    crate::bounded_pixels(width, height, channels, ENCODE_AXIS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PngChannels {
    Scalar,
    Rgb,
    Rgba,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PngColorIntent {
    Linear,
    Srgb,
}

impl PngChannels {
    fn count(self) -> usize {
        match self {
            Self::Scalar => 1,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
    fn color(self, sixteen: bool) -> image::ExtendedColorType {
        use image::ExtendedColorType::*;
        match (self, sixteen) {
            (Self::Scalar, false) => L8,
            (Self::Rgb, false) => Rgb8,
            (Self::Rgba, false) => Rgba8,
            (Self::Scalar, true) => L16,
            (Self::Rgb, true) => Rgb16,
            (Self::Rgba, true) => Rgba16,
        }
    }
}

fn png(
    width: u32,
    height: u32,
    channels: PngChannels,
    intent: PngColorIntent,
    bytes: &[u8],
    sixteen: bool,
) -> Result<Vec<u8>, IoError> {
    if channels == PngChannels::Rgba && !sixteen {
        // Bound the destination independently of Vec growth. Level 1 uses one
        // zlib buffer, avoiding fdeflate's simultaneous fallback buffers.
        let filtered = bytes.len() + height as usize;
        let bound = filtered + filtered.div_ceil(1000) + 65536;
        let mut out = vec![0; bound];
        let mut writer = Cursor::new(out.as_mut_slice());
        image::codecs::png::PngEncoder::new_with_quality(
            &mut writer,
            image::codecs::png::CompressionType::Level(1),
            image::codecs::png::FilterType::Sub,
        )
        .write_image(bytes, width, height, channels.color(false))?;
        let len = writer.position() as usize;
        out.truncate(len);
        if intent == PngColorIntent::Srgb {
            out.splice(
                33..33,
                [
                    0, 0, 0, 1, b's', b'R', b'G', b'B', 0, 0xae, 0xce, 0x1c, 0xe9,
                ],
            );
        }
        return Ok(out);
    }
    let mut out = Vec::new();
    // A fixed lossless predictor avoids scoring five filters on every scanline.
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(bytes, width, height, channels.color(sixteen))?;
    if intent == PngColorIntent::Srgb {
        // PNG sRGB rendering intent 0 (perceptual); insert immediately after IHDR.
        let chunk = [
            0, 0, 0, 1, b's', b'R', b'G', b'B', 0, 0xae, 0xce, 0x1c, 0xe9,
        ];
        out.splice(33..33, chunk);
    }
    Ok(out)
}

/// Encodes interleaved integer samples without applying a transfer function.
pub fn encode_png8(
    width: u32,
    height: u32,
    channels: PngChannels,
    intent: PngColorIntent,
    values: &[u8],
) -> Result<Vec<u8>, IoError> {
    if pixels(width, height, channels.count())? != values.len() {
        return Err(IoError::InvalidPixels);
    }
    png(width, height, channels, intent, values, false)
}
/// Encodes native u16 samples; PNG serialization uses network byte order.
pub fn encode_png16(
    width: u32,
    height: u32,
    channels: PngChannels,
    intent: PngColorIntent,
    values: &[u16],
) -> Result<Vec<u8>, IoError> {
    if pixels(width, height, channels.count())? != values.len() {
        return Err(IoError::InvalidPixels);
    }
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
    png(width, height, channels, intent, &bytes, true)
}

/// Encodes finite linear displacement as one lossless float32 Y channel.
pub fn encode_exr32(width: u32, height: u32, values: &[f32]) -> Result<Vec<u8>, IoError> {
    encode_exr_float(width, height, PngChannels::Scalar, values)
}

/// Write stored samples as lossless float32 Y, RGB or RGBA.
pub fn encode_exr_float(
    width: u32,
    height: u32,
    layout: PngChannels,
    values: &[f32],
) -> Result<Vec<u8>, IoError> {
    let count = layout.count();
    if pixels(width, height, count)? != values.len() || values.iter().any(|v| !v.is_finite()) {
        return Err(IoError::InvalidPixels);
    }
    let offset = |p: Vec2<usize>| (p.y() * width as usize + p.x()) * count;
    let mut out = Cursor::new(Vec::new());
    macro_rules! write_channels {
        ($($name:literal => $component:literal),+) => {{
            let channels = SpecificChannels::build()
                $(.with_channel($name))+
                .with_pixel_fn(|p| {
                    let start = offset(p);
                    ($(values[start + $component],)+)
                });
            let layer = Layer::new(
                (width as usize, height as usize),
                LayerAttributes::default(),
                Encoding::FAST_LOSSLESS,
                channels,
            );
            Image::from_layer(layer).write().non_parallel().to_buffered(&mut out)
        }};
    }
    match layout {
        PngChannels::Scalar => write_channels!("Y" => 0),
        PngChannels::Rgb => write_channels!("R" => 0, "G" => 1, "B" => 2),
        PngChannels::Rgba => write_channels!("R" => 0, "G" => 1, "B" => 2, "A" => 3),
    }
    .map_err(codec_error)?;
    Ok(out.into_inner())
}

fn codec_error(error: impl ToString) -> IoError {
    IoError::Io(std::io::Error::other(error.to_string()))
}

/// Write 8-bit grayscale or 8-bit-per-channel RGB(A) TGA.
pub fn encode_tga8(
    width: u32,
    height: u32,
    channels: PngChannels,
    values: &[u8],
) -> Result<Vec<u8>, IoError> {
    if pixels(width, height, channels.count())? != values.len() {
        return Err(IoError::InvalidPixels);
    }
    let mut out = Vec::new();
    image::codecs::tga::TgaEncoder::new(&mut out)
        .disable_rle()
        .write_image(values, width, height, channels.color(false))?;
    Ok(out)
}

macro_rules! tiff_encoder {
    ($name:ident, $sample:ty, $gray:ident, $rgb:ident) => {
        pub fn $name(
            width: u32,
            height: u32,
            channels: PngChannels,
            values: &[$sample],
        ) -> Result<Vec<u8>, IoError> {
            use tiff::{
                encoder::{TiffEncoder, colortype::*},
                tags::ExtraSamples,
            };
            if pixels(width, height, channels.count())? != values.len() {
                return Err(IoError::InvalidPixels);
            }
            let mut out = Cursor::new(Vec::new());
            let mut encoder = TiffEncoder::new(&mut out).map_err(codec_error)?;
            match channels {
                PngChannels::Scalar => encoder.write_image::<$gray>(width, height, values),
                PngChannels::Rgb => encoder.write_image::<$rgb>(width, height, values),
                PngChannels::Rgba => {
                    let mut image = encoder
                        .new_image::<$rgb>(width, height)
                        .map_err(codec_error)?;
                    image
                        .extra_samples(&[ExtraSamples::UnassociatedAlpha])
                        .map_err(codec_error)?;
                    image.write_data(values)
                }
            }
            .map_err(codec_error)?;
            Ok(out.into_inner())
        }
    };
}

tiff_encoder!(encode_tiff8, u8, Gray8, RGB8);
tiff_encoder!(encode_tiff16, u16, Gray16, RGB16);
tiff_encoder!(encode_tiff32, f32, Gray32Float, RGB32Float);

/// Wraps preencoded BC5 blocks in a DX10 DDS texture with a contiguous mip chain.
pub fn encode_dds_bc5(width: u32, height: u32, mips: &[&[u8]]) -> Result<Vec<u8>, IoError> {
    encode_dds(width, height, DdsFormat::Bc5, mips)
}
