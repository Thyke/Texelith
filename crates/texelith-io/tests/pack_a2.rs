//! Pack polish: per-channel invert, colour-space checks, unpack, edge padding
//! and the Terrain3D layout.
use std::{
    fs,
    path::{Path, PathBuf},
};
use texelith_core::{NormalConvention, pack::*};
use texelith_io::{encoders::*, pack::*};

#[path = "../../test_support.rs"]
mod test_support;

fn write(
    path: &Path,
    channels: PngChannels,
    intent: PngColorIntent,
    size: u32,
    pixel: impl Fn(u32, u32) -> Vec<u8>,
) {
    let values: Vec<u8> = (0..size * size)
        .flat_map(|i| pixel(i % size, i / size))
        .collect();
    fs::write(
        path,
        encode_png8(size, size, channels, intent, &values).unwrap(),
    )
    .unwrap();
}

fn gray(path: &Path, size: u32, value: impl Fn(u32, u32) -> u8) {
    write(
        path,
        PngChannels::Scalar,
        PngColorIntent::Linear,
        size,
        |x, y| vec![value(x, y)],
    );
}

fn rgb(path: &Path, size: u32, value: impl Fn(u32, u32) -> [u8; 3]) {
    write(
        path,
        PngChannels::Rgb,
        PngColorIntent::Linear,
        size,
        |x, y| value(x, y).to_vec(),
    );
}

fn rgba(path: &Path, size: u32, value: impl Fn(u32, u32) -> [u8; 4]) {
    write(
        path,
        PngChannels::Rgba,
        PngColorIntent::Linear,
        size,
        |x, y| value(x, y).to_vec(),
    );
}

fn scan(folder: &Path) -> PackSet {
    let paths = scan_pack_folder(folder, false).unwrap();
    let (mut sets, _) = scan_pack_sets(&paths);
    assert_eq!(sets.len(), 1, "{sets:?}");
    sets.remove(0)
}

fn at(image: &PackedImage, plane: usize, x: u32, y: u32) -> u8 {
    to_u8(image.planes[plane][(y * image.width + x) as usize])
}

fn output<'a>(profile: &'a PackProfile, suffix: &str) -> &'a PackOutput {
    profile
        .outputs
        .iter()
        .find(|o| o.suffix == suffix)
        .unwrap_or_else(|| panic!("no output {suffix}"))
}

#[test]
fn invert_flips_any_channel_slot() {
    let root = test_support::unique_temp_dir("pack-invert");
    rgb(&root.join("rock_col.png"), 4, |_, _| [200, 100, 50]);
    gray(&root.join("rock_ao.png"), 4, |_, _| 180);
    gray(&root.join("rock_rough.png"), 4, |_, _| 40);
    let set = scan(&root);
    let mut profile = PackProfile::preset(EnginePreset::Unreal);
    profile.outputs[0].channels[1].invert = true;
    profile.outputs[2].channels[0].invert = true;
    let mut cache = SourceCache::default();
    let (color, _) = pack_output(&set, &profile, &profile.outputs[0], [4, 4], &mut cache).unwrap();
    assert_eq!(
        [
            at(&color, 0, 0, 0),
            at(&color, 1, 0, 0),
            at(&color, 2, 0, 0)
        ],
        [200, 155, 50]
    );
    let (orm, _) = pack_output(&set, &profile, &profile.outputs[2], [4, 4], &mut cache).unwrap();
    assert_eq!([at(&orm, 0, 1, 1), at(&orm, 1, 1, 1)], [75, 40]);
    // Unity's smoothness is the preset's own inverted roughness.
    let unity = PackProfile::preset(EnginePreset::UnityUrpHdrp);
    let (mask, _) = pack_output(&set, &unity, &unity.outputs[2], [4, 4], &mut cache).unwrap();
    assert_eq!(at(&mask, 3, 2, 2), 215);
}

