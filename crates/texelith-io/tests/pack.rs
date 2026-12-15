use std::{
    fs,
    path::{Path, PathBuf},
};
use texelith_core::{Component, NormalConvention, pack::*};
use texelith_io::{encoders::*, pack::*};

#[path = "../../test_support.rs"]
mod test_support;

fn names(set: &PackSet) -> Vec<(String, FileRole)> {
    set.files
        .iter()
        .map(|f| {
            (
                f.path.file_name().unwrap().to_string_lossy().into_owned(),
                f.role,
            )
        })
        .collect()
}

#[test]
fn sets_group_by_name_across_common_naming_styles() {
    use PackMap::*;
    let folder = Path::new("downloads");
    let paths: Vec<PathBuf> = [
        // Poly Haven style: lowercase, map then resolution, ARM packed.
        "red_brick_03_diff_2k.jpg",
        "red_brick_03_nor_gl_2k.png",
        "red_brick_03_rough_2k.jpg",
        "red_brick_03_disp_2k.png",
        "red_brick_03_arm_2k.jpg",
        // Megascans style: id, resolution, map, LOD, extra maps.
        "vlkhcbxia_2K_Albedo.jpg",
        "vlkhcbxia_2K_Normal_LOD0.jpg",
        "vlkhcbxia_2K_Roughness.jpg",
        "vlkhcbxia_2K_Displacement.exr",
        "vlkhcbxia_2K_AO.jpg",
        "vlkhcbxia_2K_Cavity.jpg",
        "vlkhcbxia_2K_Specular.jpg",
        "vlkhcbxia_Preview.png",
        // Resolution and container tokens before the map, two conventions.
        "Bricks059_2K-JPG_Color.jpg",
        "Bricks059_2K-JPG_NormalDX.jpg",
        "Bricks059_2K-JPG_NormalGL.jpg",
        "Bricks059_2K-JPG_Roughness.jpg",
        "Bricks059_2K-JPG_AmbientOcclusion.jpg",
        // Engine prefix with short suffixes.
        "T_Brick_D.png",
        "T_Brick_N.png",
        "T_Brick_ORM.png",
        "T_Brick_E.tga",
        // Spelled-out map names, gloss instead of roughness.
        "Wood_BaseColor.png",
        "Wood_Normal.png",
        "Wood_Glossiness.png",
        "Wood_Metallic.tif",
        "Wood_Emissive.png",
        "Wood_Height.png",
        // Not a texture map, and not an image.
        "notes.png",
        "readme.txt",
    ]
    .iter()
    .map(|name| folder.join(name))
    .collect();
    let (sets, unrecognized) = group_pack_sets(&paths);
    assert_eq!(unrecognized, 1);
    let set_names: Vec<_> = sets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        set_names,
        ["Brick", "Bricks059", "red_brick_03", "vlkhcbxia", "Wood"]
    );
    let set = |name: &str| sets.iter().find(|s| s.name == name).unwrap();

    let brick = set("Brick");
    assert_eq!(
        names(brick)
            .into_iter()
            .map(|(_, role)| role)
            .collect::<std::collections::BTreeSet<_>>(),
        [
            FileRole::Map(BaseColor),
            FileRole::Map(Normal),
            FileRole::Orm,
            FileRole::Map(Emissive)
        ]
        .into()
    );

    let poly = set("red_brick_03");
    assert_eq!(poly.normal_convention(), Some(NormalConvention::OpenGl));
    assert_eq!(
        poly.resolve(Metallic).unwrap().tap,
        SourceTap::Packed(Component::B)
    );
    assert_eq!(poly.resolve(Roughness).unwrap().tap, SourceTap::Direct);
    assert!(poly.resolve(Height).is_some());

    let mega = set("vlkhcbxia");
    let ignored: Vec<_> = names(mega)
        .into_iter()
        .filter(|(_, role)| *role == FileRole::Ignored)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(ignored.len(), 3, "{ignored:?}");
    assert!(mega.resolve(Height).is_some() && mega.resolve(Ao).is_some());
    assert_eq!(mega.normal_convention(), None);

    let ambient = set("Bricks059");
    assert_eq!(ambient.duplicates().len(), 1);
    assert_eq!(ambient.normal_convention(), Some(NormalConvention::DirectX));
    let profile = PackProfile::preset(EnginePreset::Unreal);
    assert!(ambient.warnings(&profile).contains(&SetWarning::Duplicate(
        "Bricks059_2K-JPG_NormalGL.jpg".into()
    )));

    let wood = set("Wood");
    assert_eq!(wood.resolve(Roughness).unwrap().tap, SourceTap::Gloss);
    assert!(
        wood.warnings(&profile)
            .contains(&SetWarning::Gloss { converted: true })
    );

    let hint = classify_pack_file(Path::new("T_Rock_Wall_N.png")).unwrap();
    assert_eq!(
        (hint.set.as_str(), hint.role),
        ("Rock_Wall", FileRole::Map(Normal))
    );
    let hint = classify_pack_file(Path::new("rock_wall_08_nor_dx_4k.exr")).unwrap();
    assert_eq!(hint.set, "rock_wall_08");
    assert_eq!(hint.convention, Some(NormalConvention::DirectX));
    assert_eq!(hint.resolution, Some(4096));
    assert!(classify_pack_file(Path::new("rock_col.webp")).is_none());

    // The same name in two folders becomes two sets with distinct names.
    let (sets, _) = group_pack_sets(&[
        PathBuf::from("a/stone_col.png"),
        PathBuf::from("b/stone_col.png"),
    ]);
    assert_eq!(
        sets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["stone", "stone_2"]
    );
}

