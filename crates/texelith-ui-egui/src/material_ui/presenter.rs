//! Worker-only typed decoding, numeric readback, display conversion and PNG publication.
use super::ImportKind;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use texelith_core::*;
use texelith_gpu::*;

pub(crate) fn decode(
    path: &Path,
    kind: ImportKind,
    convention: NormalConvention,
) -> Result<TypedSourceUpload, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let (extent, pixels) = match kind {
        ImportKind::Photo => {
            let image = texelith_io::decode_bytes(&bytes, texelith_io::ColorIntent::PhotoSrgb)
                .map_err(|e| e.to_string())?;
            (
                Extent {
                    width: image.width,
                    height: image.height,
                },
                TypedSourcePixels::Rgba8 {
                    pixels: image.rgba8.into(),
                    interpretation: InputInterpretation::SrgbPhoto,
                },
            )
        }
        _ => {
            let intent = if kind == ImportKind::Height {
                texelith_io::TypedIntent::Height
            } else {
                texelith_io::TypedIntent::Normal(if convention == NormalConvention::OpenGl {
                    texelith_io::NormalConvention::OpenGl
                } else {
                    texelith_io::NormalConvention::DirectX
                })
            };
            match texelith_io::decode_typed_bytes(&bytes, intent).map_err(|e| e.to_string())? {
                texelith_io::TypedImage::HeightU16 {
                    width,
                    height,
                    values,
                } => (
                    Extent { width, height },
                    TypedSourcePixels::HeightU16(values.into()),
                ),
                texelith_io::TypedImage::HeightF32 {
                    width,
                    height,
                    values,
                } => (
                    Extent { width, height },
                    TypedSourcePixels::HeightF32(values.into()),
                ),
                texelith_io::TypedImage::NormalRgb8 {
                    width,
                    height,
                    values,
                    ..
                } => (
                    Extent { width, height },
                    TypedSourcePixels::NormalRgb8 {
                        pixels: values.into(),
                        convention,
                    },
                ),
            }
        }
    };
    let descriptor = pixels.descriptor(extent).map_err(|e| e.to_string())?;
    Ok(TypedSourceUpload { descriptor, pixels })
}

pub(crate) fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<[f32; 4]>, String> {
    let bpp = if texture.format() == wgpu::TextureFormat::R32Float {
        4
    } else if texture.format() == wgpu::TextureFormat::Rgba16Float {
        8
    } else {
        return Err("Unsupported material texture format".into());
    };
    let stride = (texture.width() * bpp).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("M1 bounded numeric readback"),
        size: u64::from(stride) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(texture.height()),
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(30))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    let mut pixels = Vec::with_capacity(texture.width() as usize * texture.height() as usize);
    for row in mapped.chunks_exact(stride as usize) {
        for p in row[..(texture.width() * bpp) as usize].chunks_exact(bpp as usize) {
            let value = if bpp == 4 {
                [f32::from_le_bytes(p.try_into().unwrap()), 0.0, 0.0, 1.0]
            } else {
                std::array::from_fn(|i| half(u16::from_le_bytes([p[i * 2], p[i * 2 + 1]])))
            };
            if value.iter().any(|v| !v.is_finite()) {
                return Err("Nonfinite GPU output".into());
            }
            pixels.push(value);
        }
    }
    drop(mapped);
    buffer.unmap();
    Ok(pixels)
}
pub(super) fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = (bits >> 10) & 31;
    let fraction = bits & 1023;
    sign * if exponent == 0 {
        f32::from(fraction) * 2.0f32.powi(-24)
    } else if exponent == 31 {
        if fraction == 0 {
            f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        (1.0 + f32::from(fraction) / 1024.0) * 2.0f32.powi(i32::from(exponent) - 15)
    }
}
fn srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}
fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}
pub(crate) fn rgb(pixel: [f32; 4], map: MapKind, convention: Option<NormalConvention>) -> [u8; 3] {
    match map {
        MapKind::Albedo => [
            byte(srgb(pixel[0])),
            byte(srgb(pixel[1])),
            byte(srgb(pixel[2])),
        ],
        MapKind::Normal => {
            let y = if convention == Some(NormalConvention::DirectX) {
                -pixel[1]
            } else {
                pixel[1]
            };
            [
                byte(pixel[0] * 0.5 + 0.5),
                byte(y * 0.5 + 0.5),
                byte(pixel[2] * 0.5 + 0.5),
            ]
        }
        MapKind::Curvature => [byte(srgb(pixel[0] * 0.5 + 0.5)); 3],
        // egui stores display colors as sRGB bytes. Scalar maps are linear;
        // applying this transfer here leaves their numeric exports untouched.
        _ => [byte(srgb(pixel[0])); 3],
    }
}

