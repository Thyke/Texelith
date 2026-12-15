//! GPU texture containers: DX10 DDS and KTX2 (our own writers), plus header
//! readers used by tests and tools to check what was written.
use super::pixels;
use crate::IoError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DdsFormat {
    Rgba8 { srgb: bool },
    Bc1 { srgb: bool },
    Bc3 { srgb: bool },
    Bc4,
    Bc5,
    Bc7 { srgb: bool },
}

impl DdsFormat {
    pub const fn dxgi(self) -> u32 {
        match self {
            Self::Rgba8 { srgb: false } => 28,
            Self::Rgba8 { srgb: true } => 29,
            Self::Bc1 { srgb: false } => 71,
            Self::Bc1 { srgb: true } => 72,
            Self::Bc3 { srgb: false } => 77,
            Self::Bc3 { srgb: true } => 78,
            Self::Bc4 => 80,
            Self::Bc5 => 83,
            Self::Bc7 { srgb: false } => 98,
            Self::Bc7 { srgb: true } => 99,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ktx2Format {
    R8,
    Rg8,
    Rgba8 { srgb: bool },
    Bc1 { srgb: bool },
    Bc3 { srgb: bool },
    Bc4,
    Bc5,
    Bc7 { srgb: bool },
    Astc4x4 { srgb: bool },
    Astc6x6 { srgb: bool },
    Astc8x8 { srgb: bool },
}

impl Ktx2Format {
    pub const fn vk_format(self) -> u32 {
        match self {
            Self::R8 => 9,
            Self::Rg8 => 16,
            Self::Rgba8 { srgb: false } => 37,
            Self::Rgba8 { srgb: true } => 43,
            Self::Bc1 { srgb: false } => 131,
            Self::Bc1 { srgb: true } => 132,
            Self::Bc3 { srgb: false } => 137,
            Self::Bc3 { srgb: true } => 138,
            Self::Bc4 => 139,
            Self::Bc5 => 141,
            Self::Bc7 { srgb: false } => 145,
            Self::Bc7 { srgb: true } => 146,
            Self::Astc4x4 { srgb: false } => 157,
            Self::Astc4x4 { srgb: true } => 158,
            Self::Astc6x6 { srgb: false } => 165,
            Self::Astc6x6 { srgb: true } => 166,
            Self::Astc8x8 { srgb: false } => 171,
            Self::Astc8x8 { srgb: true } => 172,
        }
    }

    const fn srgb(self) -> bool {
        match self {
            Self::Rgba8 { srgb }
            | Self::Bc1 { srgb }
            | Self::Bc3 { srgb }
            | Self::Bc7 { srgb }
            | Self::Astc4x4 { srgb }
            | Self::Astc6x6 { srgb }
            | Self::Astc8x8 { srgb } => srgb,
            _ => false,
        }
    }
}

/// Bytes per block. Uncompressed texels have a block edge of one.
#[derive(Clone, Copy)]
struct Texel {
    bytes: usize,
    edge: u32,
}

impl Texel {
    fn level_len(self, width: u32, height: u32) -> Option<usize> {
        let w = width.div_ceil(self.edge) as usize;
        let h = height.div_ceil(self.edge) as usize;
        w.checked_mul(h)?.checked_mul(self.bytes)
    }
}

fn dds_texel(format: DdsFormat) -> Texel {
    match format {
        DdsFormat::Rgba8 { .. } => Texel { bytes: 4, edge: 1 },
        DdsFormat::Bc1 { .. } | DdsFormat::Bc4 => Texel { bytes: 8, edge: 4 },
        DdsFormat::Bc3 { .. } | DdsFormat::Bc5 | DdsFormat::Bc7 { .. } => {
            Texel { bytes: 16, edge: 4 }
        }
    }
}

fn ktx2_texel(format: Ktx2Format) -> Texel {
    match format {
        Ktx2Format::R8 => Texel { bytes: 1, edge: 1 },
        Ktx2Format::Rg8 => Texel { bytes: 2, edge: 1 },
        Ktx2Format::Rgba8 { .. } => Texel { bytes: 4, edge: 1 },
        Ktx2Format::Bc1 { .. } | Ktx2Format::Bc4 => Texel { bytes: 8, edge: 4 },
        Ktx2Format::Bc3 { .. }
        | Ktx2Format::Bc5
        | Ktx2Format::Bc7 { .. }
        | Ktx2Format::Astc4x4 { .. } => Texel { bytes: 16, edge: 4 },
        Ktx2Format::Astc6x6 { .. } => Texel { bytes: 16, edge: 6 },
        Ktx2Format::Astc8x8 { .. } => Texel { bytes: 16, edge: 8 },
    }
}

/// Check a floor-halved mip chain and return its total byte length.
fn check_levels(width: u32, height: u32, texel: Texel, levels: &[&[u8]]) -> Result<usize, IoError> {
    pixels(width, height, 1)?;
    let max = 32 - width.max(height).leading_zeros();
    if levels.is_empty() || levels.len() > max as usize {
        return Err(IoError::InvalidPixels);
    }
    let mut total = 0usize;
    for (level, data) in levels.iter().enumerate() {
        let w = (width >> level).max(1);
        let h = (height >> level).max(1);
        let expected = texel.level_len(w, h).ok_or(IoError::InvalidPixels)?;
        if data.len() != expected {
            return Err(IoError::InvalidPixels);
        }
        total = total.checked_add(expected).ok_or(IoError::InvalidPixels)?;
    }
    Ok(total)
}

/// A DX10 DDS texture with a contiguous mip chain (level 0 first).
pub fn encode_dds(
    width: u32,
    height: u32,
    format: DdsFormat,
    levels: &[&[u8]],
) -> Result<Vec<u8>, IoError> {
    let texel = dds_texel(format);
    let size = check_levels(width, height, texel, levels)?;
    let mips = levels.len() > 1;
    let mut out = vec![0u8; 148];
    out[..4].copy_from_slice(b"DDS ");
    let mut set =
        |offset: usize, value: u32| out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    set(4, 124);
    // CAPS | HEIGHT | WIDTH | PIXELFORMAT, plus LINEARSIZE (blocks) or PITCH.
    let compressed = texel.edge > 1;
    let size_flag = if compressed { 0x80000 } else { 0x8 };
    set(8, 0x1007 | size_flag | if mips { 0x20000 } else { 0 });
    set(12, height);
    set(16, width);
    let pitch_or_size = if compressed {
        levels[0].len()
    } else {
        width as usize * texel.bytes
    };
    set(20, pitch_or_size as u32);
    set(28, levels.len() as u32);
    set(76, 32);
    set(80, 4);
    set(84, u32::from_le_bytes(*b"DX10"));
    set(108, 0x1000 | if mips { 0x400008 } else { 0 });
    set(128, format.dxgi());
    set(132, 3);
    set(140, 1);
    if matches!(format, DdsFormat::Bc1 { .. }) {
        set(144, 3); // DDS_ALPHA_MODE_OPAQUE
    }
    out.reserve_exact(size);
    for level in levels {
        out.extend_from_slice(level);
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DdsInfo {
    pub width: u32,
    pub height: u32,
    pub flags: u32,
    pub pitch_or_linear_size: u32,
    pub mip_count: u32,
    pub dxgi_format: u32,
    pub caps: u32,
    /// Byte offset of each level's data, level 0 first.
    pub level_offsets: Vec<usize>,
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, IoError> {
    bytes
        .get(offset..offset + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .ok_or(IoError::InvalidPixels)
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, IoError> {
    bytes
        .get(offset..offset + 8)
        .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
        .ok_or(IoError::InvalidPixels)
}

/// Read a DX10 DDS header written by [`encode_dds`] and check its data length.
pub fn read_dds_info(bytes: &[u8]) -> Result<DdsInfo, IoError> {
    if bytes.get(..4) != Some(b"DDS ") || read_u32(bytes, 4)? != 124 || read_u32(bytes, 76)? != 32 {
        return Err(IoError::UnsupportedFormat);
    }
    if read_u32(bytes, 84)? != u32::from_le_bytes(*b"DX10") {
        return Err(IoError::UnsupportedFormat);
    }
    let dxgi_format = read_u32(bytes, 128)?;
    let format = match dxgi_format {
        28 => DdsFormat::Rgba8 { srgb: false },
        29 => DdsFormat::Rgba8 { srgb: true },
        71 | 72 => DdsFormat::Bc1 {
            srgb: dxgi_format == 72,
        },
        77 | 78 => DdsFormat::Bc3 {
            srgb: dxgi_format == 78,
        },
        80 => DdsFormat::Bc4,
        83 => DdsFormat::Bc5,
        98 | 99 => DdsFormat::Bc7 {
            srgb: dxgi_format == 99,
        },
        _ => return Err(IoError::UnsupportedFormat),
    };
    let width = read_u32(bytes, 16)?;
    let height = read_u32(bytes, 12)?;
    let mip_count = read_u32(bytes, 28)?.max(1);
    pixels(width, height, 1)?;
    if mip_count > 32 - width.max(height).leading_zeros() {
        return Err(IoError::InvalidPixels);
    }
    let texel = dds_texel(format);
    let mut offset = 148;
    let mut level_offsets = Vec::new();
    for level in 0..mip_count {
        let len = texel
            .level_len((width >> level).max(1), (height >> level).max(1))
            .ok_or(IoError::InvalidPixels)?;
        level_offsets.push(offset);
        offset += len;
    }
    if offset != bytes.len() {
        return Err(IoError::InvalidPixels);
    }
    Ok(DdsInfo {
        width,
        height,
        flags: read_u32(bytes, 8)?,
        pitch_or_linear_size: read_u32(bytes, 20)?,
        mip_count,
        dxgi_format,
        caps: read_u32(bytes, 108)?,
        level_offsets,
    })
}

const KTX2_IDENTIFIER: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

/// Khronos Data Format basic descriptor block for `format`.
fn ktx2_dfd(format: Ktx2Format) -> Vec<u8> {
    /// Channel id (with qualifier bits), bit offset, bit length, lower, upper.
    type Sample = (u8, u16, u8, u32, u32);
    let (model, block, plane_bytes, samples): (u32, [u8; 4], u32, Vec<Sample>) = match format {
        Ktx2Format::R8 => (1, [0; 4], 1, vec![(0, 0, 8, 0, 255)]),
        Ktx2Format::Rg8 => (1, [0; 4], 2, vec![(0, 0, 8, 0, 255), (1, 8, 8, 0, 255)]),
        Ktx2Format::Rgba8 { srgb } => (
            1,
            [0; 4],
            4,
            vec![
                (0, 0, 8, 0, 255),
                (1, 8, 8, 0, 255),
                (2, 16, 8, 0, 255),
                // Alpha stays linear in an sRGB texture.
                (15 | if srgb { 0x10 } else { 0 }, 24, 8, 0, 255),
            ],
        ),
        Ktx2Format::Bc1 { .. } => (128, [3, 3, 0, 0], 8, vec![(0, 0, 64, 0, u32::MAX)]),
        Ktx2Format::Bc3 { srgb } => (
            130,
            [3, 3, 0, 0],
            16,
            vec![
                (15 | if srgb { 0x10 } else { 0 }, 0, 64, 0, u32::MAX),
                (0, 64, 64, 0, u32::MAX),
            ],
        ),
        // KHR_DF_MODEL_BC4 / BC5: one 64-bit sample per channel block.
        Ktx2Format::Bc4 => (131, [3, 3, 0, 0], 8, vec![(0, 0, 64, 0, u32::MAX)]),
        Ktx2Format::Bc5 => (
            132,
            [3, 3, 0, 0],
            16,
            vec![(0, 0, 64, 0, u32::MAX), (1, 64, 64, 0, u32::MAX)],
        ),
        Ktx2Format::Bc7 { .. } => (134, [3, 3, 0, 0], 16, vec![(0, 0, 128, 0, u32::MAX)]),
        Ktx2Format::Astc4x4 { .. } | Ktx2Format::Astc6x6 { .. } | Ktx2Format::Astc8x8 { .. } => {
            let edge = ktx2_texel(format).edge as u8 - 1;
            (162, [edge, edge, 0, 0], 16, vec![(0, 0, 128, 0, u32::MAX)])
        }
    };
    let transfer = if format.srgb() { 2 } else { 1 };
    let block_size = 24 + 16 * samples.len() as u32;
    let mut out = Vec::with_capacity(4 + block_size as usize);
    let mut push = |value: u32| out.extend_from_slice(&value.to_le_bytes());
    push(4 + block_size);
    push(0); // vendor 0 (Khronos), descriptor type 0 (basic)
    push(2 | (block_size << 16)); // version 1.3
    push(model | (1 << 8) | (transfer << 16)); // BT.709 primaries, straight alpha
    push(u32::from_le_bytes(block));
    push(plane_bytes);
    push(0);
    for (channel, offset, bits, lower, upper) in samples {
        push(u32::from(offset) | (u32::from(bits - 1) << 16) | (u32::from(channel) << 24));
        push(0);
        push(lower);
        push(upper);
    }
    out
}

fn align(value: usize, to: usize) -> usize {
    value.div_ceil(to) * to
}

fn lcm4(texel: Texel) -> usize {
    match texel.bytes {
        8 => 8,
        16 => 16,
        _ => 4,
    }
}

/// A KTX2 texture without supercompression. Levels are given largest first
/// and stored smallest first, each aligned to lcm(texel block size, 4).
pub fn encode_ktx2(
    width: u32,
    height: u32,
    format: Ktx2Format,
    levels: &[&[u8]],
) -> Result<Vec<u8>, IoError> {
    let texel = ktx2_texel(format);
    check_levels(width, height, texel, levels)?;
    let alignment = lcm4(texel);
    let dfd = ktx2_dfd(format);
    let writer = b"KTXwriter\0Texelith\0";
    let mut kvd = (writer.len() as u32).to_le_bytes().to_vec();
    kvd.extend_from_slice(writer);
    kvd.resize(align(kvd.len(), 4), 0);
    let index_end = 80 + 24 * levels.len();
    let dfd_offset = index_end;
    let kvd_offset = dfd_offset + dfd.len();
    let mut cursor = kvd_offset + kvd.len();
    let mut offsets = vec![0usize; levels.len()];
    for level in (0..levels.len()).rev() {
        cursor = align(cursor, alignment);
        offsets[level] = cursor;
        cursor += levels[level].len();
    }
    let mut out = Vec::with_capacity(cursor);
    out.extend_from_slice(&KTX2_IDENTIFIER);
    for value in [
        format.vk_format(),
        1, // typeSize
        width,
        height,
        0, // pixelDepth
        0, // layerCount
        1, // faceCount
        levels.len() as u32,
        0, // supercompressionScheme
        dfd_offset as u32,
        dfd.len() as u32,
        kvd_offset as u32,
        kvd.len() as u32,
    ] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&0u64.to_le_bytes()); // sgdByteOffset
    out.extend_from_slice(&0u64.to_le_bytes()); // sgdByteLength
    for (level, data) in levels.iter().enumerate() {
        for value in [offsets[level], data.len(), data.len()] {
            out.extend_from_slice(&(value as u64).to_le_bytes());
        }
    }
    out.extend_from_slice(&dfd);
    out.extend_from_slice(&kvd);
    for level in (0..levels.len()).rev() {
        out.resize(offsets[level], 0);
        out.extend_from_slice(levels[level]);
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ktx2Level {
    pub offset: u64,
    pub length: u64,
    pub uncompressed_length: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ktx2Info {
    pub vk_format: u32,
    pub type_size: u32,
    pub width: u32,
    pub height: u32,
    pub level_count: u32,
    pub supercompression: u32,
    pub dfd: Vec<u8>,
    pub key_values: Vec<(String, Vec<u8>)>,
    pub levels: Vec<Ktx2Level>,
}

/// Parse and validate a KTX2 header, level index, DFD and key/value data:
/// levels in range, aligned, non-overlapping, smallest stored first, with the
/// byte length the format and extent require.
pub fn read_ktx2_info(bytes: &[u8]) -> Result<Ktx2Info, IoError> {
    if bytes.get(..12) != Some(&KTX2_IDENTIFIER[..]) {
        return Err(IoError::UnsupportedFormat);
    }
    let field = |index: usize| read_u32(bytes, 12 + 4 * index);
    let vk_format = field(0)?;
    let format = match vk_format {
        9 => Ktx2Format::R8,
        16 => Ktx2Format::Rg8,
        37 => Ktx2Format::Rgba8 { srgb: false },
        43 => Ktx2Format::Rgba8 { srgb: true },
        131 | 132 => Ktx2Format::Bc1 {
            srgb: vk_format == 132,
        },
        137 | 138 => Ktx2Format::Bc3 {
            srgb: vk_format == 138,
        },
        139 => Ktx2Format::Bc4,
        141 => Ktx2Format::Bc5,
        145 | 146 => Ktx2Format::Bc7 {
            srgb: vk_format == 146,
        },
        157 | 158 => Ktx2Format::Astc4x4 {
            srgb: vk_format == 158,
        },
        165 | 166 => Ktx2Format::Astc6x6 {
            srgb: vk_format == 166,
        },
        171 | 172 => Ktx2Format::Astc8x8 {
            srgb: vk_format == 172,
        },
        _ => return Err(IoError::UnsupportedFormat),
    };
    let (type_size, width, height) = (field(1)?, field(2)?, field(3)?);
    let level_count = field(7)?;
    pixels(width, height, 1)?;
    if level_count > 32 - width.max(height).leading_zeros() {
        return Err(IoError::InvalidPixels);
    }
    let supercompression = field(8)?;
    if field(4)? != 0 || field(5)? != 0 || field(6)? != 1 || supercompression != 0 {
        return Err(IoError::UnsupportedFormat);
    }
    let (dfd_offset, dfd_len) = (field(9)? as usize, field(10)? as usize);
    let (kvd_offset, kvd_len) = (field(11)? as usize, field(12)? as usize);
    if read_u64(bytes, 64)? != 0 || read_u64(bytes, 72)? != 0 {
        return Err(IoError::InvalidPixels);
    }
    let texel = ktx2_texel(format);
    let alignment = lcm4(texel) as u64;
    let mut levels = Vec::new();
    for level in 0..level_count.max(1) as usize {
        let base = 80 + 24 * level;
        let entry = Ktx2Level {
            offset: read_u64(bytes, base)?,
            length: read_u64(bytes, base + 8)?,
            uncompressed_length: read_u64(bytes, base + 16)?,
        };
        let expected = texel
            .level_len((width >> level).max(1), (height >> level).max(1))
            .ok_or(IoError::InvalidPixels)? as u64;
        if entry.length != expected
            || entry.uncompressed_length != expected
            || !entry.offset.is_multiple_of(alignment)
            || entry
                .offset
                .checked_add(entry.length)
                .is_none_or(|end| end > bytes.len() as u64)
        {
            return Err(IoError::InvalidPixels);
        }
        levels.push(entry);
    }
    // Smaller levels come first in the file and never overlap.
    for pair in levels.windows(2) {
        if pair[1].offset + pair[1].length > pair[0].offset {
            return Err(IoError::InvalidPixels);
        }
    }
    let index_end = 80 + 24 * levels.len();
    let dfd = bytes
        .get(dfd_offset..dfd_offset + dfd_len)
        .ok_or(IoError::InvalidPixels)?
        .to_vec();
    if dfd_offset < index_end
        || dfd.len() < 4
        || read_u32(&dfd, 0)? as usize != dfd.len()
        || levels
            .last()
            .is_some_and(|l| (l.offset as usize) < kvd_offset + kvd_len)
    {
        return Err(IoError::InvalidPixels);
    }
    let mut key_values = Vec::new();
    let mut cursor = kvd_offset;
    while cursor < kvd_offset + kvd_len {
        let len = read_u32(bytes, cursor)? as usize;
        let entry = bytes
            .get(cursor + 4..cursor + 4 + len)
            .ok_or(IoError::InvalidPixels)?;
        let split = entry
            .iter()
            .position(|&b| b == 0)
            .ok_or(IoError::InvalidPixels)?;
        key_values.push((
            String::from_utf8_lossy(&entry[..split]).into_owned(),
            entry[split + 1..].to_vec(),
        ));
        cursor = align(cursor + 4 + len, 4);
    }
    Ok(Ktx2Info {
        vk_format,
        type_size,
        width,
        height,
        level_count,
        supercompression,
        dfd,
        key_values,
        levels,
    })
}