fn write_gray(path: &Path, size: u32, value: impl Fn(u32, u32) -> u8) {
    let values: Vec<u8> = (0..size * size)
        .map(|i| value(i % size, i / size))
        .collect();
    let png = encode_png8(
        size,
        size,
        PngChannels::Scalar,
        PngColorIntent::Linear,
        &values,
    )
    .unwrap();
    fs::write(path, png).unwrap();
}

fn write_rgb(path: &Path, size: u32, value: impl Fn(u32, u32) -> [u8; 3]) {
    let values: Vec<u8> = (0..size * size)
        .flat_map(|i| value(i % size, i / size))
        .collect();
    let png = encode_png8(
        size,
        size,
        PngChannels::Rgb,
        PngColorIntent::Linear,
        &values,
    )
    .unwrap();
    fs::write(path, png).unwrap();
}

/// A synthesized set on disk: OpenGL normal, gloss instead of roughness.
fn write_set(folder: &Path) -> PackSet {
    write_rgb(&folder.join("rock_col.png"), 8, |x, y| {
        [x as u8 * 30, y as u8 * 30, 90]
    });
    write_rgb(&folder.join("rock_nrm_gl.png"), 8, |_, _| [128, 200, 230]);
    write_gray(&folder.join("rock_gloss.png"), 8, |x, _| x as u8 * 20);
    write_gray(&folder.join("rock_metal.png"), 8, |_, y| y as u8 * 10);
    write_gray(&folder.join("rock_ao.png"), 8, |_, _| 180);
    let paths = scan_pack_folder(folder, false).unwrap();
    let (mut sets, _) = scan_pack_sets(&paths);
    assert_eq!(sets.len(), 1);
    let set = sets.remove(0);
    assert!(set.files.iter().all(|f| f.dimensions == Some([8, 8])));
    set
}

fn u8_at(image: &PackedImage, plane: usize, x: u32, y: u32) -> u8 {
    to_u8(image.planes[plane][(y * image.width + x) as usize])
}

