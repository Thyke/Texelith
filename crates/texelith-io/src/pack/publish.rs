//! Encode packed outputs, name them, and publish each set as one transaction
//! that never overwrites sources. Profiles are saved as versioned JSON.
use super::process::PackedImage;
use crate::{
    IoError,
    encoders::{
        DdsFormat, Ktx2Format, PngChannels, PngColorIntent, encode_dds, encode_exr_float,
        encode_ktx2, encode_png8, encode_png16, encode_tga8, encode_tiff8, encode_tiff16,
    },
    export_transactions::{self as tx, ExportFile, PublishOptions, PublishOutcome},
};
use std::{
    io,
    path::{Path, PathBuf},
};
use texelith_core::pack::{
    PACK_PROFILE_VERSION, PackFormat, PackOutput, PackProfile, PackSet, ProfileError,
    expand_pack_name, resolution_token,
};

fn layout(channels: usize) -> Result<PngChannels, IoError> {
    match channels {
        1 => Ok(PngChannels::Scalar),
        3 => Ok(PngChannels::Rgb),
        4 => Ok(PngChannels::Rgba),
        _ => Err(IoError::InvalidPixels),
    }
}

/// Encode an output that is not block compressed. `levels` is the mip chain
/// for DDS/KTX2 (level 0 first); other formats write level 0 only.
pub fn encode_uncompressed(
    format: PackFormat,
    srgb: bool,
    levels: &[PackedImage],
) -> Result<Vec<u8>, IoError> {
    let base = levels.first().ok_or(IoError::InvalidPixels)?;
    let (w, h, channels) = (base.width, base.height, base.channels());
    let intent = if srgb {
        PngColorIntent::Srgb
    } else {
        PngColorIntent::Linear
    };
    match format {
        PackFormat::Png8 => encode_png8(w, h, layout(channels)?, intent, &base.interleaved_u8()),
        PackFormat::Png16 => encode_png16(w, h, layout(channels)?, intent, &base.interleaved_u16()),
        PackFormat::Tga8 => encode_tga8(w, h, layout(channels)?, &base.interleaved_u8()),
        PackFormat::Tiff8 => encode_tiff8(w, h, layout(channels)?, &base.interleaved_u8()),
        PackFormat::Tiff16 => encode_tiff16(w, h, layout(channels)?, &base.interleaved_u16()),
        PackFormat::Exr32 => {
            let values: Vec<f32> = base
                .interleaved_u16()
                .into_iter()
                .map(|v| f32::from(v) / 65535.)
                .collect();
            encode_exr_float(w, h, layout(channels)?, &values)
        }
        PackFormat::DdsRgba8 => {
            let data: Vec<Vec<u8>> = levels.iter().map(PackedImage::rgba8).collect();
            let slices: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
            encode_dds(w, h, DdsFormat::Rgba8 { srgb }, &slices)
        }
        PackFormat::Ktx2 => {
            let (format, data): (_, Vec<Vec<u8>>) = match channels {
                1 => (
                    Ktx2Format::R8,
                    levels.iter().map(PackedImage::interleaved_u8).collect(),
                ),
                2 => (
                    Ktx2Format::Rg8,
                    levels.iter().map(PackedImage::interleaved_u8).collect(),
                ),
                _ => (
                    Ktx2Format::Rgba8 { srgb },
                    levels.iter().map(PackedImage::rgba8).collect(),
                ),
            };
            let slices: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
            encode_ktx2(w, h, format, &slices)
        }
        _ => Err(IoError::UnsupportedFormat),
    }
}

/// Wrap block-compressed levels with linear transfer metadata.
pub fn encode_blocks(
    format: PackFormat,
    width: u32,
    height: u32,
    levels: &[Vec<u8>],
) -> Result<Vec<u8>, IoError> {
    encode_blocks_with_transfer(format, false, width, height, levels)
}

/// Wrap independently encoded mip levels, largest first.
pub fn encode_blocks_with_transfer(
    format: PackFormat,
    srgb: bool,
    width: u32,
    height: u32,
    levels: &[Vec<u8>],
) -> Result<Vec<u8>, IoError> {
    let slices: Vec<&[u8]> = levels.iter().map(Vec::as_slice).collect();
    match format {
        PackFormat::DdsBc1 => encode_dds(width, height, DdsFormat::Bc1 { srgb }, &slices),
        PackFormat::DdsBc3 => encode_dds(width, height, DdsFormat::Bc3 { srgb }, &slices),
        PackFormat::DdsBc4 => encode_dds(width, height, DdsFormat::Bc4, &slices),
        PackFormat::DdsBc5 => encode_dds(width, height, DdsFormat::Bc5, &slices),
        PackFormat::DdsBc7 => encode_dds(width, height, DdsFormat::Bc7 { srgb }, &slices),
        PackFormat::Ktx2Bc1 => encode_ktx2(width, height, Ktx2Format::Bc1 { srgb }, &slices),
        PackFormat::Ktx2Bc3 => encode_ktx2(width, height, Ktx2Format::Bc3 { srgb }, &slices),
        PackFormat::Ktx2Bc4 => encode_ktx2(width, height, Ktx2Format::Bc4, &slices),
        PackFormat::Ktx2Bc5 => encode_ktx2(width, height, Ktx2Format::Bc5, &slices),
        PackFormat::Ktx2Bc7 => encode_ktx2(width, height, Ktx2Format::Bc7 { srgb }, &slices),
        PackFormat::Ktx2Astc4x4 => {
            encode_ktx2(width, height, Ktx2Format::Astc4x4 { srgb }, &slices)
        }
        PackFormat::Ktx2Astc6x6 => {
            encode_ktx2(width, height, Ktx2Format::Astc6x6 { srgb }, &slices)
        }
        PackFormat::Ktx2Astc8x8 => {
            encode_ktx2(width, height, Ktx2Format::Astc8x8 { srgb }, &slices)
        }
        _ => Err(IoError::UnsupportedFormat),
    }
}

