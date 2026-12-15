//! Opt-in decoding and durable derivatives for large material-set maps.
use super::{
    ColorIntent, DecodedImage, IoError, MAX_ALLOC, MAX_AXIS, MAX_INPUT, TypedImage, TypedIntent,
    decode_with_input_cost, material_map_name, read_limited, typed, write_png,
};
use crate::encoders::{PngChannels, PngColorIntent, encode_exr32, encode_png8, encode_png16};
use image::ImageFormat;
use std::{
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use texelith_core::{
    OutputPort, SurfaceProvenance,
    pack::{FileRole, PackMap},
};

const LARGE_AXIS: u32 = 8192;
const LARGE_BUDGET: u64 = 1024 * 1024 * 1024;
// An uncompressed 8K float map needs just over 256 MiB including its headers.
const LARGE_INPUT: u64 = 320 * 1024 * 1024;

pub fn material_set_thumbnail(path: &Path, edge: u32) -> Result<DecodedImage, IoError> {
    let large = material_map_name(path).resolution == Some(LARGE_AXIS);
    let bytes = read_limited(path, if large { LARGE_INPUT } else { MAX_INPUT })?;
    let image = decode_color(&bytes, ColorIntent::PhotoSrgb, large)?;
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba8)
        .ok_or(IoError::InvalidPixels)?;
    let result = image::DynamicImage::ImageRgba8(buffer)
        .thumbnail(edge, edge)
        .into_rgba8();
    Ok(DecodedImage {
        width: result.width(),
        height: result.height(),
        rgba8: result.into_raw(),
        color_intent: ColorIntent::PhotoSrgb,
    })
}

pub fn material_set_has_alpha(path: &Path) -> Result<bool, IoError> {
    let large = material_map_name(path).resolution == Some(LARGE_AXIS);
    if !png_may_have_alpha(path)? {
        return Ok(false);
    }
    let bytes = read_limited(path, if large { LARGE_INPUT } else { MAX_INPUT })?;
    Ok(decode_color(&bytes, ColorIntent::PhotoSrgb, large)?.has_transparency())
}

fn png_may_have_alpha(path: &Path) -> io::Result<bool> {
    let mut file = fs::File::open(path)?;
    let mut ihdr = [0; 33];
    file.read_exact(&mut ihdr)?;
    if &ihdr[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
        return Ok(false);
    }
    if matches!(ihdr[25], 4 | 6) {
        return Ok(true);
    }
    // tRNS must precede IDAT. Reads stay limited to headers.
    let length = file.metadata()?.len();
    let mut cursor = 33;
    let mut chunk = [0; 8];
    while cursor + 12 <= length {
        file.read_exact(&mut chunk)?;
        match &chunk[4..] {
            b"tRNS" => return Ok(true),
            b"IDAT" | b"IEND" => return Ok(false),
            _ => {
                let skip = u64::from(u32::from_be_bytes(chunk[..4].try_into().unwrap())) + 4;
                cursor += 8 + skip;
                file.seek(SeekFrom::Start(cursor))?;
            }
        }
    }
    Ok(false)
}