#[test]
fn packing_converts_gloss_flips_normals_and_orders_channels() {
    let root = test_support::unique_temp_dir("pack-pixels");
    let set = write_set(&root);
    let mut cache = SourceCache::default();

    let unreal = PackProfile::preset(EnginePreset::Unreal);
    let orm = &unreal.outputs[2];
    let (image, notes) = pack_output(&set, &unreal, orm, [8, 8], &mut cache).unwrap();
    assert!(notes.is_empty());
    assert_eq!(image.channels(), 3);
    for (x, y) in [(0, 0), (3, 5), (7, 7)] {
        assert_eq!(u8_at(&image, 0, x, y), 180, "ORM red is occlusion");
        assert_eq!(
            u8_at(&image, 1, x, y),
            255 - x as u8 * 20,
            "ORM green is roughness = 1 - gloss"
        );
        assert_eq!(u8_at(&image, 2, x, y), y as u8 * 10, "ORM blue is metallic");
    }
    // OpenGL source, DirectX target: only green flips.
    let (normal, _) = pack_output(&set, &unreal, &unreal.outputs[1], [8, 8], &mut cache).unwrap();
    assert_eq!(
        [0, 1, 2].map(|c| u8_at(&normal, c, 2, 2)),
        [128, 255 - 200, 230]
    );
    let mut gl = unreal.clone();
    gl.normal = NormalTarget::OpenGl;
    let (normal, _) = pack_output(&set, &gl, &gl.outputs[1], [8, 8], &mut cache).unwrap();
    assert_eq!([0, 1, 2].map(|c| u8_at(&normal, c, 2, 2)), [128, 200, 230]);

    // Unity mask map: metallic, occlusion, detail mask 1, smoothness (= gloss).
    let unity = PackProfile::preset(EnginePreset::UnityUrpHdrp);
    let mask = unity
        .outputs
        .iter()
        .find(|o| o.suffix == "MaskMap")
        .unwrap();
    let (image, _) = pack_output(&set, &unity, mask, [8, 8], &mut cache).unwrap();
    assert_eq!(image.channels(), 4);
    assert_eq!(
        [0, 1, 2, 3].map(|c| u8_at(&image, c, 4, 6)),
        [60, 180, 255, 80]
    );
    // Gloss used as-is when conversion is off.
    let mut raw = unreal.clone();
    raw.convert_gloss = false;
    let (image, _) = pack_output(&set, &raw, &raw.outputs[2], [8, 8], &mut cache).unwrap();
    assert_eq!(u8_at(&image, 1, 4, 0), 80);
    // A missing height falls back to neutral grey.
    let height = PackOutput {
        optional: false,
        ..unreal.outputs[3].clone()
    };
    let (image, _) = pack_output(&set, &unreal, &height, [4, 4], &mut cache).unwrap();
    assert!(image.planes[0].iter().all(|&v| v == 32768));
    // Halving averages each 2×2 footprint (gloss ramps by 20 per pixel).
    let (image, _) = pack_output(&set, &unreal, orm, [4, 4], &mut cache).unwrap();
    assert_eq!(u8_at(&image, 1, 0, 0), 255 - 10);
}

#[test]
fn dds_headers_describe_rgba8_bc4_and_bc5_with_mips() {
    let image = PackedImage {
        width: 8,
        height: 4,
        planes: vec![vec![65535; 32], vec![0; 32], vec![32768; 32]],
    };
    let kinds = PlaneKinds {
        color: vec![true, true, true],
        normal_vector: false,
    };
    let chain = image.mip_chain(&kinds);
    assert_eq!(
        chain
            .iter()
            .map(|l| [l.width, l.height])
            .collect::<Vec<_>>(),
        [[8, 4], [4, 2], [2, 1], [1, 1]]
    );
    for srgb in [false, true] {
        let dds = encode_uncompressed(PackFormat::DdsRgba8, srgb, &chain).unwrap();
        let info = read_dds_info(&dds).unwrap();
        assert_eq!((info.width, info.height, info.mip_count), (8, 4, 4));
        assert_eq!(info.dxgi_format, if srgb { 29 } else { 28 });
        assert_eq!(info.pitch_or_linear_size, 32, "row pitch of RGBA8");
        assert_eq!(info.flags, 0x1007 | 0x8 | 0x20000);
        assert_eq!(info.caps, 0x1000 | 0x400008);
        assert_eq!(&dds[148..152], &[255, 0, 128, 255]);
        assert_eq!(info.level_offsets, [148, 148 + 128, 148 + 160, 148 + 168]);
    }
    // BC4: 8-byte blocks; BC5: 16-byte blocks; one level each without mips.
    let bc4_levels = vec![vec![0u8; 2 * 8], vec![0u8; 8], vec![0u8; 8], vec![0u8; 8]];
    let bc4 = encode_blocks(PackFormat::DdsBc4, 8, 4, &bc4_levels).unwrap();
    let info = read_dds_info(&bc4).unwrap();
    assert_eq!((info.dxgi_format, info.mip_count), (80, 4));
    assert_eq!(info.pitch_or_linear_size, 16, "linear size of level 0");
    assert_eq!(info.flags, 0x1007 | 0x80000 | 0x20000);
    let bc5 = encode_blocks(PackFormat::DdsBc5, 8, 4, &[vec![7u8; 32]]).unwrap();
    let info = read_dds_info(&bc5).unwrap();
    assert_eq!((info.dxgi_format, info.mip_count), (83, 1));
    assert_eq!(info.flags, 0x81007);
    assert_eq!(info.caps, 0x1000);
    assert_eq!(bc5, encode_dds_bc5(8, 4, &[&[7u8; 32]]).unwrap());
    // Wrong level sizes are refused.
    assert!(encode_blocks(PackFormat::DdsBc4, 8, 4, &[vec![0u8; 8]]).is_err());
}