#[test]
fn color_space_issues_and_import_checklist_follow_map_kinds() {
    let mut unreal = PackProfile::preset(EnginePreset::Unreal);
    // Linear data in 8-bit PNG is normal: no preset warns.
    for preset in EnginePreset::ALL {
        assert_eq!(
            color_space_issues(&PackProfile::preset(preset)),
            vec![],
            "{preset:?}"
        );
    }
    assert_eq!(unreal.outputs[2].data_map(), None, "ORM packs three maps");
    assert_eq!(unreal.outputs[3].data_map(), Some(PackMap::Height));
    assert_eq!(unreal.outputs[1].data_map(), Some(PackMap::Normal));
    // sRGB ticked on a data map is the mistake that warns.
    unreal.outputs[2].format = PackFormat::DdsRgba8;
    unreal.outputs[2].srgb = true;
    unreal.outputs[0].srgb = true;
    let issues = color_space_issues(&unreal);
    assert_eq!(issues, vec![(2, ColorSpaceIssue::DataTaggedSrgb)]);
    assert!(
        !unreal.outputs[2].writes_srgb(),
        "data is written linear anyway"
    );

    let steps = import_checklist(&PackProfile::preset(EnginePreset::Unreal));
    for step in [
        (Some(0), ImportStep::SrgbOn),
        (Some(1), ImportStep::NormalMap),
        (Some(2), ImportStep::SrgbOff),
        (Some(3), ImportStep::SrgbOff),
        (None, ImportStep::NormalGreen(NormalConvention::DirectX)),
    ] {
        assert!(steps.contains(&step), "{step:?} in {steps:?}");
    }
    let unity = import_checklist(&PackProfile::preset(EnginePreset::UnityUrpHdrp));
    assert!(unity.contains(&(Some(2), ImportStep::SrgbOff)));
    assert!(unity.contains(&(Some(2), ImportStep::AlphaIsData)));
    assert!(unity.contains(&(None, ImportStep::NormalGreen(NormalConvention::OpenGl))));
    let terrain = import_checklist(&PackProfile::preset(EnginePreset::GodotTerrain3D));
    assert!(terrain.contains(&(Some(0), ImportStep::SrgbOn)));
    assert!(terrain.contains(&(Some(0), ImportStep::AlphaIsData)));
    assert!(terrain.contains(&(Some(1), ImportStep::NormalMapOff)));
    assert!(!terrain.contains(&(Some(1), ImportStep::NormalMap)));
}

#[test]
fn dds_and_ktx2_headers_are_srgb_only_for_colour_maps() {
    let image = |channels: usize| PackedImage {
        width: 4,
        height: 4,
        planes: vec![vec![30000; 16]; channels],
    };
    let mut separate = PackProfile::preset(EnginePreset::Separate);
    for output in &mut separate.outputs {
        // Tick sRGB everywhere: only colour maps may keep it.
        output.format = PackFormat::DdsRgba8;
        output.srgb = true;
    }
    for output in &separate.outputs {
        let color = output.maps().all(|map| map.is_color());
        assert_eq!(output.writes_srgb(), color, "{}", output.label);
        let dds = encode_uncompressed(
            PackFormat::DdsRgba8,
            output.writes_srgb(),
            &[image(output.channels.len())],
        )
        .unwrap();
        assert_eq!(
            read_dds_info(&dds).unwrap().dxgi_format,
            if color { 29 } else { 28 },
            "{}",
            output.label
        );
        let ktx = encode_uncompressed(
            PackFormat::Ktx2,
            output.writes_srgb(),
            &[image(output.channels.len())],
        )
        .unwrap();
        let vk = read_ktx2_info(&ktx).unwrap().vk_format;
        let expected = match (output.channels.len(), color) {
            (1, _) => 9, // VK_FORMAT_R8_UNORM
            (_, true) => 43,
            (_, false) => 37,
        };
        assert_eq!(vk, expected, "{}", output.label);
    }
}

