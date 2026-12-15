use std::path::PathBuf;
use texelith_core::{Component, NormalConvention, pack::*};

fn file(name: &str, role: FileRole, size: u32) -> PackSetFile {
    PackSetFile {
        path: PathBuf::from(name),
        role,
        convention: None,
        priority: 0,
        dimensions: Some([size, size]),
        error: None,
    }
}

#[test]
fn vram_sums_every_mip_level_by_pixel_or_block_size() {
    assert_eq!(mip_count([4096, 1024]), 13);
    assert_eq!(mip_count([1, 1]), 1);
    assert_eq!(
        mip_extents([5, 3], true),
        vec![[5, 3], [2, 1], [1, 1]],
        "floor halving down to 1×1"
    );
    // RGBA8 4×4 with mips: 64 + 16 + 4 bytes.
    let rgba = GpuLayout::of(PackFormat::DdsRgba8, 4);
    assert_eq!(texture_bytes(rgba, [4, 4], true), 84);
    assert_eq!(texture_bytes(rgba, [4, 4], false), 64);
    // RGB pads to four bytes; gray stays one.
    assert_eq!(
        GpuLayout::of(PackFormat::Png8, 3),
        GpuLayout::Uncompressed { bytes_per_pixel: 4 }
    );
    assert_eq!(
        GpuLayout::of(PackFormat::Png16, 1),
        GpuLayout::Uncompressed { bytes_per_pixel: 2 }
    );
    assert_eq!(
        GpuLayout::of(PackFormat::Exr32, 4),
        GpuLayout::Uncompressed {
            bytes_per_pixel: 16
        }
    );
    // BC5 2048² with mips: every level at least one 16-byte block.
    let bc5 = GpuLayout::of(PackFormat::DdsBc5, 2);
    let expected: u64 = (0..12)
        .map(|level| {
            let d = (2048u64 >> level).max(1);
            d.div_ceil(4) * d.div_ceil(4) * 16
        })
        .sum();
    assert_eq!(texture_bytes(bc5, [2048, 2048], true), expected);
    assert_eq!(texture_bytes(bc5, [2048, 2048], false), 2048 * 2048);
    // BC4 is half of BC5.
    let bc4 = GpuLayout::of(PackFormat::Ktx2Bc4, 1);
    assert_eq!(texture_bytes(bc4, [1024, 1024], false), 1024 * 1024 / 2);
    // Non-multiple-of-four extents round up to whole blocks.
    assert_eq!(bc4.level_bytes(5, 3), 2 * 8);
    let output = PackOutput {
        mips: false,
        ..PackProfile::preset(EnginePreset::Unreal).outputs[2].clone()
    };
    assert_eq!(output_vram(&output, [2048, 2048]), 2048 * 2048 * 4);
}

#[test]
fn unreal_orm_and_unity_mask_map_channel_order() {
    let unreal = PackProfile::preset(EnginePreset::Unreal);
    assert_eq!(unreal.normal_convention(), NormalConvention::DirectX);
    let suffixes: Vec<_> = unreal.outputs.iter().map(|o| o.suffix.as_str()).collect();
    assert_eq!(&suffixes[..3], ["D", "N", "ORM"]);
    let orm = &unreal.outputs[2];
    assert_eq!(
        orm.channels,
        vec![
            PackChannel::map(PackMap::Ao, Component::R),
            PackChannel::map(PackMap::Roughness, Component::R),
            PackChannel::map(PackMap::Metallic, Component::R),
        ]
    );
    assert!(!orm.srgb && unreal.outputs[0].srgb && unreal.outputs[1].normal);

    let unity = PackProfile::preset(EnginePreset::UnityUrpHdrp);
    assert_eq!(unity.normal_convention(), NormalConvention::OpenGl);
    let mask = unity
        .outputs
        .iter()
        .find(|o| o.suffix == "MaskMap")
        .unwrap();
    assert_eq!(
        mask.channels,
        vec![
            PackChannel::map(PackMap::Metallic, Component::R),
            PackChannel::map(PackMap::Ao, Component::R),
            PackChannel::constant(1.0),
            PackChannel::map(PackMap::Roughness, Component::R).inverted(),
        ]
    );
    let builtin = PackProfile::preset(EnginePreset::UnityBuiltIn);
    let metallic = &builtin.outputs[2];
    assert_eq!(metallic.channels.len(), 4);
    assert!(metallic.channels[3].invert);
    let godot = PackProfile::preset(EnginePreset::Godot);
    assert_eq!(godot.outputs[2].channels, orm.channels);
    for preset in EnginePreset::ALL {
        PackProfile::preset(preset).validate().unwrap();
    }
}

