//! Bake import bridge: maps exported by external bakers (Blender, Marmoset,
//! Substance, xNormal) recognised by file-name tokens and prepared for a
//! model's mesh-map slots.
//!
//! A slot accepts an 8-bit PNG or JPEG at the document extent whose RGB holds
//! the values the built-in bake writes. A file that does not fit is converted
//! once into a digest-named PNG under the cache folder, the same way library
//! sets keep converted maps: other sizes are resampled, 16-bit and TGA files
//! become 8-bit PNG, and a tangent-space normal is turned into the object-space
//! normal the slot holds, using the model's own tangent frame.
use crate::{
    ColorIntent, IoError, MAX_ALLOC, MAX_AXIS, MAX_INPUT, convention_token, decode_with_input_cost,
    encoders::{PngChannels, PngColorIntent, encode_png8},
    read_limited, write_png,
};
use std::path::{Path, PathBuf};
use texelith_core::{Extent, ModelGeometry, NormalConvention, SurfaceProvenance};

/// Largest side accepted from an external baker (8K exports are common).
const BAKER_AXIS: u32 = 8192;
const BAKER_ALLOC: u64 = 1024 * 1024 * 1024;
const BAKER_INPUT: u64 = 320 * 1024 * 1024;
/// Image files a baker folder is scanned for.
const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "tga"];

/// What an external baker's file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BakerMap {
    /// Tangent-space normal (`normal`, `nrm`, `normal_ts`, ...).
    Normal,
    /// World- or object-space normal (`world_normal`, `wsn`, `normal_obj`).
    WorldNormal,
    Ao,
    Curvature,
    Position,
    Thickness,
    /// Colour or material ID.
    Id,
    Height,
}

impl BakerMap {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::WorldNormal,
        Self::Ao,
        Self::Curvature,
        Self::Position,
        Self::Thickness,
        Self::Id,
        Self::Height,
    ];

    /// The model mesh-map slot this map feeds, in `MeshMapSet::origins` order
    /// (normal, curvature, AO, ID). Position, thickness and height have no
    /// slot: the mesh masks bake position from the geometry, and nothing
    /// reads thickness or height on a model yet.
    pub fn slot(self) -> Option<usize> {
        match self {
            Self::Normal | Self::WorldNormal => Some(0),
            Self::Curvature => Some(1),
            Self::Ao => Some(2),
            Self::Id => Some(3),
            Self::Position | Self::Thickness | Self::Height => None,
        }
    }

    /// The baker maps that can fill `slot`.
    pub fn for_slot(slot: usize) -> &'static [Self] {
        match slot {
            0 => &[Self::WorldNormal, Self::Normal],
            1 => &[Self::Curvature],
            2 => &[Self::Ao],
            3 => &[Self::Id],
            _ => &[],
        }
    }
}

/// A recognised file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BakerMatch {
    pub map: BakerMap,
    /// The DirectX/OpenGL hint in the name, for tangent-space normals.
    pub convention: Option<NormalConvention>,
}

