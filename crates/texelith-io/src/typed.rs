use crate::{IoError, MAX_ALLOC, MAX_AXIS, MAX_INPUT, bounded_pixels, source};
use exr::image::AnyChannel;
use exr::meta::attribute::SampleType;
use exr::prelude::{FlatSamples, ReadChannels, ReadLayers};
use image::{ImageDecoder, ImageFormat, ImageReader};
use std::io::Cursor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalConvention {
    OpenGl,
    DirectX,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedIntent {
    Height,
    Normal(NormalConvention),
}

#[derive(Debug)]
pub enum TypedImage {
    HeightU16 {
        width: u32,
        height: u32,
        values: Vec<u16>,
    },
    HeightF32 {
        width: u32,
        height: u32,
        values: Vec<f32>,
    },
    NormalRgb8 {
        width: u32,
        height: u32,
        values: Vec<u8>,
        convention: NormalConvention,
    },
}

/// Decodes numeric maps without color conversion. Only grayscale PNG16, single-channel
/// float32 EXR (uncompressed or RLE) are accepted for height. PNG and JPEG
/// normals are decoded as linear RGB8.
pub fn decode_typed_bytes(bytes: &[u8], intent: TypedIntent) -> Result<TypedImage, IoError> {
    if bytes.len() as u64 > MAX_INPUT {
        return Err(IoError::LimitExceeded {
            reason: "compressed input",
        });
    }
    let format = image::guess_format(bytes).map_err(|_| IoError::UnsupportedFormat)?;
    if let TypedIntent::Normal(convention) = intent
        && (format == ImageFormat::Jpeg
            || (format == ImageFormat::Png && bytes.get(24..26) != Some(&[8, 2])))
    {
        let mut image = crate::decode_bytes(bytes, crate::ColorIntent::LinearHeight)?;
        // Strip alpha in place to stay inside the existing decoder budget.
        for pixel in 0..image.rgba8.len() / 4 {
            image.rgba8.copy_within(pixel * 4..pixel * 4 + 3, pixel * 3);
        }
        image.rgba8.truncate(image.rgba8.len() / 4 * 3);
        return Ok(TypedImage::NormalRgb8 {
            width: image.width,
            height: image.height,
            values: image.rgba8,
            convention,
        });
    }
    match format {
        ImageFormat::Png => decode_png(bytes, intent, MAX_AXIS, MAX_ALLOC),
        ImageFormat::OpenExr if intent == TypedIntent::Height => {
            decode_exr(bytes, MAX_AXIS, MAX_ALLOC, false)
        }
        _ => Err(IoError::UnsupportedFormat),
    }
}

pub(super) fn decode_png(
    bytes: &[u8],
    intent: TypedIntent,
    axis: u32,
    budget: u64,
) -> Result<TypedImage, IoError> {
    let header = bytes.get(..26).ok_or(IoError::InvalidPixels)?;
    match intent {
        TypedIntent::Height if (header[24], header[25]) != (16, 0) => {
            return Err(IoError::UnsupportedFormat);
        }
        TypedIntent::Normal(_) if (header[24], header[25]) != (8, 2) => {
            return Err(IoError::UnsupportedFormat);
        }
        _ => {}
    }
    let prepared = source::prepare_typed_png(bytes, axis, budget)?;
    let mut reader = ImageReader::with_format(Cursor::new(&prepared.bytes), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(axis);
    limits.max_image_height = Some(axis);
    limits.max_alloc = Some(prepared.decoder_budget);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if (width, height) != prepared.dimensions {
        return Err(IoError::InvalidPixels);
    }
    let decoded = image::DynamicImage::from_decoder(decoder)?;
    match (intent, decoded) {
        (TypedIntent::Height, image::DynamicImage::ImageLuma16(data)) => {
            Ok(TypedImage::HeightU16 {
                width,
                height,
                values: data.into_raw(),
            })
        }
        (TypedIntent::Normal(convention), image::DynamicImage::ImageRgb8(data)) => {
            Ok(TypedImage::NormalRgb8 {
                width,
                height,
                values: data.into_raw(),
                convention,
            })
        }
        _ => Err(IoError::InvalidPixels),
    }
}

fn decode_exr(
    bytes: &[u8],
    axis: u32,
    budget: u64,
    set_import: bool,
) -> Result<TypedImage, IoError> {
    let mut image = read_exr(bytes, axis, budget, set_import)?;
    let values = take_exr_samples(image.channels.pop().ok_or(IoError::InvalidPixels)?)?;
    Ok(TypedImage::HeightF32 {
        width: image.width,
        height: image.height,
        values,
    })
}

pub(crate) struct ExrImage {
    pub width: u32,
    pub height: u32,
    channels: Vec<AnyChannel<FlatSamples>>,
}

impl ExrImage {
    fn channel_index(&self, name: &str) -> Option<usize> {
        self.channels.iter().position(|channel| {
            let name_bytes = channel.name.as_slice();
            name_bytes.eq_ignore_ascii_case(name.as_bytes())
                || name_bytes
                    .rsplit(|&b| b == b'.')
                    .next()
                    .is_some_and(|suffix| suffix.eq_ignore_ascii_case(name.as_bytes()))
        })
    }

    pub fn take(&mut self, name: &str) -> Result<Option<Vec<f32>>, IoError> {
        self.channel_index(name)
            .map(|index| take_exr_samples(self.channels.remove(index)))
            .transpose()
    }

    pub fn has_rgb(&self) -> bool {
        ["R", "G", "B"]
            .iter()
            .all(|name| self.channel_index(name).is_some())
    }

    /// A semantic channel, the red or luminance component, or a lone channel.
    pub fn take_scalar(&mut self, names: &[&str]) -> Result<Vec<f32>, IoError> {
        for name in names.iter().copied().chain(["R", "Y"]) {
            if let Some(values) = self.take(name)? {
                return Ok(values);
            }
        }
        if self.channels.len() == 1 {
            return take_exr_samples(self.channels.pop().unwrap());
        }
        Err(IoError::UnsupportedFormat)
    }
}

fn take_exr_samples(channel: AnyChannel<FlatSamples>) -> Result<Vec<f32>, IoError> {
    let values = match channel.sample_data {
        FlatSamples::F32(values) => values,
        FlatSamples::F16(values) => values.into_iter().map(f32::from).collect(),
        _ => return Err(IoError::InvalidPixels),
    };
    if values.iter().any(|v| !v.is_finite()) {
        return Err(IoError::InvalidPixels);
    }
    Ok(values)
}

pub(crate) fn read_exr(
    bytes: &[u8],
    axis: u32,
    budget: u64,
    set_import: bool,
) -> Result<ExrImage, IoError> {
    // Bound metadata before the EXR parser can allocate attribute payloads.
    if bytes.len() < 8 || bytes[5] & !2 != 0 || bytes[6..8] != [0, 0] {
        return Err(IoError::UnsupportedFormat);
    }
    let mut offset = 8usize;
    let mut attributes = 0;
    loop {
        if offset >= bytes.len() || offset > 1024 * 1024 || attributes > 256 {
            return Err(IoError::LimitExceeded {
                reason: "exr metadata",
            });
        }
        if bytes[offset] == 0 {
            break;
        }
        attributes += 1;
        let name = exr_text(bytes, &mut offset)?;
        let kind = exr_text(bytes, &mut offset)?;
        let size = bytes
            .get(offset..offset + 4)
            .ok_or(IoError::InvalidPixels)?;
        let len = u32::from_le_bytes(size.try_into().unwrap()) as usize;
        let end = offset
            .checked_add(4)
            .and_then(|n| n.checked_add(len))
            .ok_or(IoError::InvalidPixels)?;
        if end > 1024 * 1024 {
            return Err(IoError::LimitExceeded {
                reason: "exr metadata",
            });
        }
        let value = bytes.get(offset + 4..end).ok_or(IoError::InvalidPixels)?;
        // exr computes chunk counts while parsing the header, before validating
        // it. Bound dimensions first to avoid overflow/division by zero there.
        match (name, kind, value) {
            (b"dataWindow", b"box2i", value) if value.len() == 16 => {
                let mut coordinates = value
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|v| i64::from(i32::from_le_bytes(*v)));
                let x = coordinates.next().unwrap();
                let y = coordinates.next().unwrap();
                let width = coordinates.next().unwrap() - x + 1;
                let height = coordinates.next().unwrap() - y + 1;
                let width = u32::try_from(width).map_err(|_| IoError::InvalidPixels)?;
                let height = u32::try_from(height).map_err(|_| IoError::InvalidPixels)?;
                bounded_pixels(width, height, 1, axis)?;
            }
            (b"tiles", b"tiledesc", value) if value.len() == 9 => {
                let width = u32::from_le_bytes(value[..4].try_into().unwrap());
                let height = u32::from_le_bytes(value[4..8].try_into().unwrap());
                bounded_pixels(width, height, 1, MAX_AXIS)?;
            }
            _ => {}
        }
        offset = end;
    }
    let meta = exr::meta::MetaData::read_from_buffered(Cursor::new(bytes), false)
        .map_err(|_| IoError::InvalidPixels)?;
    if meta.headers.len() != 1 {
        return Err(IoError::UnsupportedFormat);
    }
    let header = &meta.headers[0];
    let width = u32::try_from(header.layer_size.0).map_err(|_| IoError::InvalidPixels)?;
    let height = u32::try_from(header.layer_size.1).map_err(|_| IoError::InvalidPixels)?;
    let count = bounded_pixels(width, height, 1, axis)?;
    let channels = &header.channels.list;
    let blocks_ok = match header.blocks {
        exr::meta::BlockDescription::ScanLines => true,
        exr::meta::BlockDescription::Tiles(tile) => {
            tile.level_mode == exr::meta::attribute::LevelMode::Singular
                && tile.tile_size.0 <= MAX_AXIS as usize
                && tile.tile_size.1 <= MAX_AXIS as usize
        }
    };
    if header.deep
        || !blocks_ok
        || channels.is_empty()
        || (!set_import && channels.len() != 1)
        || channels.iter().any(|channel| {
            !(channel.sample_type == SampleType::F32
                || set_import && channel.sample_type == SampleType::F16)
                || channel.sampling != exr::math::Vec2(1, 1)
        })
    {
        return Err(IoError::UnsupportedFormat);
    }
    let block_scratch = exr_block_scratch(header, set_import)?;
    // exr 1.74.3 grows BOTH offset tables geometrically. Six table lengths
    // cover their capacities and old/new allocations during growth. The block
    // iterator also materializes a TileIndices Vec; charge three capacities.
    // Charge two F32 frames for every channel, including sample conversion. Fixed scratch
    // covers metadata/parser storage (32 MiB) and retained thread-local RLE
    // interleave storage from earlier calls (at most 16 MiB, enforced below).
    // Re-audit these bounds when upgrading the decoder.
    let bytes_per_chunk = 6 * 8 + 3 * std::mem::size_of::<exr::meta::TileIndices>() as u64;
    let required = (header.chunk_count as u64)
        .checked_mul(bytes_per_chunk)
        .and_then(|n| n.checked_add(bytes.len() as u64))
        .and_then(|n| n.checked_add(count as u64 * 8 * channels.len() as u64))
        .and_then(|n| n.checked_add(48 * 1024 * 1024))
        .and_then(|n| n.checked_add(block_scratch));
    if required.is_none_or(|n| n > budget) {
        return Err(IoError::LimitExceeded {
            reason: "decoder allocation",
        });
    }
    drop(meta);
    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .all_channels()
        .first_valid_layer()
        .all_attributes()
        .non_parallel()
        .from_buffered(Cursor::new(bytes))
        .map_err(|_| IoError::InvalidPixels)?;
    let channels = image.layer_data.channel_data.list.into_vec();
    if channels
        .iter()
        .any(|channel| channel.sample_data.len() != count)
    {
        return Err(IoError::InvalidPixels);
    }
    Ok(ExrImage {
        width,
        height,
        channels,
    })
}

fn exr_text<'a>(bytes: &'a [u8], offset: &mut usize) -> Result<&'a [u8], IoError> {
    let remaining = bytes.get(*offset..).ok_or(IoError::InvalidPixels)?;
    let len = remaining
        .iter()
        .position(|&b| b == 0)
        .ok_or(IoError::InvalidPixels)?;
    if len > 255 {
        return Err(IoError::InvalidPixels);
    }
    *offset += len + 1;
    Ok(&remaining[..len])
}