#[test]
fn profile_round_trips_through_json_and_validates() {
    let mut profile = PackProfile::preset(EnginePreset::Custom);
    profile.resize = ResizePolicy::MaxSize(2048);
    profile.normal = NormalTarget::OpenGl;
    profile.naming = "{name}_{res}_{map}".into();
    profile.outputs[1].format = PackFormat::DdsBc5;
    profile.outputs[1].channels.truncate(2);
    profile.outputs[1].srgb = false;
    profile.validate().unwrap();
    let json = serde_json::to_string_pretty(&profile).unwrap();
    let back: PackProfile = serde_json::from_str(&json).unwrap();
    assert_eq!(back, profile);
    // Defaults fill fields a hand-written profile leaves out.
    let minimal: PackProfile = serde_json::from_str(
        r#"{"version":1,"preset":"Godot","naming":"{name}_{map}","outputs":[
            {"label":"Height","suffix":"h","channels":[{"source":{"Map":["Height","R"]}}],"format":"Png16"}]}"#,
    )
    .unwrap();
    assert!(minimal.convert_gloss && minimal.outputs[0].mips && minimal.outputs[0].enabled);
    minimal.validate().unwrap();

    let mut bad = profile.clone();
    bad.outputs[1].channels.push(PackChannel::constant(1.0));
    assert_eq!(bad.validate(), Err(ProfileError::ChannelCount));
    let mut bad = profile.clone();
    bad.naming = "{name}_{index}".into();
    assert_eq!(bad.validate(), Err(ProfileError::NamingTemplate));
    let mut bad = profile.clone();
    bad.outputs[0].suffix = "N".into();
    bad.outputs[1].format = PackFormat::Png8;
    bad.outputs[1].channels = profile.outputs[0].channels.clone();
    assert_eq!(bad.validate(), Err(ProfileError::DuplicateName));
    let mut bad = profile;
    bad.version = PACK_PROFILE_VERSION + 1;
    assert_eq!(bad.validate(), Err(ProfileError::Version));
}

#[test]
fn naming_template_expands_tokens_and_resolution() {
    assert_eq!(resolution_token([2048, 1024]), "2K");
    assert_eq!(resolution_token([1000, 512]), "1000");
    assert_eq!(
        expand_pack_name("T_{name}_{map}_{res}", "Brick", "ORM", "4K").unwrap(),
        "T_Brick_ORM_4K"
    );
    assert!(expand_pack_name("{name}/{map}", "a", "b", "1K").is_err());
    assert!(expand_pack_name("{name}_{oops}", "a", "b", "1K").is_err());
}

#[test]
fn resize_policies_keep_aspect_and_pick_powers_of_two() {
    assert_eq!(ResizePolicy::Keep.target([3000, 1500]), [3000, 1500]);
    assert_eq!(
        ResizePolicy::MaxSize(1024).target([4096, 2048]),
        [1024, 512]
    );
    assert_eq!(
        ResizePolicy::MaxSize(4096).target([2048, 2048]),
        [2048, 2048]
    );
    assert_eq!(
        ResizePolicy::NearestPowerOfTwo.target([3000, 1500]),
        [2048, 1024]
    );
    assert_eq!(
        ResizePolicy::NearestPowerOfTwo.target([3072, 96]),
        [4096, 128]
    );
    assert_eq!(ResizePolicy::Keep.target([16384, 8192]), [8192, 4096]);
}

#[test]
fn set_resolves_maps_and_reports_warnings() {
    use PackMap::*;
    let mut set = PackSet {
        name: "rock".into(),
        files: vec![
            file("rock_col.png", FileRole::Map(BaseColor), 2048),
            file("rock_nrm.png", FileRole::Map(Normal), 2048),
            file("rock_gloss.png", FileRole::Gloss, 1024),
            file("rock_arm.png", FileRole::Orm, 2048),
            file("rock_col_copy.png", FileRole::Map(BaseColor), 2048),
            file("rock_cavity.png", FileRole::Ignored, 2048),
        ],
        normal_source: None,
    };
    // Own file before gloss before packed.
    assert_eq!(
        set.resolve(Roughness),
        Some(MapSource {
            file: 2,
            tap: SourceTap::Gloss
        })
    );
    assert_eq!(
        set.resolve(Ao),
        Some(MapSource {
            file: 3,
            tap: SourceTap::Packed(Component::R)
        })
    );
    assert_eq!(set.duplicates(), vec![4]);
    assert_eq!(set.extent(), Some([2048, 2048]));
    let profile = PackProfile::preset(EnginePreset::Unreal);
    let warnings = set.warnings(&profile);
    assert!(warnings.contains(&SetWarning::MixedResolutions));
    assert!(warnings.contains(&SetWarning::Gloss { converted: true }));
    assert!(warnings.contains(&SetWarning::UnknownNormalConvention));
    assert!(warnings.contains(&SetWarning::Duplicate("rock_col_copy.png".into())));
    // Optional height/opacity/emissive outputs are skipped, not reported.
    assert!(
        !warnings
            .iter()
            .any(|w| matches!(w, SetWarning::MissingMap(_)))
    );
    set.files[3].role = FileRole::Ignored;
    let warnings = set.warnings(&profile);
    assert!(warnings.contains(&SetWarning::MissingMap(Ao)));
    assert!(warnings.contains(&SetWarning::MissingMap(Metallic)));
    set.normal_source = Some(NormalConvention::OpenGl);
    assert!(
        !set.warnings(&profile)
            .contains(&SetWarning::UnknownNormalConvention)
    );
    assert_eq!(PackMap::Ao.default_value(Component::R), 1.0);
    assert_eq!(PackMap::Height.default_value(Component::R), 0.5);
}