/// Lower-case words of a file stem, split at separators, camel-case humps and
/// letter/digit boundaries: `T_Helmet_NormalDX2` is `t helmet normal dx 2`.
fn tokens(stem: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut previous: Option<char> = None;
    for c in stem.chars() {
        if !c.is_ascii_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            previous = None;
            continue;
        }
        let split = previous.is_some_and(|p| {
            (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (p.is_ascii_alphabetic() != c.is_ascii_alphabetic())
        });
        if split && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        word.push(c.to_ascii_lowercase());
        previous = Some(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// One joined phrase (`world space normals` is `worldspacenormals`) as a map.
/// `Some(None)` marks a known map Texelith deliberately skips.
fn phrase(joined: &str) -> Option<Option<BakerMap>> {
    use BakerMap::*;
    Some(Some(match joined {
        "bentnormal" | "bentnormals" | "cavity" | "basecolor" | "albedo" | "roughness"
        | "metallic" | "opacity" | "emissive" => return Some(None),
        "worldnormal" | "worldnormals" | "worldspacenormal" | "worldspacenormals" | "wsn"
        | "wsnormal" | "wsnormals" | "normalws" | "normalsws" | "normalworld" | "objectnormal"
        | "objectnormals" | "objectspacenormal" | "objectspacenormals" | "osn" | "normalobj"
        | "normalsobj" | "objnormal" | "normalobject" | "normalos" => WorldNormal,
        "normal"
        | "normals"
        | "nrm"
        | "nor"
        | "norm"
        | "nrml"
        | "normalmap"
        | "normalts"
        | "normalsts"
        | "tsnormal"
        | "tangentnormal"
        | "tangentnormals"
        | "tangentspacenormal"
        | "tangentspacenormals"
        | "normalgl"
        | "normaldx"
        | "normalbase" => Normal,
        "ao" | "occlusion" | "ambientocclusion" | "aomap" | "mixedao" => Ao,
        "curvature" | "curv" | "curvaturemap" => Curvature,
        "position" | "positions" | "pos" | "worldposition" | "positionmap" => Position,
        "thickness" | "thick" | "thicknessmap" => Thickness,
        "id" | "ids" | "materialid" | "matid" | "colorid" | "colourid" | "objectid" | "meshid"
        | "idmap" => Id,
        "height" | "heights" | "heightmap" | "displacement" | "disp" => Height,
        _ => return None,
    }))
}

/// Recognises a baker map from its file name. The last matching phrase wins
/// (the map suffix ends most names), and a longer phrase beats the word it
/// ends with, so `world_space_normals` is a world normal, not a normal.
pub fn classify_baker_map(path: &Path) -> Option<BakerMatch> {
    let stem = path.file_stem()?.to_string_lossy();
    let words = tokens(&stem);
    let map = (0..words.len()).rev().find_map(|end| {
        (0..=end.min(3)).rev().find_map(|length| {
            let joined: String = words[end - length..=end].concat();
            phrase(&joined)
        })
    })??;
    let convention = (map == BakerMap::Normal)
        .then(|| {
            words.iter().rev().find_map(|word| match word.as_str() {
                "d3d" | "unreal" => Some(NormalConvention::DirectX),
                "ogl" | "unity" | "blender" => Some(NormalConvention::OpenGl),
                other => convention_token(other),
            })
        })
        .flatten();
    Some(BakerMatch { map, convention })
}

/// The convention a tangent-space normal map was baked with, from its pixels.
///
/// The slopes of a baked surface form a gradient field, whose mixed partial
/// derivatives agree (its curl is zero). Reading the green channel with the
/// wrong sign breaks that, so the convention with the smaller curl wins. A
/// map without mixed slopes (flat, or ridges along one axis only) cannot be
/// told apart and returns `None`.
pub fn guess_normal_convention(rgba8: &[u8], width: u32, height: u32) -> Option<NormalConvention> {
    let (w, h) = (width as usize, height as usize);
    if w < 3 || h < 3 || rgba8.len() != w * h * 4 {
        return None;
    }
    // Slopes in image axes: p = dh/dx, q = +dh/dy for OpenGL (green up).
    let slopes: Vec<Option<[f32; 2]>> = rgba8
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| {
            let [x, y, z] = [pixel[0], pixel[1], pixel[2]].map(|v| f32::from(v) / 127.5 - 1.0);
            (pixel[3] > 0 && z > 0.2).then(|| [-x / z, y / z])
        })
        .collect();
    let (mut opengl, mut directx, mut cells) = (0.0f64, 0.0f64, 0usize);
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let at = |dx: usize, dy: usize| slopes[(y + dy) * w + x + dx];
            let (Some(a), Some(b), Some(c), Some(d)) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1))
            else {
                continue;
            };
            let p_y = 0.5 * ((c[0] + d[0]) - (a[0] + b[0]));
            let q_x = 0.5 * ((b[1] + d[1]) - (a[1] + c[1]));
            // UV seams and island borders jump; cap them so they add the same
            // noise to both sums instead of deciding the result.
            opengl += f64::from((p_y - q_x).abs().min(1.0));
            directx += f64::from((p_y + q_x).abs().min(1.0));
            cells += 1;
        }
    }
    let (low, high) = (opengl.min(directx), opengl.max(directx));
    if cells == 0 || high < 1e-3 * cells as f64 || high < 1.5 * low {
        return None;
    }
    Some(if opengl < directx {
        NormalConvention::OpenGl
    } else {
        NormalConvention::DirectX
    })
}