/// Scalar previews stretch varying data to the display range. Constants retain
/// their meaning (metallic zero stays black, unoccluded AO stays white).
pub(super) fn scalar_range(pixels: &[[f32; 4]], map: MapKind) -> Option<[f32; 2]> {
    if matches!(map, MapKind::Albedo | MapKind::Normal | MapKind::Curvature) {
        return None;
    }
    let [low, high] = pixels
        .iter()
        .map(|p| p[0])
        .filter(|v| v.is_finite())
        .fold([f32::INFINITY, f32::NEG_INFINITY], |[lo, hi], v| {
            [lo.min(v), hi.max(v)]
        });
    (high > low).then_some([low, high])
}

pub(super) fn display_rgb(
    mut pixel: [f32; 4],
    map: MapKind,
    convention: Option<NormalConvention>,
    range: Option<[f32; 2]>,
) -> [u8; 3] {
    if let Some([low, high]) = range {
        // f64 avoids overflow for signed/HDR imported height ranges.
        pixel[0] =
            ((f64::from(pixel[0]) - f64::from(low)) / (f64::from(high) - f64::from(low))) as f32;
    }
    rgb(pixel, map, convention)
}

pub(crate) struct Presentation {
    pub image: egui::ColorImage,
    pub metrics: Option<SeamMetrics>,
    pub saved: Option<std::path::PathBuf>,
    pub nonconstant: bool,
    /// PBR range statistics when the albedo was presented with the validator.
    pub validation: Option<pbr::albedo_range::AlbedoRangeStats>,
}

/// Diagnostic overlays drawn over a presented map.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Overlay {
    pub heatmap: bool,
    /// Albedo only: mark pixels outside the PBR range (see `pbr::albedo_range`).
    pub validate: bool,
}

/// How strongly a validator mark covers the albedo underneath.
const MARK_OPACITY: f32 = 0.8;

/// The albedo display colour, with the validator mark blended over it when
/// the pixel is outside the PBR range.
pub(crate) fn validated_rgb(
    albedo: [f32; 4],
    metallic: f32,
    stats: &mut pbr::albedo_range::AlbedoRangeStats,
) -> [u8; 3] {
    let shown = rgb(albedo, MapKind::Albedo, None);
    let range = pbr::albedo_range::classify([albedo[0], albedo[1], albedo[2]], metallic);
    stats.add(range);
    match range.mark() {
        Some(mark) => std::array::from_fn(|i| {
            (f32::from(shown[i]) * (1.0 - MARK_OPACITY) + f32::from(mark[i]) * MARK_OPACITY).round()
                as u8
        }),
        None => shown,
    }
}

/// PBR range statistics of a lit viewport material's albedo and metallic,
/// sampled at display resolution like the 2D presentation.
pub(crate) fn albedo_range_stats(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material: &CompletedMaterial,
) -> Result<pbr::albedo_range::AlbedoRangeStats, String> {
    let albedo = material
        .outputs
        .get(&MapKind::Albedo)
        .ok_or("Missing albedo")?
        .texture();
    let _cpu = crate::batch_jobs::memory::reserve_presentation(
        albedo.width(),
        albedo.height(),
        true,
        false,
    )?;
    let (pixels, _) = crate::batch_jobs::presentation::sample(device, queue, albedo)?;
    let metallic = metallic_samples(device, queue, material, pixels.len())?;
    let mut stats = pbr::albedo_range::AlbedoRangeStats::default();
    for (index, pixel) in pixels.iter().enumerate() {
        validated_rgb(
            *pixel,
            metallic.get(index).copied().unwrap_or(0.0),
            &mut stats,
        );
    }
    Ok(stats)
}

/// Metallic values matching `count` albedo samples, or none when the material
/// has no metallic map of the same size (everything then counts as non-metal).
fn metallic_samples(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material: &CompletedMaterial,
    count: usize,
) -> Result<Vec<f32>, String> {
    let Some(lease) = material.outputs.get(&MapKind::Metallic) else {
        return Ok(Vec::new());
    };
    let (pixels, _) = crate::batch_jobs::presentation::sample(device, queue, lease.texture())?;
    Ok(if pixels.len() == count {
        pixels.into_iter().map(|p| p[0]).collect()
    } else {
        Vec::new()
    })
}