#[test]
fn ktx2_level_index_and_descriptor_parse_back() {
    let plane = PackedImage {
        width: 6,
        height: 5,
        planes: vec![(0..30).map(|i| i * 2000).collect()],
    };
    let kinds = PlaneKinds {
        color: vec![false],
        normal_vector: false,
    };
    let chain = plane.mip_chain(&kinds);
    let ktx = encode_uncompressed(PackFormat::Ktx2, false, &chain).unwrap();
    let info = read_ktx2_info(&ktx).unwrap();
    assert_eq!((info.vk_format, info.type_size), (9, 1));
    assert_eq!((info.width, info.height, info.level_count), (6, 5, 3));
    assert_eq!(
        info.levels.iter().map(|l| l.length).collect::<Vec<_>>(),
        [30, 6, 1]
    );
    assert!(info.levels.iter().all(|l| l.offset % 4 == 0));
    // Smallest level first in the file, level 0 last and ending the file.
    assert!(info.levels[2].offset < info.levels[1].offset);
    assert_eq!(
        (info.levels[0].offset + info.levels[0].length) as usize,
        ktx.len()
    );
    let level0 = &ktx[info.levels[0].offset as usize..];
    assert_eq!(level0, chain[0].interleaved_u8().as_slice());
    assert_eq!(info.dfd[12], 1, "RGBSDA colour model");
    assert_eq!(
        info.key_values,
        vec![("KTXwriter".into(), b"Texelith\0".to_vec())]
    );

    let rgba = PackedImage {
        width: 4,
        height: 4,
        planes: vec![vec![65535; 16]; 3],
    };
    let ktx = encode_uncompressed(PackFormat::Ktx2, true, &[rgba]).unwrap();
    let info = read_ktx2_info(&ktx).unwrap();
    assert_eq!((info.vk_format, info.level_count), (43, 1));
    assert_eq!(info.dfd[14], 2, "sRGB transfer");
    assert_eq!(info.levels[0].length, 64);

    for (format, vk, model, block) in [
        (PackFormat::Ktx2Bc4, 139, 131, 8usize),
        (PackFormat::Ktx2Bc5, 141, 132, 16),
    ] {
        let levels: Vec<Vec<u8>> = mip_extents([16, 8], true)
            .into_iter()
            .map(|[w, h]| vec![1u8; w.div_ceil(4) as usize * h.div_ceil(4) as usize * block])
            .collect();
        let ktx = encode_blocks(format, 16, 8, &levels).unwrap();
        let info = read_ktx2_info(&ktx).unwrap();
        assert_eq!((info.vk_format, info.level_count), (vk, 5));
        assert_eq!(info.dfd[12], model);
        assert_eq!(info.dfd[16..18], [3, 3], "4×4 texel blocks");
        assert!(info.levels.iter().all(|l| l.offset % block as u64 == 0));
    }
    // A corrupted level index is rejected.
    let mut broken = encode_uncompressed(PackFormat::Ktx2, false, &chain).unwrap();
    broken[80..88].copy_from_slice(&3u64.to_le_bytes());
    assert!(read_ktx2_info(&broken).is_err());
}