#[test]
fn packed_mask_map_and_orm_unpack_into_separate_maps() {
    let root = test_support::unique_temp_dir("pack-unpack");
    // Unity mask map: metallic, occlusion, detail, smoothness.
    let mask = root.join("mask");
    fs::create_dir(&mask).unwrap();
    rgba(&mask.join("crate_MaskMap.png"), 8, |x, y| {
        [x as u8 * 20, 200, 0, y as u8 * 30]
    });
    let set = scan(&mask);
    assert_eq!(set.files[0].role, FileRole::Packed(PackedLayout::MASK_MAP));
    assert_eq!(
        set.resolve(PackMap::Roughness).unwrap().tap,
        SourceTap::PackedInverted(texelith_core::Component::A)
    );
    let separate = PackProfile::preset(EnginePreset::Separate);
    let mut cache = SourceCache::default();
    let mut pack = |suffix: &str, profile: &PackProfile| {
        pack_output(&set, profile, output(profile, suffix), [8, 8], &mut cache)
            .unwrap()
            .0
    };
    let roughness = pack("roughness", &separate);
    let metallic = pack("metallic", &separate);
    let ao = pack("ao", &separate);
    for (x, y) in [(0, 0), (3, 5), (7, 7)] {
        assert_eq!(at(&roughness, 0, x, y), 255 - y as u8 * 30);
        assert_eq!(at(&metallic, 0, x, y), x as u8 * 20);
        assert_eq!(at(&ao, 0, x, y), 200);
    }
    // Repacked for Unreal straight from the mask map.
    let unreal = PackProfile::preset(EnginePreset::Unreal);
    let orm = pack("ORM", &unreal);
    assert_eq!(
        [at(&orm, 0, 2, 3), at(&orm, 1, 2, 3), at(&orm, 2, 2, 3)],
        [200, 255 - 90, 40]
    );

    // An ARM/ORM file splits the same way and repacks as a mask map.
    let arm = root.join("arm");
    fs::create_dir(&arm).unwrap();
    rgb(&arm.join("brick_arm.png"), 8, |x, y| {
        [150, x as u8 * 25, y as u8 * 15]
    });
    let set = scan(&arm);
    let mut cache = SourceCache::default();
    let (roughness, _) = pack_output(
        &set,
        &separate,
        output(&separate, "roughness"),
        [8, 8],
        &mut cache,
    )
    .unwrap();
    assert_eq!(at(&roughness, 0, 4, 1), 100);
    let unity = PackProfile::preset(EnginePreset::UnityUrpHdrp);
    let (mask, _) =
        pack_output(&set, &unity, output(&unity, "MaskMap"), [8, 8], &mut cache).unwrap();
    assert_eq!(
        [at(&mask, 0, 4, 6), at(&mask, 1, 4, 6), at(&mask, 3, 4, 6)],
        [90, 150, 155]
    );
}

#[test]
fn terrain3d_preset_packs_height_and_roughness_into_alpha() {
    let root = test_support::unique_temp_dir("pack-terrain3d");
    rgb(&root.join("ground_col.png"), 4, |x, _| {
        [x as u8 * 50, 120, 30]
    });
    rgb(&root.join("ground_nrm_gl.png"), 4, |_, _| [128, 140, 250]);
    gray(&root.join("ground_rough.png"), 4, |_, y| y as u8 * 40);
    gray(&root.join("ground_height.png"), 4, |x, y| {
        (x + y) as u8 * 20
    });
    let set = scan(&root);
    let terrain = PackProfile::preset(EnginePreset::GodotTerrain3D);
    terrain.validate().unwrap();
    assert_eq!(terrain.normal_convention(), NormalConvention::OpenGl);
    let [albedo, normal] = [&terrain.outputs[0], &terrain.outputs[1]];
    assert_eq!(
        (albedo.suffix.as_str(), normal.suffix.as_str()),
        ("albedo_height", "normal_roughness")
    );
    assert!(albedo.srgb && albedo.is_color() && !normal.srgb && normal.normal);
    let mut cache = SourceCache::default();
    let (image, _) = pack_output(&set, &terrain, albedo, [4, 4], &mut cache).unwrap();
    assert_eq!(image.channels(), 4);
    assert_eq!(
        [
            at(&image, 0, 3, 1),
            at(&image, 1, 3, 1),
            at(&image, 2, 3, 1),
            at(&image, 3, 3, 1)
        ],
        [150, 120, 30, 80]
    );
    let (image, _) = pack_output(&set, &terrain, normal, [4, 4], &mut cache).unwrap();
    assert_eq!([at(&image, 1, 0, 2), at(&image, 3, 0, 2)], [140, 80]);

    // A Terrain3D albedo + height file unpacks per component.
    let packed = root.join("packed");
    fs::create_dir(&packed).unwrap();
    rgba(&packed.join("ground_albedo.png"), 4, |_, _| {
        [10, 20, 30, 240]
    });
    let mut set = scan(&packed);
    set.files[0].role = FileRole::Packed(PackedLayout::ALBEDO_HEIGHT);
    let separate = PackProfile::preset(EnginePreset::Separate);
    let mut cache = SourceCache::default();
    let (color, _) = pack_output(
        &set,
        &separate,
        output(&separate, "basecolor"),
        [4, 4],
        &mut cache,
    )
    .unwrap();
    assert_eq!(
        [
            at(&color, 0, 0, 0),
            at(&color, 1, 0, 0),
            at(&color, 2, 0, 0)
        ],
        [10, 20, 30]
    );
    let mut height = output(&separate, "height").clone();
    height.format = PackFormat::Png8;
    let (h, _) = pack_output(&set, &separate, &height, [4, 4], &mut cache).unwrap();
    assert_eq!(at(&h, 0, 1, 1), 240);
}