fn exr_block_scratch(header: &exr::meta::header::Header, set_import: bool) -> Result<u64, IoError> {
    use exr::compression::Compression;

    // Explicit allowlist: DWA contains attacker-controlled section allocation
    // hints; other codecs have not been audited for malformed-stream expansion.
    // Never let a new/unaudited codec reach exr's pixel decoder implicitly.
    let block = header.max_block_pixel_size();
    let bytes = (block.0 as u64)
        .checked_mul(block.1 as u64)
        .and_then(|n| n.checked_mul(header.channels.bytes_per_pixel as u64))
        .ok_or(IoError::InvalidPixels)?;
    if set_import && matches!(header.compression, Compression::ZIP1 | Compression::ZIP16) {
        // ZIP limits zune-inflate output to the expected block length. Bound
        // the compressed data, inflater buffers and byte-interleave scratch.
        if bytes > 4 * 1024 * 1024 {
            return Err(IoError::LimitExceeded {
                reason: "decoder allocation",
            });
        }
        return Ok(8 * bytes + 1024 * 1024);
    }
    if set_import && header.compression == Compression::PIZ {
        // Megascans displacement ships as PIZ. exr's PIZ decoder hard-limits
        // the compressed chunk to the expected block length, pre-reserves its
        // Huffman u16 output at that length and rejects any code that would
        // grow past it, then interleaves into one more block-sized Vec. Charge
        // four blocks for those buffers plus 4 MiB for the fixed bitmap,
        // reverse lookup, encoding and decoding tables (about 2.2 MiB).
        if bytes > 4 * 1024 * 1024 {
            return Err(IoError::LimitExceeded {
                reason: "decoder allocation",
            });
        }
        return Ok(4 * bytes + 4 * 1024 * 1024);
    }
    if !matches!(
        header.compression,
        Compression::Uncompressed | Compression::RLE
    ) {
        return Err(IoError::UnsupportedFormat);
    }
    if header.compression == Compression::Uncompressed {
        // The chunk reader hard-limits its allocation to this header-derived size.
        return Ok(bytes);
    }
    // Malformed RLE can overshoot the expected size and keep decoding. Each
    // two-byte repeat token emits at most 128 bytes, hence <=64*compressed bytes.
    // The compressed chunk itself is hard-limited to `bytes`. Charge Vec growth
    // (including old + new allocations) and interleave scratch at this expanded
    // size, NOT the expected pixel size. Cap the retained TLS buffer as well.
    let expanded = bytes.checked_mul(64).ok_or(IoError::InvalidPixels)?;
    if expanded > 16 * 1024 * 1024 {
        return Err(IoError::LimitExceeded {
            reason: "decoder allocation",
        });
    }
    Ok(bytes + 4 * expanded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_normal_uses_linear_rgb_and_preserves_the_convention() {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 100)
            .encode(
                &[32, 128, 240].repeat(64),
                8,
                8,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        let TypedImage::NormalRgb8 {
            width,
            height,
            values,
            convention,
        } = decode_typed_bytes(&bytes, TypedIntent::Normal(NormalConvention::DirectX)).unwrap()
        else {
            panic!("expected an RGB normal map");
        };
        let rgba = crate::decode_bytes(&bytes, crate::ColorIntent::LinearHeight)
            .unwrap()
            .rgba8;
        assert_eq!(
            (width, height, convention),
            (8, 8, NormalConvention::DirectX)
        );
        assert_eq!(
            values,
            rgba.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|pixel| pixel[..3].iter().copied())
                .collect::<Vec<_>>()
        );
    }
}