#[test]
fn export_never_overwrites_or_removes_sources() {
    let root = test_support::unique_temp_dir("pack-export");
    let sources = root.join("rock");
    fs::create_dir(&sources).unwrap();
    let set = write_set(&sources);
    let before: Vec<_> = set
        .files
        .iter()
        .map(|f| fs::read(&f.path).unwrap())
        .collect();
    let profile = PackProfile::preset(EnginePreset::Godot);
    let output = &profile.outputs[0];
    let name = pack_file_name(&profile, &set, output, [8, 8]).unwrap();
    assert_eq!(name, "rock_albedo.png");
    let write = |_: usize, writer: &mut dyn std::io::Write| writer.write_all(b"packed");

    // The set folder would be the source folder itself: refused even with
    // replacement allowed, and nothing is touched.
    let destination = pack_set_destination(&root, &set);
    assert_eq!(destination, sources);
    let error =
        publish_pack_set(&destination, &set, std::slice::from_ref(&name), true, write).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    for (file, bytes) in set.files.iter().zip(&before) {
        assert_eq!(&fs::read(&file.path).unwrap(), bytes);
    }
    // A parent of the sources is refused too.
    assert!(check_pack_destination(&root, &set).is_err());

    // A separate output folder works once, then refuses to overwrite.
    let out = root.join("out");
    let destination = pack_set_destination(&out, &set);
    publish_pack_set(
        &destination,
        &set,
        std::slice::from_ref(&name),
        false,
        write,
    )
    .unwrap();
    assert_eq!(fs::read(destination.join(&name)).unwrap(), b"packed");
    let error = publish_pack_set(
        &destination,
        &set,
        std::slice::from_ref(&name),
        false,
        |_, writer| writer.write_all(b"second"),
    )
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(destination.join(&name)).unwrap(), b"packed");
    // Replacing after confirmation swaps the whole folder.
    publish_pack_set(
        &destination,
        &set,
        std::slice::from_ref(&name),
        true,
        |_, writer| writer.write_all(b"second"),
    )
    .unwrap();
    assert_eq!(fs::read(destination.join(&name)).unwrap(), b"second");
    for (file, bytes) in set.files.iter().zip(&before) {
        assert_eq!(&fs::read(&file.path).unwrap(), bytes);
    }
}