#[test]
fn dilation_fills_n_pixels_and_stops() {
    let size = 16u32;
    let covered: Vec<bool> = (0..size * size)
        .map(|i| (6..10).contains(&(i % size)) && (6..10).contains(&(i / size)))
        .collect();
    let base: Vec<u16> = covered.iter().map(|&c| if c { 50000 } else { 0 }).collect();
    let mut planes = vec![base.clone(), base.clone()];
    let filled = dilate(&mut planes, [size, size], &covered, 2);
    // A 4×4 block grown by two rings is 8×8.
    assert_eq!(filled, 64 - 16);
    for y in 0..size {
        for x in 0..size {
            let distance = [6i32 - x as i32, x as i32 - 9, 6 - y as i32, y as i32 - 9]
                .into_iter()
                .max()
                .unwrap()
                .max(0);
            let value = planes[1][(y * size + x) as usize];
            assert_eq!(
                value == 50000,
                distance <= 2,
                "({x}, {y}) at {distance}: {value}"
            );
        }
    }
    let mut planes = vec![base];
    assert_eq!(
        dilate(&mut planes, [size, size], &covered, u32::MAX),
        256 - 16
    );
    assert!(planes[0].iter().all(|&v| v == 50000));
}

/// Red inside a disc on a blue background, cut out by an opacity map.
fn write_cutout(folder: &Path, size: u32) -> PackSet {
    let inside = move |x: u32, y: u32| {
        let (dx, dy) = (
            x as f32 + 0.5 - size as f32 / 2.,
            y as f32 + 0.5 - size as f32 / 2.,
        );
        (dx * dx + dy * dy).sqrt() < size as f32 * 0.3
    };
    rgb(&folder.join("leaf_col.png"), size, move |x, y| {
        if inside(x, y) {
            [220, 40, 30]
        } else {
            [0, 0, 255]
        }
    });
    gray(&folder.join("leaf_opacity.png"), size, move |x, y| {
        if inside(x, y) { 255 } else { 0 }
    });
    scan(folder)
}

#[test]
fn padding_runs_before_mips_so_levels_never_bleed_background() {
    let root = test_support::unique_temp_dir("pack-padding");
    let set = write_cutout(&root, 32);
    assert!(matches!(set.coverage(), Some(CoverageSource::Opacity(_))));
    let mut profile = PackProfile::preset(EnginePreset::Unreal);
    let base = &profile.outputs[0];
    assert!(base.dilate, "on by default for base colour");
    assert!(!profile.outputs[4].dilate, "never for opacity");
    let mut cache = SourceCache::default();
    let blue = |image: &PackedImage| {
        (0..image.width * image.height)
            .map(|i| to_u8(image.planes[2][i as usize]))
            .max()
            .unwrap()
    };
    // Sixteen pixels of padding reach the corners of a 32² cut-out.
    profile.padding = Padding::Px4;
    let (image, _) =
        pack_output(&set, &profile, &profile.outputs[0], [32, 32], &mut cache).unwrap();
    assert_eq!(at(&image, 2, 16, 3), 30, "four pixels out from the disc");
    assert_eq!(
        at(&image, 2, 0, 0),
        255,
        "the far corner is still background"
    );
    profile.padding = Padding::Infinite;
    let (image, _) =
        pack_output(&set, &profile, &profile.outputs[0], [32, 32], &mut cache).unwrap();
    assert!(blue(&image) < 60, "no background left: {}", blue(&image));
    let kinds = PlaneKinds::of(&profile.outputs[0]);
    for level in image.mip_chain(&kinds) {
        assert!(
            blue(&level) < 60,
            "{}×{} bleeds background",
            level.width,
            level.height
        );
    }
    // Without padding the first mip mixes blue into the disc's edge.
    profile.padding = Padding::Off;
    let (image, _) =
        pack_output(&set, &profile, &profile.outputs[0], [32, 32], &mut cache).unwrap();
    let chain = image.mip_chain(&kinds);
    let edge = (0..16 * 16)
        .filter(|&i| {
            let (r, b) = (to_u8(chain[1].planes[0][i]), to_u8(chain[1].planes[2][i]));
            r > 60 && b > 60
        })
        .count();
    assert!(edge > 0, "unpadded mips blend background into the edge");
    // Opacity itself is never padded.
    profile.padding = Padding::Infinite;
    let (opacity, _) =
        pack_output(&set, &profile, &profile.outputs[4], [32, 32], &mut cache).unwrap();
    assert_eq!(at(&opacity, 0, 0, 0), 0);
}