/// Read only an admitted proxy, then convert the samples needed by the card.
/// This avoids the full-size readback and 1024-square display image in `present`.
pub(crate) fn present_thumbnail(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bundle: CompletedMaterial,
    map: MapKind,
    current: &std::sync::atomic::AtomicU64,
) -> Result<Option<egui::ColorImage>, String> {
    let is_current = || current.load(std::sync::atomic::Ordering::Acquire) == bundle.generation;
    if !is_current() {
        return Ok(None);
    }
    let texture = bundle
        .outputs
        .get(&map)
        .ok_or("Missing thumbnail output")?
        .texture();
    if texture.width().max(texture.height()) > 1024 {
        return Err("Thumbnail readback requires a bounded proxy".into());
    }
    let pixels = read_texture(device, queue, texture)?;
    if !is_current() {
        return Ok(None);
    }
    let scale = (128.0 / texture.width().max(texture.height()) as f32).min(1.0);
    let size = [
        (texture.width() as f32 * scale).round().max(1.0) as usize,
        (texture.height() as f32 * scale).round().max(1.0) as usize,
    ];
    let mut result = Vec::with_capacity(size[0] * size[1]);
    let range = scalar_range(&pixels, map);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let sx = ((2 * x + 1) * texture.width() as usize / (2 * size[0]))
                .min(texture.width() as usize - 1);
            let sy = ((2 * y + 1) * texture.height() as usize / (2 * size[1]))
                .min(texture.height() as usize - 1);
            let [r, g, b] = display_rgb(
                pixels[sy * texture.width() as usize + sx],
                map,
                bundle.normal_convention,
                range,
            );
            result.push(egui::Color32::from_rgb(r, g, b));
        }
    }
    Ok(Some(egui::ColorImage::new(size, result)))
}

#[cfg(test)]
pub(crate) fn present(
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    bundle: CompletedMaterial,
    map: MapKind,
    heatmap: bool,
    save: Option<&Path>,
    current: Option<&std::sync::atomic::AtomicU64>,
) -> Result<Presentation, String> {
    let overlay = Overlay {
        heatmap,
        validate: false,
    };
    present_overlay(device, queue, bundle, map, overlay, save, current)
}

pub(crate) fn present_overlay(
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    bundle: CompletedMaterial,
    map: MapKind,
    overlay: Overlay,
    save: Option<&Path>,
    current: Option<&std::sync::atomic::AtomicU64>,
) -> Result<Presentation, String> {
    let heatmap = overlay.heatmap;
    let lease = bundle.outputs.get(&map).ok_or("Missing material output")?;
    let texture = lease.texture();
    let extent = bundle.extent;
    // The validator's metallic samples take the second buffer a heatmap would.
    let _cpu = crate::batch_jobs::memory::reserve_presentation(
        texture.width(),
        texture.height(),
        heatmap || overlay.validate,
        save.is_some(),
    )?;
    let mut diagnostic = None;
    let mut heat = None;
    if heatmap {
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("M1 seam heatmap"),
            size: texture.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let executor = super::block_on(GpuExecutor::new(device.clone(), queue.clone()))
            .map_err(|e| e.to_string())?;
        let pool = Arc::new(Mutex::new(pool::ResourcePool::new(32 * 1024 * 1024)));
        let mut prepared = PreparedSeamHeatmap::new(&executor, texture, &output, pool)
            .map_err(|e| e.to_string())?;
        let mut encoder = device.create_command_encoder(&Default::default());
        prepared.encode_if_current(&mut encoder, || true);
        prepared
            .mark_submitted(pool::FenceId(1))
            .map_err(|e| e.to_string())?;
        queue.submit([encoder.finish()]);
        diagnostic = Some(prepared.read_metrics().map_err(|e| e.to_string())?);
        prepared.complete(pool::FenceId(1));
        heat = Some(output);
    }
    // Numeric save always reads the original output, never the diagnostic display.
    if let Some(path) = save {
        crate::batch_jobs::presentation::save_png(
            &device,
            &queue,
            texture,
            path,
            map,
            bundle.normal_convention,
            || {
                current.is_none_or(|g| {
                    g.load(std::sync::atomic::Ordering::Acquire) == bundle.generation
                })
            },
        )?;
    }
    let (pixels, nonconstant) = crate::batch_jobs::presentation::sample(&device, &queue, texture)?;
    let heat_pixels = heat
        .as_ref()
        .map(|t| crate::batch_jobs::presentation::sample(&device, &queue, t).map(|(p, _)| p))
        .transpose()?;
    let [width, height] =
        crate::batch_jobs::presentation::display_size(extent.width, extent.height);
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 3);
    let range = scalar_range(&pixels, map);
    let validate = overlay.validate && map == MapKind::Albedo && heat_pixels.is_none();
    let metallic = if validate {
        metallic_samples(&device, &queue, &bundle, pixels.len())?
    } else {
        Vec::new()
    };
    let mut stats = pbr::albedo_range::AlbedoRangeStats::default();
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            bytes.extend_from_slice(&if let Some(h) = &heat_pixels {
                let v = (h[index][0] * 8.0).clamp(0.0, 1.0);
                [byte(v), byte(v * v * 0.5), 0]
            } else if validate {
                let metal = metallic.get(index).copied().unwrap_or(0.0);
                validated_rgb(pixels[index], metal, &mut stats)
            } else {
                display_rgb(pixels[index], map, bundle.normal_convention, range)
            });
        }
    }
    Ok(Presentation {
        image: egui::ColorImage::from_rgb([width as usize, height as usize], &bytes),
        metrics: diagnostic,
        saved: save.map(Path::to_path_buf),
        nonconstant,
        validation: validate.then_some(stats),
    })
}