/// Little-endian words, as the KTX 2.0 and Khronos Data Format specs lay
/// out headers, index entries and descriptor words.
fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn longs(values: &[u64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The `KTXwriter` entry: length 19 ("KTXwriter\0Texelith\0"), one pad byte.
fn writer_entry() -> Vec<u8> {
    let mut kvd = words(&[19]);
    kvd.extend_from_slice(b"KTXwriter\0Texelith\0");
    kvd.push(0);
    kvd
}

/// Expected bytes worked out by hand from the KTX 2.0 spec (sections 2,
/// 3.1–3.11) and the Khronos Data Format 1.3 basic descriptor block (sections
/// 5.1–5.17, tables 90 and 43), for a 4×4 single-level texture.
#[test]
fn ktx2_rgba8_srgb_and_bc5_headers_match_hand_checked_bytes() {
    const IDENTIFIER: [u8; 12] = [
        0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
    ];
    let rgba: Vec<u8> = (0..64).collect();
    let ktx = encode_ktx2(4, 4, Ktx2Format::Rgba8 { srgb: true }, &[&rgba]).unwrap();
    let mut expected = IDENTIFIER.to_vec();
    expected.extend(words(&[
        43,  // vkFormat VK_FORMAT_R8G8B8A8_SRGB
        1,   // typeSize: 8-bit components
        4,   // pixelWidth
        4,   // pixelHeight
        0,   // pixelDepth: 2D
        0,   // layerCount: not an array
        1,   // faceCount: not a cubemap
        1,   // levelCount
        0,   // supercompressionScheme: none
        104, // dfdByteOffset = 80 + 24 × 1 level
        92,  // dfdByteLength = dfdTotalSize
        196, // kvdByteOffset = 104 + 92
        24,  // kvdByteLength = 4 + 19 + 1 pad
    ]));
    expected.extend(longs(&[0, 0])); // sgdByteOffset, sgdByteLength
    // levels[0]: offset 220 (196 + 24, already a multiple of lcm(4, 4)).
    expected.extend(longs(&[220, 64, 64]));
    expected.extend(words(&[
        92,                       // dfdTotalSize
        0,                        // vendorId 0 (Khronos), descriptorType 0 (basic)
        2 | (88 << 16),           // versionNumber 2 (1.3), descriptorBlockSize 24 + 16 × 4
        1 | (1 << 8) | (2 << 16), // RGBSDA, BT709 primaries, SRGB transfer, straight alpha
        0,                        // texelBlockDimension 1×1×1×1 (stored minus one)
        4,                        // bytesPlane0 = 4
        0,                        // bytesPlane4..7
        (7 << 16),                // red: bitOffset 0, bitLength 8 − 1, channel 0
        0,
        0,
        255,
        8 | (7 << 16) | (1 << 24), // green: offset 8, channel 1
        0,
        0,
        255,
        16 | (7 << 16) | (2 << 24), // blue: offset 16, channel 2
        0,
        0,
        255,
        // Alpha: offset 24, channel 15 with the LINEAR qualifier (0x10), as
        // DF 1.3 requires for alpha under a non-linear transfer function.
        24 | (7 << 16) | (0x1F << 24),
        0,
        0,
        255,
    ]));
    expected.extend(writer_entry());
    expected.extend(&rgba);
    assert_eq!(ktx, expected);

    let blocks: Vec<u8> = (100..116).collect();
    let ktx = encode_ktx2(4, 4, Ktx2Format::Bc5, &[&blocks]).unwrap();
    let mut expected = IDENTIFIER.to_vec();
    expected.extend(words(&[
        141, // vkFormat VK_FORMAT_BC5_UNORM_BLOCK
        1,   // typeSize: _BLOCK formats use 1
        4, 4, 0, 0, 1, 1, 0,   //
        104, // dfdByteOffset
        60,  // dfdByteLength = 4 + 24 + 16 × 2
        164, // kvdByteOffset = 104 + 60
        24,  // kvdByteLength
    ]));
    expected.extend(longs(&[0, 0]));
    // levels[0]: 164 + 24 = 188, aligned up to lcm(16, 4) = 192.
    expected.extend(longs(&[192, 16, 16]));
    expected.extend(words(&[
        60,                         // dfdTotalSize
        0,                          // vendorId, descriptorType
        2 | (56 << 16),             // version 2, block size 24 + 16 × 2
        132 | (1 << 8) | (1 << 16), // KHR_DF_MODEL_BC5, BT709, LINEAR transfer
        3 | (3 << 8),               // texelBlockDimension 4×4 (stored minus one)
        16,                         // bytesPlane0 = 16 bytes per block
        0,
        (63 << 16), // red: offset 0, 64 bits, channel 0
        0,
        0,
        u32::MAX,
        64 | (63 << 16) | (1 << 24), // green: offset 64, 64 bits, channel 1
        0,
        0,
        u32::MAX,
    ]));
    expected.extend(writer_entry());
    expected.extend([0; 4]); // mipPadding to 192
    expected.extend(&blocks);
    assert_eq!(ktx, expected);
    read_ktx2_info(&ktx).unwrap();
}

/// Base colour goes out as an sRGB format, data maps as UNORM.
#[test]
fn color_outputs_use_srgb_formats_and_data_outputs_unorm() {
    let image = |channels: usize| PackedImage {
        width: 4,
        height: 4,
        planes: vec![vec![40000; 16]; channels],
    };
    let unreal = PackProfile::preset(EnginePreset::Unreal);
    let (color, orm) = (&unreal.outputs[0], &unreal.outputs[2]);
    assert!(color.srgb && !orm.srgb);
    for (output, dxgi, vk) in [(color, 29, 43), (orm, 28, 37)] {
        let dds = encode_uncompressed(PackFormat::DdsRgba8, output.srgb, &[image(3)]).unwrap();
        assert_eq!(read_dds_info(&dds).unwrap().dxgi_format, dxgi);
        let ktx = encode_uncompressed(PackFormat::Ktx2, output.srgb, &[image(3)]).unwrap();
        let info = read_ktx2_info(&ktx).unwrap();
        assert_eq!(info.vk_format, vk);
        assert_eq!(info.dfd[14], if output.srgb { 2 } else { 1 }, "transfer");
    }
}

#[test]
fn profile_files_round_trip_and_refuse_newer_versions() {
    let root = test_support::unique_temp_dir("pack-profile");
    let path = root.join(format!("engine.{PACK_PROFILE_EXTENSION}"));
    let mut profile = PackProfile::preset(EnginePreset::UnityBuiltIn);
    profile.resize = ResizePolicy::NearestPowerOfTwo;
    profile.outputs[1].format = PackFormat::Ktx2;
    profile.quality = PackQuality::Best;
    save_pack_profile(&path, &profile).unwrap();
    assert_eq!(load_pack_profile(&path).unwrap(), profile);
    // Saving again replaces the file.
    profile.convert_gloss = false;
    save_pack_profile(&path, &profile).unwrap();
    assert_eq!(load_pack_profile(&path).unwrap(), profile);
    let newer = pack_profile_json(&profile).replacen("\"version\": 1", "\"version\": 99", 1);
    assert!(parse_pack_profile(&newer).is_err());
    assert!(parse_pack_profile("{\"version\":1}").is_err());
    let mut old = serde_json::to_value(&profile).unwrap();
    old.as_object_mut().unwrap().remove("quality");
    assert_eq!(
        parse_pack_profile(&old.to_string()).unwrap().quality,
        PackQuality::Normal
    );
}

#[test]
fn colour_block_formats_round_trip_with_odd_extents_and_alpha() {
    let (width, height) = (13, 9);
    for (format, psnr_limit) in [
        (PackFormat::DdsBc1, 29.),
        (PackFormat::DdsBc3, 30.),
        (PackFormat::DdsBc7, 38.),
        (PackFormat::Ktx2Astc4x4, 36.),
        (PackFormat::Ktx2Astc6x6, 33.),
        (PackFormat::Ktx2Astc8x8, 30.),
    ] {
        let source: Vec<u8> = (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    let shade = (x * 7 + y * 5) as u8;
                    let alpha = if format == PackFormat::DdsBc1 {
                        255
                    } else {
                        (40 + x * 5 + y * 10) as u8
                    };
                    [25 + shade, 46 + shade, 69 + shade, alpha]
                })
            })
            .flatten()
            .collect();
        for (srgb, quality) in [(false, PackQuality::Fast), (true, PackQuality::Normal)] {
            let blocks = encode_rgba_blocks(format, srgb, quality, width, height, &source).unwrap();
            let decoded = decode_rgba_blocks(format, srgb, width, height, blocks).unwrap();
            assert_eq!(decoded.len(), source.len());
            let psnr = rusty_dds::psnr_rgba8(&source, &decoded).unwrap();
            assert!(
                psnr >= psnr_limit,
                "{format:?} {quality:?}: {psnr:.2} dB < {psnr_limit} dB"
            );
            if format == PackFormat::DdsBc1 {
                assert!(decoded.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            }
        }
    }
}

