//! Decode source maps of any supported container to 16-bit planes.
use crate::IoError;
use std::path::Path;
use texelith_core::pack::PACK_MAX_AXIS;

/// Compressed input and decoder allocation limits for 8K sources.
const PACK_INPUT: u64 = 512 * 1024 * 1024;
const PACK_BUDGET: u64 = 2 * 1024 * 1024 * 1024;

/// Interleaved samples scaled to 0..=65535 (8-bit sources × 257). Values are
/// stored as the file holds them: no transfer function is applied.
#[derive(Clone, Debug)]
pub struct PackImage {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    pub data: Vec<u16>,
    /// A float source outside 0..1 was rescaled from its own min..max.
    pub normalized: bool,
}

impl PackImage {
    /// One component as a plane. Gray sources answer every colour component;
    /// a missing alpha is opaque.
    pub fn plane(&self, component: usize) -> Vec<u16> {
        let channels = self.channels;
        let index = match (channels, component) {
            (_, 3) if channels != 4 && channels != 2 => return vec![u16::MAX; self.pixels()],
            (1, _) | (2, 0..=2) => 0,
            (2, _) => 1,
            (3, c) => c.min(2),
            (_, c) => c.min(3),
        };
        self.data
            .iter()
            .skip(index)
            .step_by(channels)
            .copied()
            .collect()
    }

    pub fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }
}

fn codec(error: impl ToString) -> IoError {
    IoError::Io(std::io::Error::other(error.to_string()))
}

fn bounded(width: u32, height: u32) -> Result<(), IoError> {
    crate::bounded_pixels(width, height, 4, PACK_MAX_AXIS).map(|_| ())
}

/// Decode PNG, JPEG, TGA (8/16-bit), uncompressed TIFF (8/16/32-bit) or a
/// single-channel EXR (16/32-bit float).
pub fn decode_pack_image(path: &Path) -> Result<PackImage, IoError> {
    let bytes = crate::read_limited(path, PACK_INPUT)?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "exr" => decode_exr(&bytes),
        "tif" | "tiff" => decode_tiff(&bytes),
        _ => decode_raster(&bytes, image::ImageFormat::from_path(path).ok()),
    }
}

fn decode_raster(bytes: &[u8], hint: Option<image::ImageFormat>) -> Result<PackImage, IoError> {
    use image::{DynamicImage, ImageDecoder};
    let format = image::guess_format(bytes)
        .ok()
        .or(hint)
        .ok_or(IoError::UnsupportedFormat)?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::Tga
    ) {
        return Err(IoError::UnsupportedFormat);
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(PACK_MAX_AXIS);
    limits.max_image_height = Some(PACK_MAX_AXIS);
    limits.max_alloc = Some(PACK_BUDGET);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    bounded(width, height)?;
    let image = DynamicImage::from_decoder(decoder)?;
    let (channels, data) = match image.color().channel_count() {
        1 => (1, image.into_luma16().into_raw()),
        2 => (2, image.into_luma_alpha16().into_raw()),
        3 => (3, image.into_rgb16().into_raw()),
        _ => (4, image.into_rgba16().into_raw()),
    };
    Ok(PackImage {
        width,
        height,
        channels,
        data,
        normalized: false,
    })
}

fn decode_tiff(bytes: &[u8]) -> Result<PackImage, IoError> {
    use tiff::{ColorType, decoder::DecodingResult};
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = PACK_BUDGET as usize / 2;
    let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes))
        .map_err(codec)?
        .with_limits(limits);
    let (width, height) = decoder.dimensions().map_err(codec)?;
    bounded(width, height)?;
    let channels = match decoder.colortype().map_err(codec)? {
        ColorType::Gray(_) => 1,
        ColorType::GrayA(_) => 2,
        ColorType::RGB(_) => 3,
        ColorType::RGBA(_) => 4,
        _ => return Err(IoError::UnsupportedFormat),
    };
    let mut normalized = false;
    let data = match decoder.read_image().map_err(codec)? {
        DecodingResult::U8(values) => values.into_iter().map(|v| u16::from(v) * 257).collect(),
        DecodingResult::U16(values) => values,
        DecodingResult::F32(values) => {
            let (data, rescaled) = float_to_unorm(&values);
            normalized = rescaled;
            data
        }
        _ => return Err(IoError::UnsupportedBitDepth { bits: 64 }),
    };
    if data.len() != width as usize * height as usize * channels {
        return Err(IoError::InvalidPixels);
    }
    Ok(PackImage {
        width,
        height,
        channels,
        data,
        normalized,
    })
}

fn decode_exr(bytes: &[u8]) -> Result<PackImage, IoError> {
    let crate::TypedImage::HeightF32 {
        width,
        height,
        values,
    } = crate::typed::decode_exr(bytes, PACK_MAX_AXIS, PACK_BUDGET, true)?
    else {
        return Err(IoError::InvalidPixels);
    };
    let (data, normalized) = float_to_unorm(&values);
    Ok(PackImage {
        width,
        height,
        channels: 1,
        data,
        normalized,
    })
}

/// Floats in 0..1 map directly; a wider range (displacement in scene units)
/// is rescaled from its own minimum and maximum so no detail clips.
fn float_to_unorm(values: &[f32]) -> (Vec<u16>, bool) {
    let finite = values.iter().copied().filter(|v| v.is_finite());
    let (low, high) = finite.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let rescale = low < 0.0 || high > 1.0;
    let (offset, scale) = if rescale && high > low {
        (low, 1.0 / (high - low))
    } else {
        (0.0, 1.0)
    };
    let data = values
        .iter()
        .map(|&v| {
            let v = if v.is_finite() {
                (v - offset) * scale
            } else {
                0.0
            };
            (v.clamp(0.0, 1.0) * 65535.0).round() as u16
        })
        .collect();
    (data, rescale)
}