#[cfg(test)]
pub(crate) fn save_png(
    path: &Path,
    extent: Extent,
    map: MapKind,
    convention: Option<NormalConvention>,
    pixels: &[[f32; 4]],
    current: impl Fn() -> bool,
) -> Result<(), String> {
    let encoded = if map == MapKind::Height {
        texelith_io::encode_height_png(
            extent.width,
            extent.height,
            &pixels
                .iter()
                .map(|p| (p[0].clamp(0.0, 1.0) * 65535.0).round() as u16)
                .collect::<Vec<_>>(),
        )
    } else if matches!(map, MapKind::Albedo | MapKind::Normal) {
        let values: Vec<u8> = pixels
            .iter()
            .flat_map(|p| rgb(*p, map, convention))
            .collect();
        texelith_io::encoders::encode_png8(
            extent.width,
            extent.height,
            texelith_io::encoders::PngChannels::Rgb,
            if map == MapKind::Albedo {
                texelith_io::encoders::PngColorIntent::Srgb
            } else {
                texelith_io::encoders::PngColorIntent::Linear
            },
            &values,
        )
    } else {
        texelith_io::encoders::encode_png8(
            extent.width,
            extent.height,
            texelith_io::encoders::PngChannels::Scalar,
            texelith_io::encoders::PngColorIntent::Linear,
            &pixels.iter().map(|p| byte(p[0])).collect::<Vec<_>>(),
        )
    }
    .map_err(|e| e.to_string())?;
    texelith_io::publish_png_if_current(path, &encoded, current).map_err(|e| e.to_string())
}

#[cfg(test)]
mod validator_tests {
    use super::*;

    #[test]
    fn validator_marks_only_out_of_range_albedo_and_counts_it() {
        let mut stats = pbr::albedo_range::AlbedoRangeStats::default();
        let grey = [0.2, 0.2, 0.2, 1.0];
        assert_eq!(
            validated_rgb(grey, 0.0, &mut stats),
            rgb(grey, MapKind::Albedo, None)
        );
        // Blown white is marked red, black blue, a dark metal orange.
        let white = validated_rgb([1.0; 4], 0.0, &mut stats);
        assert!(white[0] > 240 && white[1] < 100, "{white:?}");
        let black = validated_rgb([0.0, 0.0, 0.0, 1.0], 0.0, &mut stats);
        assert!(black[2] > 190 && black[0] < 60, "{black:?}");
        let metal = validated_rgb(grey, 1.0, &mut stats);
        assert!(metal[0] > 200 && metal[2] < 80, "{metal:?}");
        assert_eq!(stats.total, 4);
        assert_eq!(
            (stats.too_bright, stats.too_dark, stats.metal_too_dark),
            (1, 1, 1)
        );
    }
}