/// The file name an output of `set` is written as at `extent`.
pub fn pack_file_name(
    profile: &PackProfile,
    set: &PackSet,
    output: &PackOutput,
    extent: [u32; 2],
) -> Result<String, ProfileError> {
    let stem = expand_pack_name(
        &profile.naming,
        &set.name,
        &output.suffix,
        &resolution_token(extent),
    )?;
    Ok(format!("{stem}.{}", output.format.extension()))
}

/// The folder a set is published as: `<output folder>/<set name>`, with
/// characters a folder name cannot hold replaced.
pub fn pack_set_destination(output_folder: &Path, set: &PackSet) -> PathBuf {
    let mut name: String = set
        .name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    while name.ends_with(['.', ' ']) {
        name.pop();
    }
    if tx::validate_file_names(&[&name]).is_err() {
        name = format!("set_{name}");
        if tx::validate_file_names(&[&name]).is_err() {
            name = "set".into();
        }
    }
    output_folder.join(name)
}

fn canonical(path: &Path) -> io::Result<PathBuf> {
    match path.canonicalize() {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or(error)?;
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;
            Ok(canonical(parent)?.join(name))
        }
        Err(error) => Err(error),
    }
}

/// Refuse a destination folder that holds any of the set's sources, so a
/// replacement can never move or delete them.
pub fn check_pack_destination(destination: &Path, set: &PackSet) -> io::Result<()> {
    let destination = canonical(destination)?;
    for file in &set.files {
        let source = canonical(&file.path)?;
        if source.starts_with(&destination) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the output folder for this set contains its source files; choose another output folder",
            ));
        }
    }
    Ok(())
}

/// Publish one set's files into `destination` through the export transaction:
/// staged, flushed and renamed into place, rolled back on any failure. An
/// existing folder is replaced only when `replace` is true.
pub fn publish_pack_set<E>(
    destination: &Path,
    set: &PackSet,
    names: &[String],
    replace: bool,
    mut encode: E,
) -> io::Result<PublishOutcome>
where
    E: FnMut(usize, &mut dyn io::Write) -> io::Result<()>,
{
    check_pack_destination(destination, set)?;
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let files: Vec<ExportFile> = names.iter().map(ExportFile::new).collect();
    tx::publish_set(
        destination,
        &files,
        PublishOptions {
            collision: if replace {
                tx::CollisionPolicy::Replace
            } else {
                tx::CollisionPolicy::NoOverwrite
            },
            max_file_bytes: 1024 * 1024 * 1024,
        },
        |file, writer| {
            let index = files
                .iter()
                .position(|candidate| candidate.name() == file.name())
                .ok_or_else(|| io::Error::other("unknown file"))?;
            encode(index, writer)
        },
        |_| Ok(()),
    )
}

pub fn pack_profile_json(profile: &PackProfile) -> String {
    serde_json::to_string_pretty(profile).expect("pack profiles serialize")
}

/// Parse a saved profile, refusing newer versions and invalid settings.
pub fn parse_pack_profile(json: &str) -> Result<PackProfile, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or("missing profile version")?;
    if version == 0 || version > u64::from(PACK_PROFILE_VERSION) {
        return Err(ProfileError::Version.to_string());
    }
    let profile: PackProfile = serde_json::from_value(value).map_err(|e| e.to_string())?;
    profile.validate().map_err(|e| e.to_string())?;
    Ok(profile)
}

/// Write the profile atomically (temporary file, then rename over).
pub fn save_pack_profile(path: &Path, profile: &PackProfile) -> Result<(), IoError> {
    crate::write_png(path, pack_profile_json(profile).as_bytes(), true)
}

pub fn load_pack_profile(path: &Path) -> Result<PackProfile, String> {
    let bytes = crate::read_limited(path, 4 * 1024 * 1024).map_err(|e| e.to_string())?;
    parse_pack_profile(&String::from_utf8_lossy(&bytes))
}