/// Return the original path or publish a cache file with standard-sized pixels.
/// The host records the returned path so saving, reopening and relinking use the
/// exact decoded pixels originally installed in the document.
pub fn prepare_material_set_map(
    path: &Path,
    channel: OutputPort,
    cache: Option<&Path>,
) -> Result<PathBuf, IoError> {
    let hint = material_map_name(path);
    let large = hint.resolution == Some(LARGE_AXIS);
    let gloss = channel == OutputPort::Roughness && hint.gloss;
    let exr = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exr"));
    let tiff = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tif") || ext.eq_ignore_ascii_case("tiff"));
    if !(large || gloss || exr || tiff) {
        return Ok(path.to_owned());
    }
    let bytes = read_limited(path, if large { LARGE_INPUT } else { MAX_INPUT })?;
    let axis = if large { LARGE_AXIS } else { MAX_AXIS };
    let budget = if large { LARGE_BUDGET } else { MAX_ALLOC };
    let format = image::guess_format(&bytes).map_err(|_| IoError::UnsupportedFormat)?;
    let layout = [channel as u8, u8::from(gloss)];
    let decoder = if exr || tiff {
        b"library-map-area-v2"
    } else {
        b"library-map-area-v1"
    };
    let digest = SurfaceProvenance::digest([decoder.as_slice(), &layout, &bytes]);
    let key: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let vector = matches!(channel, OutputPort::Albedo | OutputPort::Normal);
    let suffix = if exr && !vector { "exr" } else { "png" };
    let destination = cache.map(|cache| cache.join("set-maps").join(format!("{key}.{suffix}")));
    if let Some(destination) = &destination
        && destination.is_file()
    {
        return Ok(destination.clone());
    }

    let result = if format == ImageFormat::OpenExr && exr && !vector {
        let role = match channel {
            OutputPort::Height => FileRole::Map(PackMap::Height),
            OutputPort::Roughness if gloss => FileRole::Gloss,
            OutputPort::Roughness => FileRole::Map(PackMap::Roughness),
            OutputPort::Metallic => FileRole::Map(PackMap::Metallic),
            OutputPort::Ao => FileRole::Map(PackMap::Ao),
            OutputPort::Mask => FileRole::Map(PackMap::Opacity),
            _ => FileRole::Ignored,
        };
        let mut image = typed::read_exr(&bytes, axis, budget, true)?;
        let values = image.take_scalar(crate::pack::exr_scalar_names(role).unwrap_or_default())?;
        let input = [image.width, image.height];
        let [width, height] = downsample_extent(input);
        let values = reduce::<_, 1>(
            values,
            input,
            [width, height],
            |v, _| f64::from(v),
            |v, _| {
                if gloss { (1. - v) as f32 } else { v as f32 }
            },
        );
        encode_exr32(width, height, &values)?
    } else if (format == ImageFormat::OpenExr && exr) || (format == ImageFormat::Tiff && tiff) {
        let image = if exr {
            let map = if channel == OutputPort::Albedo {
                PackMap::BaseColor
            } else {
                PackMap::Normal
            };
            crate::pack::decode_exr(&bytes, FileRole::Map(map), axis, budget)?
        } else {
            crate::pack::decode_tiff(&bytes, axis, budget)?
        };
        encode_set_raster(image, channel, gloss)?
    } else if format == ImageFormat::Png && bytes.get(24..26) == Some(&[16, 0]) {
        let TypedImage::HeightU16 {
            width,
            height,
            values,
        } = typed::decode_png(&bytes, TypedIntent::Height, axis, budget)?
        else {
            return Err(IoError::InvalidPixels);
        };
        let input = [width, height];
        let [width, height] = downsample_extent(input);
        let values = reduce::<_, 1>(
            values,
            input,
            [width, height],
            |v, _| f64::from(v),
            |v, _| {
                let v = v.round() as u16;
                if gloss { u16::MAX - v } else { v }
            },
        );
        encode_png16(
            width,
            height,
            PngChannels::Scalar,
            PngColorIntent::Linear,
            &values,
        )?
    } else {
        let photo = channel == OutputPort::Albedo;
        let image = decode_color(
            &bytes,
            if photo {
                ColorIntent::PhotoSrgb
            } else {
                ColorIntent::LinearHeight
            },
            large,
        )?;
        let input = [image.width, image.height];
        let [width, height] = downsample_extent(input);
        if [width, height] == input && !gloss {
            return Ok(path.to_owned());
        }
        let srgb_table: [f64; 256] = std::array::from_fn(|value| {
            let v = value as f64 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        let values = reduce::<_, 4>(
            image.rgba8,
            input,
            [width, height],
            |v, c| {
                if photo && c < 3 {
                    srgb_table[v as usize]
                } else {
                    f64::from(v)
                }
            },
            |v, c| {
                if photo && c < 3 {
                    let srgb = if v <= 0.0031308 {
                        12.92 * v
                    } else {
                        1.055 * v.powf(1. / 2.4) - 0.055
                    };
                    (srgb * 255.).round() as u8
                } else if gloss && c < 3 {
                    255 - v.round() as u8
                } else {
                    v.round() as u8
                }
            },
        );
        if photo
            && values
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 255)
        {
            encode_png8(
                width,
                height,
                PngChannels::Rgba,
                PngColorIntent::Srgb,
                &values,
            )?
        } else if photo || channel == OutputPort::Normal {
            let mut rgb = values;
            for i in 0..rgb.len() / 4 {
                rgb.copy_within(4 * i..4 * i + 3, 3 * i);
            }
            rgb.truncate(rgb.len() / 4 * 3);
            encode_png8(
                width,
                height,
                PngChannels::Rgb,
                if photo {
                    PngColorIntent::Srgb
                } else {
                    PngColorIntent::Linear
                },
                &rgb,
            )?
        } else {
            let mut gray = values;
            for i in 0..gray.len() / 4 {
                gray[i] = gray[4 * i];
            }
            gray.truncate(gray.len() / 4);
            encode_png8(
                width,
                height,
                PngChannels::Scalar,
                PngColorIntent::Linear,
                &gray,
            )?
        }
    };

    let destination =
        destination.ok_or_else(|| io::Error::other("No library cache for converted maps"))?;
    fs::create_dir_all(
        destination
            .parent()
            .expect("cache destination has a parent"),
    )?;
    match write_png(&destination, &result, false) {
        Ok(()) | Err(IoError::DestinationExists) => Ok(destination),
        Err(error) => Err(error),
    }
}

fn encode_set_raster(
    image: crate::pack::PackImage,
    channel: OutputPort,
    gloss: bool,
) -> Result<Vec<u8>, IoError> {
    use crate::pack::{resize_plane, to_u8};
    let from = [image.width, image.height];
    let [width, height] = downsample_extent(from);
    let photo = channel == OutputPort::Albedo;
    if photo || channel == OutputPort::Normal {
        let alpha = photo && matches!(image.channels, 2 | 4);
        let planes: Vec<_> = (0..if alpha { 4 } else { 3 })
            .map(|c| resize_plane(image.plane(c), from, [width, height], photo && c < 3))
            .collect();
        let mut values = Vec::with_capacity(planes[0].len() * planes.len());
        for i in 0..planes[0].len() {
            values.extend(planes.iter().map(|plane| to_u8(plane[i])));
        }
        let layout = if alpha {
            PngChannels::Rgba
        } else {
            PngChannels::Rgb
        };
        let intent = if photo {
            PngColorIntent::Srgb
        } else {
            PngColorIntent::Linear
        };
        return encode_png8(width, height, layout, intent, &values);
    }

    let mut values = resize_plane(image.plane(0), from, [width, height], false);
    if gloss {
        values.iter_mut().for_each(|v| *v = u16::MAX - *v);
    }
    encode_png16(
        width,
        height,
        PngChannels::Scalar,
        PngColorIntent::Linear,
        &values,
    )
}

fn decode_color(bytes: &[u8], intent: ColorIntent, large: bool) -> Result<DecodedImage, IoError> {
    let (axis, budget) = if large {
        (LARGE_AXIS, LARGE_BUDGET)
    } else {
        (MAX_AXIS, MAX_ALLOC)
    };
    decode_with_input_cost(bytes, intent, budget, bytes.len() as u64, axis)
}

fn downsample_extent([width, height]: [u32; 2]) -> [u32; 2] {
    let longest = width.max(height);
    if longest <= MAX_AXIS {
        [width, height]
    } else {
        [width, height].map(|dimension| ((dimension * MAX_AXIS + longest / 2) / longest).max(1))
    }
}

/// Integrate the source samples over each destination pixel's footprint. For
/// 8K to 4K this averages a 2x2 block, preserving DC and rejecting Nyquist noise.
pub(crate) fn reduce<T: Copy, const CHANNELS: usize>(
    input: Vec<T>,
    [width, height]: [u32; 2],
    [out_width, out_height]: [u32; 2],
    decode: impl Fn(T, usize) -> f64,
    encode: impl Fn(f64, usize) -> T,
) -> Vec<T> {
    let mut output = Vec::with_capacity(out_width as usize * out_height as usize * CHANNELS);
    let norm = 1. / (f64::from(width) * f64::from(height));
    for y in 0..out_height {
        let (top, bottom) = (y * height, (y + 1) * height);
        for x in 0..out_width {
            let (left, right) = (x * width, (x + 1) * width);
            let mut sum = [0.; CHANNELS];
            for row in top / out_height..bottom.div_ceil(out_height) {
                let wy = bottom.min((row + 1) * out_height) - top.max(row * out_height);
                for col in left / out_width..right.div_ceil(out_width) {
                    let wx = right.min((col + 1) * out_width) - left.max(col * out_width);
                    let weight = f64::from(wx * wy);
                    let offset = (row * width + col) as usize * CHANNELS;
                    for (channel, target) in sum.iter_mut().enumerate() {
                        *target += decode(input[offset + channel], channel) * weight;
                    }
                }
            }
            output.extend(
                sum.into_iter()
                    .enumerate()
                    .map(|(channel, total)| encode(total * norm, channel)),
            );
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsampling_integrates_float_height_and_preserves_aspect_ratio() {
        assert_eq!(downsample_extent([8192, 2048]), [4096, 1024]);
        assert_eq!(
            reduce::<_, 1>(vec![-1., 3., 1., 5.], [2, 2], [1, 1], |v, _| v, |v, _| v),
            [2.]
        );
        assert_eq!(
            reduce::<_, 1>(vec![0., 3., 6.], [3, 1], [2, 1], |v, _| v, |v, _| v),
            [1., 5.]
        );
    }

    #[test]
    fn piz_float_and_half_displacement_produce_float_height_derivatives() {
        use exr::prelude::{
            Blocks, Compression, Encoding, Image, Layer, LayerAttributes, LineOrder,
            SpecificChannels, WritableImage, f16,
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/verify4")
            .join(format!("piz-set-map-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let value = |x: usize, y: usize| (x as f32 - 31.0) * 0.25 + y as f32 * 0.5;
        let encoding = Encoding {
            compression: Compression::PIZ,
            blocks: Blocks::ScanLines,
            line_order: LineOrder::Increasing,
        };
        let float = root.join("smspdebp_2K_Displacement.exr");
        Image::from_layer(Layer::new(
            (64, 64),
            LayerAttributes::default(),
            encoding,
            SpecificChannels::build()
                .with_channel("R")
                .with_pixel_fn(|p| (value(p.x(), p.y()),)),
        ))
        .write()
        .non_parallel()
        .to_file(&float)
        .unwrap();
        // Values on a quarter grid below 64 are exact in half precision.
        let half = root.join("smspdebp_2K_Height.exr");
        Image::from_layer(Layer::new(
            (64, 64),
            LayerAttributes::default(),
            encoding,
            SpecificChannels::build()
                .with_channel("Y")
                .with_pixel_fn(|p| (f16::from_f32(value(p.x(), p.y())),)),
        ))
        .write()
        .non_parallel()
        .to_file(&half)
        .unwrap();
        for source in [float, half] {
            let bytes = fs::read(&source).unwrap();
            // Outside a library set, PIZ stays unsupported.
            assert!(matches!(
                crate::decode_typed_bytes(&bytes, TypedIntent::Height),
                Err(IoError::UnsupportedFormat)
            ));
            let derivative =
                prepare_material_set_map(&source, OutputPort::Height, Some(&root)).unwrap();
            assert_ne!(derivative, source);
            let TypedImage::HeightF32 {
                width,
                height,
                values,
            } = crate::decode_typed_bytes(&fs::read(derivative).unwrap(), TypedIntent::Height)
                .unwrap()
            else {
                panic!("expected float height")
            };
            assert_eq!((width, height), (64, 64));
            for (i, actual) in values.into_iter().enumerate() {
                assert_eq!(actual, value(i % 64, i / 64), "{}", source.display());
            }
            assert_eq!(fs::read(&source).unwrap(), bytes);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn large_float_height_and_gloss_produce_reopenable_derivatives() {
        use exr::prelude::{
            Encoding, Image, Layer, LayerAttributes, SpecificChannels, WritableImage,
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/verify4")
            .join(format!("set-map-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let height = root.join("smspdebp_8K_Displacement.exr");
        let layer = Layer::new(
            (8192, 2),
            LayerAttributes::default(),
            Encoding::SMALL_LOSSLESS,
            SpecificChannels::build()
                .with_channel("Y")
                .with_pixel_fn(|p| (if p.x() % 2 == 0 { -0.25f32 } else { 0.75 },)),
        );
        Image::from_layer(layer)
            .write()
            .non_parallel()
            .to_file(&height)
            .unwrap();
        let before = fs::read(&height).unwrap();
        let derivative =
            prepare_material_set_map(&height, OutputPort::Height, Some(&root)).unwrap();
        assert_ne!(derivative, height);
        let TypedImage::HeightF32 {
            width,
            height: rows,
            values,
        } = crate::decode_typed_bytes(&fs::read(derivative).unwrap(), TypedIntent::Height).unwrap()
        else {
            panic!("expected float height")
        };
        assert_eq!((width, rows), (4096, 1));
        assert!(values.into_iter().all(|value| value == 0.25));
        assert_eq!(fs::read(&height).unwrap(), before);

        let gloss = root.join("smspdebp_2K_Gloss.jpg");
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100)
            .encode(&[64; 64], 8, 8, image::ExtendedColorType::L8)
            .unwrap();
        fs::write(&gloss, &jpeg).unwrap();
        let derivative =
            prepare_material_set_map(&gloss, OutputPort::Roughness, Some(&root)).unwrap();
        let image = crate::decode_path(&derivative, ColorIntent::LinearHeight).unwrap();
        assert_eq!(image.rgba8[..4], [191, 191, 191, 255]);
        assert_eq!(fs::read(&gloss).unwrap(), jpeg);
        assert_eq!(
            prepare_material_set_map(&gloss, OutputPort::Roughness, Some(&root)).unwrap(),
            derivative
        );

        let color = root.join("smspdebp_8K_Albedo.png");
        let pixels = [0, 0, 0, 64, 255, 255, 255, 192].repeat(4096 * 2);
        let mut data = Vec::new();
        use image::ImageEncoder;
        image::codecs::png::PngEncoder::new(&mut data)
            .write_image(&pixels, 8192, 2, image::ExtendedColorType::Rgba8)
            .unwrap();
        fs::write(&color, &data).unwrap();
        assert!(material_set_has_alpha(&color).unwrap());
        let cached = prepare_material_set_map(&color, OutputPort::Albedo, Some(&root)).unwrap();
        let image = crate::decode_path(&cached, ColorIntent::PhotoSrgb).unwrap();
        assert_eq!((image.width, image.height), (4096, 1));
        assert_eq!(image.rgba8[..4], [188, 188, 188, 128]);
        assert_eq!(fs::read(&color).unwrap(), data);
        fs::remove_dir_all(root).unwrap();
    }
}
