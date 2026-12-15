//! Build an output's channels from a set's source maps: gloss conversion,
//! normal Y flip, defaults, high-quality resize and mip chains.
use super::decode::{PackImage, decode_pack_image};
use crate::{IoError, material_set::reduce};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};
use texelith_core::{
    Component,
    pack::{PackMap, PackOutput, PackProfile, PackSet, PackSource, SourceTap, mip_extents},
};

/// Planar 16-bit channels in RGBA order.
#[derive(Clone, Debug, PartialEq)]
pub struct PackedImage {
    pub width: u32,
    pub height: u32,
    pub planes: Vec<Vec<u16>>,
}

static SRGB_TO_LINEAR: LazyLock<Vec<f64>> = LazyLock::new(|| {
    (0..=u16::MAX)
        .map(|code| {
            let v = f64::from(code) / 65535.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect()
});

fn linear_to_srgb_code(v: f64) -> u16 {
    let v = v.clamp(0., 1.);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (s * 65535.).round() as u16
}

/// Area-integrating resample (the material-set downsample). Colour channels
/// are averaged in linear light.
pub fn resize_plane(plane: Vec<u16>, from: [u32; 2], to: [u32; 2], color: bool) -> Vec<u16> {
    if from == to {
        return plane;
    }
    if color {
        let table = &*SRGB_TO_LINEAR;
        reduce::<_, 1>(
            plane,
            from,
            to,
            |v, _| table[v as usize],
            |v, _| linear_to_srgb_code(v),
        )
    } else {
        reduce::<_, 1>(
            plane,
            from,
            to,
            |v, _| f64::from(v),
            |v, _| v.round().clamp(0., 65535.) as u16,
        )
    }
}

fn renormalize(planes: &mut [Vec<u16>]) {
    let [x, y, z, ..] = planes else {
        return;
    };
    for ((x, y), z) in x.iter_mut().zip(y.iter_mut()).zip(z.iter_mut()) {
        let v = [*x, *y, *z].map(|c| f64::from(c) / 65535. * 2. - 1.);
        let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let n = if length > 1e-6 {
            v.map(|c| c / length)
        } else {
            [0., 0., 1.]
        };
        let code = |c: f64| ((c * 0.5 + 0.5).clamp(0., 1.) * 65535.).round() as u16;
        (*x, *y, *z) = (code(n[0]), code(n[1]), code(n[2]));
    }
}

/// Which planes of an output hold sRGB colour and whether its first three
/// channels are a normal vector, for resampling and mips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaneKinds {
    pub color: Vec<bool>,
    pub normal_vector: bool,
}

impl PlaneKinds {
    pub fn of(output: &PackOutput) -> Self {
        let color = output
            .channels
            .iter()
            .map(|channel| {
                matches!(channel.source, PackSource::Map(map, c) if map.is_color() && c != Component::A)
            })
            .collect();
        let normal_vector = output.normal
            && output.channels.len() >= 3
            && output.channels[..3]
                .iter()
                .zip([Component::R, Component::G, Component::B])
                .all(|(channel, c)| channel.source == PackSource::Map(PackMap::Normal, c));
        Self {
            color,
            normal_vector,
        }
    }
}

impl PackedImage {
    pub fn channels(&self) -> usize {
        self.planes.len()
    }

    fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }

    pub fn interleaved_u16(&self) -> Vec<u16> {
        let mut out = Vec::with_capacity(self.pixels() * self.channels());
        for i in 0..self.pixels() {
            out.extend(self.planes.iter().map(|plane| plane[i]));
        }
        out
    }

    pub fn interleaved_u8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels() * self.channels());
        for i in 0..self.pixels() {
            out.extend(self.planes.iter().map(|plane| to_u8(plane[i])));
        }
        out
    }

    /// RGBA8 for uncompressed DDS/KTX2 and previews: gray repeats, a missing
    /// blue is zero and a missing alpha opaque.
    pub fn rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels() * 4);
        for i in 0..self.pixels() {
            let c = |k: usize| self.planes.get(k).map(|plane| to_u8(plane[i]));
            let rgba = match self.channels() {
                1 => {
                    let v = c(0).unwrap_or(0);
                    [v, v, v, 255]
                }
                _ => [
                    c(0).unwrap_or(0),
                    c(1).unwrap_or(0),
                    c(2).unwrap_or(0),
                    c(3).unwrap_or(255),
                ],
            };
            out.extend(rgba);
        }
        out
    }

    /// One plane as 8-bit samples (BC4 input, BC5 input with two of them).
    pub fn plane_u8(&self, index: usize) -> Vec<u8> {
        self.planes[index].iter().map(|&v| to_u8(v)).collect()
    }

    /// Resample every plane, renormalizing a normal vector afterwards.
    pub fn resized(&self, to: [u32; 2], kinds: &PlaneKinds) -> Self {
        let from = [self.width, self.height];
        let mut planes: Vec<_> = self
            .planes
            .iter()
            .zip(kinds.color.iter().chain(std::iter::repeat(&false)))
            .map(|(plane, &color)| resize_plane(plane.clone(), from, to, color))
            .collect();
        if kinds.normal_vector && from != to {
            renormalize(&mut planes);
        }
        Self {
            width: to[0],
            height: to[1],
            planes,
        }
    }

    /// Full chain with floor halving (DDS/KTX2 layout); level 0 is `self`.
    pub fn mip_chain(self, kinds: &PlaneKinds) -> Vec<Self> {
        let extents = mip_extents([self.width, self.height], true);
        let mut chain = vec![self];
        for &extent in &extents[1..] {
            let next = chain.last().unwrap().resized(extent, kinds);
            chain.push(next);
        }
        chain
    }
}