#[test]
fn block_mip_sizes_headers_and_vram_agree() {
    let extent = [13, 9];
    for (format, linear, srgb, model, edge, block_bytes, chain_bytes) in [
        (PackFormat::DdsBc1, 71, 72, 0, 4, 8, 128),
        (PackFormat::DdsBc3, 77, 78, 0, 4, 16, 256),
        (PackFormat::DdsBc7, 98, 99, 0, 4, 16, 256),
        (PackFormat::Ktx2Bc1, 131, 132, 128, 4, 8, 128),
        (PackFormat::Ktx2Bc3, 137, 138, 130, 4, 16, 256),
        (PackFormat::Ktx2Bc7, 145, 146, 134, 4, 16, 256),
        (PackFormat::Ktx2Astc4x4, 157, 158, 162, 4, 16, 256),
        (PackFormat::Ktx2Astc6x6, 165, 166, 162, 6, 16, 144),
        (PackFormat::Ktx2Astc8x8, 171, 172, 162, 8, 16, 112),
    ] {
        let levels: Vec<_> = mip_extents(extent, true)
            .into_iter()
            .map(|[w, h]| vec![0; (w.div_ceil(edge) * h.div_ceil(edge) * block_bytes) as usize])
            .collect();
        let layout = GpuLayout::of(format, 4);
        assert_eq!(texture_bytes(layout, extent, true), chain_bytes);
        assert_eq!(texture_bytes(layout, extent, false), levels[0].len() as u64);
        for (is_srgb, code) in [(false, linear), (true, srgb)] {
            let bytes = encode_blocks_with_transfer(format, is_srgb, extent[0], extent[1], &levels)
                .unwrap();
            if format.extension() == "dds" {
                let info = read_dds_info(&bytes).unwrap();
                assert_eq!((info.dxgi_format, info.mip_count), (code, 4));
                assert_eq!(info.pitch_or_linear_size as usize, levels[0].len());
                assert_eq!(bytes.len() as u64 - 148, chain_bytes);
                for (i, &offset) in info.level_offsets.iter().enumerate() {
                    assert_eq!(
                        offset,
                        148 + levels[..i].iter().map(Vec::len).sum::<usize>()
                    );
                }
            } else {
                let info = read_ktx2_info(&bytes).unwrap();
                assert_eq!((info.vk_format, info.level_count), (code, 4));
                assert_eq!(
                    info.dfd[12..17],
                    [model, 1, if is_srgb { 2 } else { 1 }, 0, edge as u8 - 1]
                );
                assert_eq!(info.dfd[17], edge as u8 - 1);
                assert_eq!(info.dfd[20], block_bytes as u8);
                for (level, expected) in info.levels.iter().zip(&levels) {
                    assert_eq!(level.length, expected.len() as u64);
                    assert_eq!(level.offset % u64::from(block_bytes), 0);
                }
            }
        }
    }
}