/// One file offered by a baker drop or folder.
#[derive(Clone, Debug, PartialEq)]
pub struct BakerFile {
    pub path: PathBuf,
    pub detected: Option<BakerMatch>,
    /// Pixel size read from the header; `None` when the file is unreadable.
    pub extent: Option<Extent>,
    /// The convention guessed from a tangent-space normal's pixels.
    pub guessed: Option<NormalConvention>,
}

impl BakerFile {
    /// The convention to convert with: the name hint, then the pixels, then
    /// OpenGL (Blender, Marmoset and xNormal default to it).
    pub fn convention(&self) -> NormalConvention {
        self.detected
            .and_then(|m| m.convention)
            .or(self.guessed)
            .unwrap_or(NormalConvention::OpenGl)
    }
}

fn is_image(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// Expands dropped files and folders (one level deep) into the image files
/// they hold, recognised by name and sorted by path. A tangent-space normal's
/// convention is also guessed from its pixels, so this decodes those files:
/// call it off the UI thread.
pub fn scan_baker_inputs(paths: &[PathBuf]) -> Vec<BakerFile> {
    let mut files: Vec<PathBuf> = Vec::new();
    for path in paths {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                files.extend(
                    entries
                        .filter_map(Result::ok)
                        .map(|entry| entry.path())
                        .filter(|p| p.is_file() && is_image(p)),
                );
            }
        } else if is_image(path) {
            files.push(path.clone());
        }
    }
    files.sort();
    files.dedup();
    files
        .into_iter()
        .map(|path| {
            let detected = classify_baker_map(&path);
            let extent = image::image_dimensions(&path)
                .ok()
                .and_then(|(w, h)| Extent::new(w, h).ok());
            let guessed = detected
                .filter(|m| m.map == BakerMap::Normal && m.convention.is_none())
                .and_then(|_| decode_baker_image(&path).ok())
                .and_then(|(extent, rgba8)| {
                    guess_normal_convention(&rgba8, extent.width, extent.height)
                });
            BakerFile {
                path,
                detected,
                extent,
                guessed,
            }
        })
        .collect()
}

/// The file for each model slot (normal, curvature, AO, ID): a world normal
/// before a tangent-space one, then the first file by name.
pub fn assign_baker_files(files: &[BakerFile]) -> [Option<usize>; 4] {
    std::array::from_fn(|slot| {
        BakerMap::for_slot(slot).iter().find_map(|map| {
            files.iter().position(|file| {
                file.extent.is_some() && file.detected.map(|m| m.map) == Some(*map)
            })
        })
    })
}

/// Decodes PNG (8 or 16 bit), JPEG or TGA into raw RGBA8 without colour
/// conversion.
fn decode_baker_image(path: &Path) -> Result<(Extent, Vec<u8>), IoError> {
    decode_baker_bytes(&read_limited(path, BAKER_INPUT)?)
}

fn decode_baker_bytes(bytes: &[u8]) -> Result<(Extent, Vec<u8>), IoError> {
    let format = image::guess_format(bytes).map_err(|_| IoError::UnsupportedFormat)?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::Tga
    ) {
        return Err(IoError::UnsupportedFormat);
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(BAKER_AXIS);
    limits.max_image_height = Some(BAKER_AXIS);
    limits.max_alloc = Some(BAKER_ALLOC);
    reader.limits(limits);
    let image = reader.decode()?.into_rgba8();
    let extent = Extent::new(image.width(), image.height())
        .map_err(|_| IoError::LimitExceeded { reason: "extent" })?;
    Ok((extent, image.into_raw()))
}