pub fn to_u8(v: u16) -> u8 {
    ((u32::from(v) * 255 + 32767) / 65535) as u8
}

/// Decoded sources of the set being processed, reused across outputs.
#[derive(Default)]
pub struct SourceCache {
    entries: Vec<(PathBuf, Arc<PackImage>)>,
}

impl SourceCache {
    pub fn get(&mut self, path: &Path) -> Result<Arc<PackImage>, IoError> {
        if let Some((_, image)) = self.entries.iter().find(|(known, _)| known == path) {
            return Ok(image.clone());
        }
        let image = Arc::new(decode_pack_image(path)?);
        self.entries.push((path.to_path_buf(), image.clone()));
        Ok(image)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Keep only the sources of `set`.
    pub fn keep(&mut self, set: &PackSet) {
        self.entries
            .retain(|(path, _)| set.files.iter().any(|file| &file.path == path));
    }
}

/// Pack one output at `extent`. Returns the image and the names of float
/// sources that had to be rescaled into 0..1.
pub fn pack_output(
    set: &PackSet,
    profile: &PackProfile,
    output: &PackOutput,
    extent: [u32; 2],
    cache: &mut SourceCache,
) -> Result<(PackedImage, Vec<String>), IoError> {
    let target = profile.normal_convention();
    let flip = set
        .normal_convention()
        .is_some_and(|source| source != target);
    let kinds = PlaneKinds::of(output);
    let pixels = extent[0] as usize * extent[1] as usize;
    let mut planes = Vec::with_capacity(output.channels.len());
    let mut notes = Vec::new();
    let mut resized_normal = false;
    for (index, channel) in output.channels.iter().enumerate() {
        let mut plane = match channel.source {
            PackSource::Constant(value) => {
                vec![(value.clamp(0., 1.) * 65535.).round() as u16; pixels]
            }
            PackSource::Map(map, component) => match set.resolve(map) {
                None => {
                    let value = map.default_value(component);
                    vec![(value * 65535.).round() as u16; pixels]
                }
                Some(source) => {
                    let file = &set.files[source.file];
                    let image = cache.get(&file.path)?;
                    if image.normalized {
                        let name = file
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        if !notes.contains(&name) {
                            notes.push(name);
                        }
                    }
                    let read = match source.tap {
                        SourceTap::Direct => component,
                        SourceTap::Gloss => Component::R,
                        SourceTap::Packed(packed) => packed,
                    };
                    let from = [image.width, image.height];
                    resized_normal |= map == PackMap::Normal && from != extent;
                    let mut plane =
                        resize_plane(image.plane(read as usize), from, extent, kinds.color[index]);
                    let gloss = source.tap == SourceTap::Gloss && profile.convert_gloss;
                    let y_flip = output.normal
                        && map == PackMap::Normal
                        && component == Component::G
                        && flip;
                    if gloss != y_flip {
                        plane.iter_mut().for_each(|v| *v = u16::MAX - *v);
                    }
                    plane
                }
            },
        };
        if channel.invert {
            plane.iter_mut().for_each(|v| *v = u16::MAX - *v);
        }
        planes.push(plane);
    }
    if kinds.normal_vector && resized_normal {
        renormalize(&mut planes);
    }
    Ok((
        PackedImage {
            width: extent[0],
            height: extent[1],
            planes,
        },
        notes,
    ))
}