#[test]
fn compressed_tiff_reads_in_pack_and_material_sets() {
    use texelith_core::OutputPort;
    use texelith_io::{TypedImage, TypedIntent, decode_typed_bytes, prepare_material_set_map};
    use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype::Gray16};
    let root = test_support::unique_temp_dir("pack-tiff");
    let samples: Vec<u16> = (0..45).map(|i| i * 1400).collect();
    for (name, compression) in [
        ("lzw_height.tiff", Compression::Lzw),
        (
            "deflate_height.tif",
            Compression::Deflate(DeflateLevel::Balanced),
        ),
    ] {
        let path = root.join(name);
        TiffEncoder::new(fs::File::create(&path).unwrap())
            .unwrap()
            .with_compression(compression)
            .write_image::<Gray16>(9, 5, &samples)
            .unwrap();
        let image = decode_pack_image(&path).unwrap();
        assert_eq!((image.width, image.height, image.channels), (9, 5, 1));
        assert_eq!(image.data, samples);
        let derivative = prepare_material_set_map(&path, OutputPort::Height, Some(&root)).unwrap();
        let TypedImage::HeightU16 { values, .. } =
            decode_typed_bytes(&fs::read(derivative).unwrap(), TypedIntent::Height).unwrap()
        else {
            panic!("expected 16-bit height");
        };
        assert_eq!(values, samples);
    }
}

#[test]
fn multichannel_exr_reads_named_height_and_rgb_rgba_with_map_transfer() {
    use exr::prelude::{Encoding, Image, Layer, LayerAttributes, SpecificChannels, WritableImage};
    use texelith_core::OutputPort;
    use texelith_io::{
        ColorIntent, TypedImage, TypedIntent, decode_path, decode_typed_bytes,
        prepare_material_set_map,
    };
    let root = test_support::unique_temp_dir("pack-exr-channels");
    let path = root.join("stone_albedo.exr");
    let rgba = [0.25, 0.5, 0.75, 0.125];
    fs::write(
        &path,
        encode_exr_float(3, 2, PngChannels::Rgba, &rgba.repeat(6)).unwrap(),
    )
    .unwrap();
    let color = decode_pack_image(&path).unwrap();
    assert_eq!(color.channels, 4);
    assert_eq!(&color.data[..4], &[35199, 48192, 57725, 8192]);
    let derivative = prepare_material_set_map(&path, OutputPort::Albedo, Some(&root)).unwrap();
    let photo = decode_path(derivative, ColorIntent::PhotoSrgb).unwrap();
    assert_eq!(&photo.rgba8[..4], &[137, 188, 225, 32]);

    let orm = root.join("stone_orm.exr");
    fs::copy(&path, &orm).unwrap();
    assert_eq!(
        &decode_pack_image(&orm).unwrap().data[..4],
        &[16384, 32768, 49151, 8192]
    );

    let height = root.join("stone_height.exr");
    Image::from_layer(Layer::new(
        (3, 2),
        LayerAttributes::default(),
        Encoding::SMALL_LOSSLESS,
        SpecificChannels::build()
            .with_channel("R")
            .with_channel("height")
            .with_pixel_fn(|p| (0.9_f32, p.x() as f32 / 4.)),
    ))
    .write()
    .non_parallel()
    .to_file(&height)
    .unwrap();
    assert_eq!(
        &decode_pack_image(&height).unwrap().data[..3],
        &[0, 16384, 32768]
    );
    let derivative = prepare_material_set_map(&height, OutputPort::Height, Some(&root)).unwrap();
    let TypedImage::HeightF32 { values, .. } =
        decode_typed_bytes(&fs::read(derivative).unwrap(), TypedIntent::Height).unwrap()
    else {
        panic!("expected float height");
    };
    assert_eq!(&values[..3], &[0., 0.25, 0.5]);

    let displacement = root.join("rock_displacement.exr");
    fs::write(
        &displacement,
        encode_exr_float(3, 2, PngChannels::Rgb, &[0.25, 0.5, 0.75].repeat(6)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        decode_pack_image(&displacement).unwrap().data,
        vec![16384; 6]
    );
    let derivative =
        prepare_material_set_map(&displacement, OutputPort::Height, Some(&root)).unwrap();
    assert!(matches!(
        decode_typed_bytes(&fs::read(derivative).unwrap(), TypedIntent::Height).unwrap(),
        TypedImage::HeightF32 { values, .. } if values == vec![0.25; 6]
    ));
}