/// A map ready for a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedMeshMap {
    /// The file to link: the original, or a converted copy in the cache.
    pub path: PathBuf,
    /// The source file's pixel size.
    pub source: Extent,
    /// The source size differed from the document extent.
    pub resampled: bool,
}

/// Prepares `path` for the slot that `map` feeds at `extent`. The original is
/// returned when the slot can read it as is (8-bit PNG or JPEG at the extent,
/// and not a tangent-space normal); otherwise the converted PNG is written
/// once to `<cache>/mesh-maps/<digest>.png`. A tangent-space normal needs the
/// model `geometry` to become object space. ID maps resample with nearest
/// neighbour so their colours stay exact.
pub fn prepare_baker_map(
    path: &Path,
    map: BakerMap,
    convention: NormalConvention,
    extent: Extent,
    geometry: Option<&ModelGeometry>,
    cache: Option<&Path>,
) -> Result<PreparedMeshMap, IoError> {
    let bytes = read_limited(path, BAKER_INPUT)?;
    let direct = (bytes.len() as u64) <= MAX_INPUT
        && decode_with_input_cost(
            &bytes,
            ColorIntent::LinearHeight,
            MAX_ALLOC,
            bytes.len() as u64,
            MAX_AXIS,
        )
        .is_ok();
    let (source, rgba8) = decode_baker_bytes(&bytes)?;
    let resampled = source != extent;
    let tangent = map == BakerMap::Normal;
    if direct && !resampled && !tangent {
        return Ok(PreparedMeshMap {
            path: path.to_owned(),
            source,
            resampled,
        });
    }
    let geometry_hash = match (tangent, geometry) {
        (true, Some(geometry)) => geometry.content_hash(),
        (true, None) => {
            return Err(std::io::Error::other("A tangent-space normal needs the model").into());
        }
        (false, _) => [0; 32],
    };
    let layout = [
        map as u8,
        u8::from(convention == NormalConvention::DirectX),
        0,
        0,
    ];
    let digest = SurfaceProvenance::digest([
        b"texelith-baker-map-v1".as_slice(),
        &layout,
        &extent.width.to_le_bytes(),
        &extent.height.to_le_bytes(),
        &geometry_hash,
        &bytes,
    ]);
    let key: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let destination = cache
        .ok_or_else(|| std::io::Error::other("No cache folder for converted mesh maps"))?
        .join("mesh-maps")
        .join(format!("{key}.png"));
    if !destination.is_file() {
        let mut pixels = resample(&rgba8, source, extent, map == BakerMap::Id);
        match (map, geometry) {
            (BakerMap::Normal, Some(geometry)) => {
                pixels = tangent_to_object(&pixels, extent, convention, geometry);
            }
            (BakerMap::WorldNormal, _) => renormalize(&mut pixels),
            _ => {}
        }
        let rgb: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let png = encode_png8(
            extent.width,
            extent.height,
            PngChannels::Rgb,
            PngColorIntent::Linear,
            &rgb,
        )?;
        std::fs::create_dir_all(destination.parent().expect("cache folder"))?;
        match write_png(&destination, &png, false) {
            Ok(()) | Err(IoError::DestinationExists) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(PreparedMeshMap {
        path: destination,
        source,
        resampled,
    })
}

/// Bilinear resample with texel centres aligned, or nearest for ID colours.
fn resample(rgba8: &[u8], from: Extent, to: Extent, nearest: bool) -> Vec<u8> {
    if from == to {
        return rgba8.to_vec();
    }
    let buffer =
        image::RgbaImage::from_raw(from.width, from.height, rgba8.to_vec()).expect("decoded size");
    let filter = if nearest {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Triangle
    };
    image::imageops::resize(&buffer, to.width, to.height, filter).into_raw()
}

fn decode_vector(pixel: &[u8]) -> [f32; 3] {
    [pixel[0], pixel[1], pixel[2]].map(|v| f32::from(v) / 127.5 - 1.0)
}

fn encode_vector(v: [f32; 3]) -> [u8; 3] {
    let n = normalize(v);
    n.map(|c| ((c * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length < 1e-8 {
        [0.0, 0.0, 1.0]
    } else {
        v.map(|c| c / length)
    }
}

fn renormalize(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [r, g, b] = encode_vector(decode_vector(pixel));
        pixel[..3].copy_from_slice(&[r, g, b]);
    }
}

/// Turns a tangent-space normal map into the object-space normal the model's
/// normal slot holds. Each texel covered by a UV triangle uses that triangle's
/// interpolated frame, `n = x·T + y·B + z·N` with `B = cross(N, T)·w`, the
/// same frame the material shaders use. Uncovered texels take the nearest
/// covered value over a few texels, so slight rasterisation differences at
/// island borders still read converted data.
fn tangent_to_object(
    pixels: &[u8],
    extent: Extent,
    convention: NormalConvention,
    geometry: &ModelGeometry,
) -> Vec<u8> {
    let (w, h) = (extent.width as usize, extent.height as usize);
    let mesh = &geometry.mesh;
    let mut out = pixels.to_vec();
    let mut covered = vec![false; w * h];
    let green = if convention == NormalConvention::DirectX {
        -1.0
    } else {
        1.0
    };
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| &mesh.vertices[i as usize]);
        let uv = [a.uv, b.uv, c.uv].map(|[u, v]| [u * w as f32, v * h as f32]);
        let area = edge(uv[0], uv[1], uv[2]);
        if area.abs() < 1e-12 {
            continue;
        }
        let min = |i: usize| uv.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min);
        let max = |i: usize| uv.iter().map(|p| p[i]).fold(f32::NEG_INFINITY, f32::max);
        let x0 = (min(0).floor().max(0.0)) as usize;
        let y0 = (min(1).floor().max(0.0)) as usize;
        let x1 = (max(0).ceil() as usize).min(w);
        let y1 = (max(1).ceil() as usize).min(h);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let weights = [
                    edge(uv[1], uv[2], p) / area,
                    edge(uv[2], uv[0], p) / area,
                    edge(uv[0], uv[1], p) / area,
                ];
                if weights.iter().any(|&weight| weight < -1e-4) {
                    continue;
                }
                let mix = |values: [[f32; 3]; 3]| -> [f32; 3] {
                    std::array::from_fn(|i| {
                        values[0][i] * weights[0]
                            + values[1][i] * weights[1]
                            + values[2][i] * weights[2]
                    })
                };
                let n = normalize(mix([a.normal, b.normal, c.normal]));
                let t = mix([a.tangent, b.tangent, c.tangent].map(|t| [t[0], t[1], t[2]]));
                let t = normalize(sub(t, scale(n, dot(n, t))));
                let sign = if a.tangent[3] < 0.0 { -1.0 } else { 1.0 };
                let bitangent = scale(cross(n, t), sign);
                let index = y * w + x;
                let [tx, ty, tz] = decode_vector(&pixels[4 * index..4 * index + 4]);
                let object: [f32; 3] =
                    std::array::from_fn(|i| tx * t[i] + green * ty * bitangent[i] + tz * n[i]);
                out[4 * index..4 * index + 3].copy_from_slice(&encode_vector(object));
                covered[index] = true;
            }
        }
    }
    for _ in 0..3 {
        let previous = covered.clone();
        for y in 0..h {
            for x in 0..w {
                if previous[y * w + x] {
                    continue;
                }
                let neighbour = [(0isize, -1isize), (-1, 0), (1, 0), (0, 1)]
                    .into_iter()
                    .filter_map(|(dx, dy)| {
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        (nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h)
                            .then(|| ny as usize * w + nx as usize)
                    })
                    .find(|&i| previous[i]);
                if let Some(source) = neighbour {
                    let index = y * w + x;
                    let value: [u8; 3] = out[4 * source..4 * source + 3].try_into().unwrap();
                    out[4 * index..4 * index + 3].copy_from_slice(&value);
                    covered[index] = true;
                }
            }
        }
    }
    out
}

fn edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests;
