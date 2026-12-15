//! Decode source maps of any supported container to 16-bit planes.
use crate::IoError;
use std::path::Path;
use texelith_core::pack::{FileRole, PACK_MAX_AXIS, PackMap};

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

/// Decode a Pack source using the map role inferred from its filename.
pub fn decode_pack_image(path: &Path) -> Result<PackImage, IoError> {
    let role = super::classify_pack_file(path).map_or(FileRole::Ignored, |hint| hint.role);
    decode_pack_source(path, role)
}

pub(super) fn decode_pack_source(path: &Path, role: FileRole) -> Result<PackImage, IoError> {
    let bytes = crate::read_limited(path, PACK_INPUT)?;
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "exr" => decode_exr(&bytes, role, PACK_MAX_AXIS, PACK_BUDGET),
        "tif" | "tiff" => decode_tiff(&bytes, PACK_MAX_AXIS, PACK_BUDGET),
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

pub(crate) fn decode_tiff(bytes: &[u8], axis: u32, budget: u64) -> Result<PackImage, IoError> {
    use tiff::{ColorType, decoder::DecodingResult};
    let mut limits = tiff::decoder::Limits::default();
    limits.decoding_buffer_size = budget.saturating_sub(bytes.len() as u64) as usize / 2;
    let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes))
        .map_err(codec)?
        .with_limits(limits);
    let (width, height) = decoder.dimensions().map_err(codec)?;
    crate::bounded_pixels(width, height, 4, axis)?;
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

pub(crate) fn exr_scalar_names(role: FileRole) -> Option<&'static [&'static str]> {
    match role {
        FileRole::Map(PackMap::Height) => Some(&["height", "displacement", "disp", "Z"]),
        FileRole::Map(PackMap::Roughness) => Some(&["roughness", "rough"]),
        FileRole::Map(PackMap::Metallic) => Some(&["metallic", "metalness", "metal"]),
        FileRole::Map(PackMap::Ao) => Some(&["ao", "ambientocclusion", "occlusion"]),
        FileRole::Map(PackMap::Opacity) => Some(&["opacity", "mask", "alpha", "A"]),
        FileRole::Gloss => Some(&["gloss", "glossiness", "smoothness"]),
        FileRole::Coverage => Some(&["coverage", "uvmask"]),
        _ => None,
    }
}

pub(crate) fn decode_exr(
    bytes: &[u8],
    role: FileRole,
    axis: u32,
    budget: u64,
) -> Result<PackImage, IoError> {
    let mut image = crate::typed::read_exr(bytes, axis, budget, true)?;
    let scalar_names = exr_scalar_names(role);
    let color = matches!(role, FileRole::Map(map) if map.is_color());
    let (channels, data, normalized) = if scalar_names.is_none() && image.has_rgb() {
        let mut planes = Vec::with_capacity(4);
        for (index, name) in ["R", "G", "B", "A"].into_iter().enumerate() {
            let Some(values) = image.take(name)? else {
                break;
            };
            let is_color = index < 3
                && (color
                    || role
                        .layout()
                        .and_then(|layout| layout.channels[index])
                        .is_some_and(|tap| tap.map.is_color()));
            // EXR RGB is linear. Pack's colour resize expects sRGB codes, and
            // its data and alpha planes expect linear UNORM values.
            planes.push(
                values
                    .into_iter()
                    .map(|value| {
                        if is_color {
                            super::process::linear_to_srgb_code(f64::from(value))
                        } else {
                            unorm(f64::from(value))
                        }
                    })
                    .collect::<Vec<_>>(),
            );
        }
        let channels = planes.len();
        let mut data = Vec::with_capacity(planes[0].len() * channels);
        for index in 0..planes[0].len() {
            data.extend(planes.iter().map(|plane| plane[index]));
        }
        (channels, data, false)
    } else {
        let values = image.take_scalar(scalar_names.unwrap_or_default())?;
        let (data, normalized) = if color {
            (
                values
                    .into_iter()
                    .map(|value| super::process::linear_to_srgb_code(f64::from(value)))
                    .collect(),
                false,
            )
        } else {
            float_to_unorm(&values)
        };
        (1, data, normalized)
    };
    Ok(PackImage {
        width: image.width,
        height: image.height,
        channels,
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
        (f64::from(low), 1.0 / (f64::from(high) - f64::from(low)))
    } else {
        (0.0, 1.0)
    };
    let data = values
        .iter()
        .map(|&v| {
            let v = if v.is_finite() {
                (f64::from(v) - offset) * scale
            } else {
                0.0
            };
            unorm(v)
        })
        .collect();
    (data, rescale)
}

fn unorm(value: f64) -> u16 {
    (value.clamp(0.0, 1.0) * 65535.0).round() as u16
}