#[test]
fn uv_mask_and_base_alpha_drive_coverage() {
    let root = test_support::unique_temp_dir("pack-coverage");
    let alpha = root.join("alpha");
    fs::create_dir(&alpha).unwrap();
    rgba(&alpha.join("decal_col.png"), 8, |x, _| {
        if x < 4 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 0]
        }
    });
    let set = scan(&alpha);
    assert!(matches!(set.coverage(), Some(CoverageSource::BaseAlpha(0))));
    let profile = PackProfile::preset(EnginePreset::Unreal);
    let mut cache = SourceCache::default();
    let (image, _) = pack_output(&set, &profile, &profile.outputs[0], [8, 8], &mut cache).unwrap();
    assert_eq!(at(&image, 0, 7, 0), 255, "alpha coverage bled red outward");
    let mask = root.join("mask");
    fs::create_dir(&mask).unwrap();
    rgb(&mask.join("prop_col.png"), 8, |x, _| {
        if x >= 4 { [0, 255, 0] } else { [0, 0, 0] }
    });
    gray(&mask.join("prop_uvmask.png"), 8, |x, _| {
        if x >= 4 { 255 } else { 0 }
    });
    let set = scan(&mask);
    let role = set
        .files
        .iter()
        .find(|f| f.path.ends_with("prop_uvmask.png"))
        .unwrap()
        .role;
    assert_eq!(role, FileRole::Coverage);
    let (image, _) = pack_output(&set, &profile, &profile.outputs[0], [8, 8], &mut cache).unwrap();
    assert_eq!(at(&image, 1, 0, 0), 255);
    // No coverage source: nothing changes.
    let none = root.join("none");
    fs::create_dir(&none).unwrap();
    rgb(&none.join("wall_col.png"), 8, |_, _| [9, 9, 9]);
    let set = scan(&none);
    assert_eq!(coverage_mask(&set, [8, 8], &mut cache).unwrap(), None);
}

#[test]
fn srgb_tagged_data_sources_are_reported() {
    let root = test_support::unique_temp_dir("pack-gamma");
    write(
        &root.join("tile_rough.png"),
        PngChannels::Rgb,
        PngColorIntent::Srgb,
        4,
        |_, _| vec![90, 90, 90],
    );
    gray(&root.join("tile_ao.png"), 4, |_, _| 200);
    write(
        &root.join("tile_col.png"),
        PngChannels::Rgb,
        PngColorIntent::Srgb,
        4,
        |_, _| vec![1, 2, 3],
    );
    let set = scan(&root);
    let path = |name: &str| -> PathBuf { root.join(name) };
    assert!(png_tagged_srgb(&path("tile_rough.png")));
    assert!(!png_tagged_srgb(&path("tile_ao.png")));
    let warnings = gamma_warnings(&set, png_tagged_srgb);
    assert_eq!(
        warnings,
        vec![SetWarning::GammaEncoded {
            file: "tile_rough.png".into(),
            map: PackMap::Roughness
        }],
        "colour maps are meant to be sRGB"
    );
}
