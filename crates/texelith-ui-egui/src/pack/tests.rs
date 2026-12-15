use super::*;
use crate::test_support::{Studio, unique_temp_dir};
use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};

fn write_png(path: &std::path::Path, channels: PngChannels, size: u32, value: u8) {
    let count = match channels {
        PngChannels::Scalar => 1,
        PngChannels::Rgb => 3,
        PngChannels::Rgba => 4,
    };
    let pixels = vec![value; (size * size) as usize * count];
    let png = encode_png8(size, size, channels, PngColorIntent::Linear, &pixels).unwrap();
    std::fs::write(path, png).unwrap();
}

/// Run frames until the Pack worker is idle and the preview is current.
fn settle_pack(studio: &mut Studio) {
    for _ in 0..600 {
        studio.frame(Vec::new());
        if !studio.controls.pack.busy() && studio.controls.pack.preview_current() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("pack worker did not settle");
}

/// A set with every map, so the profile writes all six Unreal outputs.
fn write_full_set(dir: &std::path::Path) {
    for (name, channels) in [
        ("rock_col.png", PngChannels::Rgb),
        ("rock_nrm_gl.png", PngChannels::Rgb),
        ("rock_rough.png", PngChannels::Scalar),
        ("rock_metal.png", PngChannels::Scalar),
        ("rock_ao.png", PngChannels::Scalar),
        ("rock_height.png", PngChannels::Scalar),
        ("rock_opacity.png", PngChannels::Scalar),
        ("rock_emissive.png", PngChannels::Rgb),
    ] {
        write_png(&dir.join(name), channels, 8, 128);
    }
}

#[test]
fn output_folder_defaults_to_documents_and_remembers_the_choice() {
    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.controls.library.settings.pack_output = None;
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    let default = crate::controls::default_export_folder("Pack");
    assert!(default.ends_with(std::path::Path::new("Texelith").join("Pack")));
    assert_eq!(studio.controls.pack.output_folder, Some(default.clone()));
    // Adding sources never moves the output next to them.
    let root = unique_temp_dir("pack-default-folder");
    write_full_set(&root);
    studio.controls.pack_add_paths(vec![root.to_path_buf()]);
    settle_pack(&mut studio);
    assert_eq!(studio.controls.pack.output_folder, Some(default));
    // A chosen folder is remembered for the next session.
    let chosen = root.join("exports");
    studio.controls.remember_pack_output(chosen.clone());
    assert_eq!(
        studio.controls.library.settings.pack_output,
        Some(chosen.clone())
    );
    studio.controls.pack.output_folder = None;
    studio.controls.open_pack();
    assert_eq!(studio.controls.pack.output_folder, Some(chosen));
}

#[test]
fn memory_panel_and_outputs_table_fit_small_and_large_windows() {
    let root = unique_temp_dir("pack-layout");
    write_full_set(&root);
    for size in [[1152., 720.], [1920., 1080.]] {
        let mut studio = Studio::new(size, 1.);
        studio.click(studio.layout().workspace_tabs[2].unwrap().center());
        studio.controls.pack_add_paths(vec![root.to_path_buf()]);
        settle_pack(&mut studio);
        // Let the memory panel size itself to its measured rows.
        studio.settle();
        let layout = studio.controls.pack_layout().clone();
        assert_eq!(
            studio
                .controls
                .pack
                .set_vram(&studio.controls.pack.sets[0])
                .len(),
            6
        );
        let total = layout.vram_total.expect("All sets row");
        let visible = layout.vram.expect("memory panel");
        assert!(
            studio.bounds.contains_rect(total) && visible.contains_rect(total),
            "{size:?}: total row {total:?} outside {visible:?}"
        );
        // Suffix fields hold at least four characters ("ORM" is not cut).
        assert_eq!(layout.suffix_fields.len(), 6);
        assert!(
            layout
                .suffix_fields
                .iter()
                .all(|field| field.width() >= 44.),
            "{size:?}: {:?}",
            layout.suffix_fields
        );
        // The table never leaves the panel; on a large screen nothing truncates.
        let right = layout.right.unwrap();
        let inside = |rect: &egui::Rect| rect.right() <= right.right() + 0.5;
        assert!(layout.output_labels.iter().all(|(rect, _)| inside(rect)));
        assert!(layout.suffix_fields.iter().all(inside));
        if size[0] > 1600. {
            assert!(
                layout.output_labels.iter().all(|(_, truncated)| !truncated),
                "{:?}",
                layout.output_labels
            );
        }
    }
}

#[test]
fn pack_tab_and_start_card_open_the_workspace_without_touching_documents() {
    let mut studio = Studio::new([1600., 1000.], 1.);
    let revision = studio.controls.session.history().byte_count;
    let tabs = studio.layout().workspace_tabs.map(Option::unwrap);
    assert!(tabs[1].right() <= tabs[2].left());
    studio.click(tabs[2].center());
    studio.settle();
    assert!(studio.controls.pack_active());
    assert!(studio.controls.pack_layout().left.is_some());
    assert!(studio.controls.pack_layout().right.is_some());
    assert!(studio.layout().title_bar_export.is_none());
    assert!(studio.controls.session.has_document());
    assert_eq!(studio.controls.session.history().byte_count, revision);
    // Back to the material document, as it was.
    studio.click(studio.layout().workspace_tabs[0].unwrap().center());
    studio.settle();
    assert!(!studio.controls.pack_active());
    assert!(studio.layout().title_bar_export.is_some());

    studio.controls.start_screen = true;
    studio.settle();
    let card = studio.layout().start_cards[2].expect("Pack start card");
    studio.click(card.center());
    studio.settle();
    assert!(studio.controls.pack_active() && !studio.controls.start_screen);
}

#[test]
fn pack_scans_previews_and_exports_without_overwriting() {
    let root = unique_temp_dir("pack-ui");
    let sources = root.join("sources");
    std::fs::create_dir(&sources).unwrap();
    write_png(&sources.join("stone_col.png"), PngChannels::Rgb, 16, 120);
    write_png(&sources.join("stone_nrm_gl.png"), PngChannels::Rgb, 16, 128);
    write_png(
        &sources.join("stone_rough.png"),
        PngChannels::Scalar,
        16,
        200,
    );
    write_png(&sources.join("stone_ao.png"), PngChannels::Scalar, 8, 230);
    write_png(&sources.join("readme.png"), PngChannels::Scalar, 4, 0);

    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.controls.pack_add_paths(vec![sources.clone()]);
    settle_pack(&mut studio);
    let pack = &studio.controls.pack;
    assert_eq!(pack.sets.len(), 1);
    assert_eq!(pack.unrecognized, 1);
    let set = &pack.sets[0];
    assert_eq!(set.name, "stone");
    let warnings = set.warnings(&pack.profile);
    assert!(warnings.contains(&SetWarning::MixedResolutions));
    assert!(warnings.contains(&SetWarning::MissingMap(PackMap::Metallic)));
    studio.frame(Vec::new());
    let layout = studio.controls.pack_layout().clone();
    assert_eq!(layout.chips.len(), 4);
    assert!(layout.vram.is_some() && layout.preview.is_some());
    assert!(layout.output_tabs.len() >= 3);
    let preview = &studio.controls.pack.preview.as_ref().unwrap().1;
    assert_eq!(preview.size, [16, 16]);
    assert!(preview.compressed.is_none(), "PNG is lossless");

    // BC5 normals bring the compressed view.
    studio.controls.pack.set_format(1, PackFormat::DdsBc5);
    studio.controls.pack.selected_output = 1;
    settle_pack(&mut studio);
    let preview = &studio.controls.pack.preview.as_ref().unwrap().1;
    assert!(preview.compressed.is_some());

    // Reassigning a chip survives a rescan.
    let ao = studio.controls.pack.sets[0]
        .files
        .iter()
        .position(|f| f.role == FileRole::Map(PackMap::Ao))
        .unwrap();
    studio.controls.pack.set_role(0, ao, FileRole::Ignored);
    studio.controls.pack.rescan();
    settle_pack(&mut studio);
    assert_eq!(
        studio.controls.pack.sets[0].files[ao].role,
        FileRole::Ignored
    );
    studio
        .controls
        .pack
        .set_role(0, ao, FileRole::Map(PackMap::Ao));

    let output = root.join("out");
    studio.controls.pack.output_folder = Some(output.clone());
    // Base colour as sRGB DDS, ORM as UNORM KTX2.
    assert!(studio.controls.pack.set_format(0, PackFormat::DdsRgba8));
    assert!(studio.controls.pack.set_format(2, PackFormat::Ktx2));
    assert!(studio.controls.pack.profile.outputs[0].srgb);
    assert!(!studio.controls.pack.profile.outputs[2].srgb);
    studio.controls.pack.start_export(false).unwrap();
    for _ in 0..600 {
        studio.frame(Vec::new());
        if studio.controls.pack.summary.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let summary = studio
        .controls
        .pack
        .summary
        .clone()
        .expect("export finished");
    assert_eq!((summary.written, summary.files, summary.skipped), (1, 3, 0));
    let written = output.join("stone");
    let bytes = std::fs::read(written.join("T_stone_N.dds")).unwrap();
    let info = texelith_io::encoders::read_dds_info(&bytes).unwrap();
    assert_eq!((info.dxgi_format, info.mip_count), (83, 5));
    let color = std::fs::read(written.join("T_stone_D.dds")).unwrap();
    assert_eq!(
        texelith_io::encoders::read_dds_info(&color)
            .unwrap()
            .dxgi_format,
        29,
        "DXGI_FORMAT_R8G8B8A8_UNORM_SRGB"
    );
    let orm = std::fs::read(written.join("T_stone_ORM.ktx2")).unwrap();
    assert_eq!(
        texelith_io::encoders::read_ktx2_info(&orm)
            .unwrap()
            .vk_format,
        37,
        "VK_FORMAT_R8G8B8A8_UNORM"
    );

    // Without the overwrite confirmation an existing set folder is skipped.
    assert_eq!(studio.controls.pack.existing_destinations(), 1);
    studio.controls.pack.start_export(false).unwrap();
    for _ in 0..600 {
        studio.frame(Vec::new());
        if studio.controls.pack.run.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let summary = studio.controls.pack.summary.clone().unwrap();
    assert_eq!((summary.written, summary.skipped), (0, 1));
    assert_eq!(std::fs::read(written.join("T_stone_N.dds")).unwrap(), bytes);
    assert!(sources.join("stone_col.png").is_file());
}

fn wait_for_export(studio: &mut Studio) -> Summary {
    for _ in 0..600 {
        studio.frame(Vec::new());
        if studio.controls.pack.run.is_none() && studio.controls.pack.summary.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    studio
        .controls
        .pack
        .summary
        .clone()
        .expect("export finished")
}

#[test]
fn invert_chips_colour_space_warnings_and_import_note() {
    let root = unique_temp_dir("pack-a2-ui");
    let sources = root.join("sources");
    std::fs::create_dir(&sources).unwrap();
    write_full_set(&sources);
    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.click(studio.layout().workspace_tabs[2].unwrap().center());
    studio.controls.pack_add_paths(vec![sources.clone()]);
    settle_pack(&mut studio);
    studio.settle();
    let layout = studio.controls.pack_layout().clone();
    // Every channel slot of every output has a 1−x toggle.
    let slots: usize = studio
        .controls
        .pack
        .profile
        .outputs
        .iter()
        .map(|o| o.channels.len())
        .sum();
    assert_eq!(layout.invert_chips.len(), slots);
    assert_eq!(
        layout.padding.len(),
        texelith_core::pack::Padding::ALL.len()
    );
    assert!(
        layout.color_space.is_none(),
        "linear data in 8-bit PNG is normal"
    );
    assert!(layout.checklist.is_some());
    let right = layout.right.unwrap();
    assert!(
        layout
            .invert_chips
            .iter()
            .all(|(_, _, rect)| rect.right() <= right.right() + 0.5)
    );
    let (_, _, chip) = *layout
        .invert_chips
        .iter()
        .find(|(output, slot, _)| (*output, *slot) == (2, 0))
        .unwrap();
    studio.click(chip.center());
    let profile = &studio.controls.pack.profile;
    assert!(profile.outputs[2].channels[0].invert);
    assert_eq!(
        profile.preset,
        EnginePreset::Unreal,
        "invert is no Custom-only edit"
    );
    studio.click(chip.center());
    assert!(!studio.controls.pack.profile.outputs[2].channels[0].invert);
    // sRGB ticked on the ORM is a real mistake and is explained.
    studio.controls.pack.profile.outputs[2].srgb = true;
    studio.settle();
    assert!(studio.controls.pack_layout().color_space.is_some());
    studio.controls.pack.profile.outputs[2].srgb = false;

    // IMPORT.txt lands beside the textures, and only when switched on.
    let output = root.join("out");
    studio.controls.pack.output_folder = Some(output.clone());
    studio.controls.pack.start_export(false).unwrap();
    let summary = wait_for_export(&mut studio);
    assert_eq!((summary.written, summary.files), (1, 6));
    let note = std::fs::read_to_string(output.join("rock").join("IMPORT.txt")).unwrap();
    assert!(
        note.contains("T_rock_ORM.png") && note.contains("Masks (no sRGB)"),
        "{note}"
    );
    assert!(
        note.contains("T_rock_N.png") && note.contains("Normalmap"),
        "{note}"
    );
    studio.controls.pack.profile.import_notes = false;
    studio.controls.pack.start_export(true).unwrap();
    wait_for_export(&mut studio);
    assert!(!output.join("rock").join("IMPORT.txt").exists());
    assert!(output.join("rock").join("T_rock_ORM.png").is_file());
}

#[test]
fn unpack_role_and_new_presets_are_offered() {
    use texelith_core::pack::PackedLayout;
    assert!(FileRole::ALL.contains(&FileRole::Packed(PackedLayout::MASK_MAP)));
    assert!(FileRole::ALL.contains(&FileRole::Coverage));
    assert!(EnginePreset::ALL.contains(&EnginePreset::GodotTerrain3D));
    let mut pack = PackState::default();
    pack.select_preset(EnginePreset::GodotTerrain3D);
    assert_eq!(pack.profile.outputs.len(), 2);
    assert_eq!(pack.profile.outputs[1].channels.len(), 4);
    pack.select_preset(EnginePreset::Separate);
    assert_eq!(pack.profile.outputs[2].suffix, "roughness");
    for role in FileRole::ALL {
        assert!(!role_label(role).starts_with("pack-"), "{role:?}");
    }
    for preset in EnginePreset::ALL {
        assert!(!engine_label(preset).starts_with("pack-"));
        let profile = PackProfile::preset(preset);
        for line in checklist_lines(&profile, None) {
            assert!(!line.starts_with("pack-"), "{preset:?}: {line}");
        }
        let mut ticked = profile.clone();
        ticked
            .outputs
            .iter_mut()
            .for_each(|output| output.srgb = true);
        for (index, issue) in texelith_core::pack::color_space_issues(&ticked) {
            assert!(!color_space_text(&ticked.outputs[index], issue).starts_with("pack-"));
        }
    }
}

#[test]
fn formats_adapt_normals_and_refuse_channel_mismatches() {
    let mut pack = PackState::default();
    assert!(pack.set_format(1, PackFormat::DdsBc5));
    assert_eq!(pack.profile.outputs[1].channels.len(), 2);
    assert!(pack.set_format(1, PackFormat::Png8));
    assert_eq!(pack.profile.outputs[1].channels.len(), 3);
    // A colour output cannot become single-channel BC4.
    assert!(!pack.format_fits(0, PackFormat::DdsBc4));
    assert!(!pack.set_format(0, PackFormat::DdsBc4));
    assert!(pack.set_format(0, PackFormat::Ktx2));
    assert!(pack.profile.outputs[0].srgb);
    assert!(pack.set_format(0, PackFormat::Png16));
    assert!(!pack.profile.outputs[0].srgb);
    // Custom keeps the layouts; another engine replaces them.
    pack.select_preset(EnginePreset::Custom);
    assert_eq!(pack.profile.outputs[0].format, PackFormat::Png16);
    pack.select_preset(EnginePreset::Godot);
    assert_eq!(pack.profile.outputs[2].suffix, "orm");
    assert_eq!(pack.profile.naming, "{name}_{map}");
}

#[test]
fn display_isolates_channels_and_amplifies_differences() {
    let preview = PreviewImages {
        size: [2, 1],
        original: vec![200, 100, 50, 7, 10, 20, 30, 40],
        compressed: Some(vec![190, 100, 50, 4, 10, 20, 30, 40]),
        notes: vec![],
    };
    let view = |channel, compressed, difference| View {
        channel,
        compressed,
        difference,
    };
    assert_eq!(
        center::display_pixels(&preview, view(None, false, false)),
        [200, 100, 50, 255, 10, 20, 30, 255]
    );
    assert_eq!(
        center::display_pixels(&preview, view(Some(3), false, false))[..4],
        [7, 7, 7, 255]
    );
    assert_eq!(
        center::display_pixels(&preview, view(None, true, false))[..4],
        [190, 100, 50, 255]
    );
    assert_eq!(
        center::display_pixels(&preview, view(None, true, true))[..4],
        [80, 0, 0, 255]
    );
    assert_eq!(
        center::display_pixels(&preview, view(Some(0), false, true))[..4],
        [80, 80, 80, 255]
    );
    assert_eq!(
        center::display_pixels(&preview, view(Some(3), false, true))[..4],
        [24, 24, 24, 255]
    );
}

#[test]
fn pack_preview_and_vram_follow_bc7_and_bc1_selection() {
    let root = unique_temp_dir("pack-colour-codecs");
    let rgba: Vec<u8> = (0..16)
        .flat_map(|y| (0..16).flat_map(move |x| [x * 13, y * 15, 96]))
        .collect();
    let png = encode_png8(16, 16, PngChannels::Rgb, PngColorIntent::Srgb, &rgba).unwrap();
    std::fs::write(root.join("stone_albedo.png"), png).unwrap();

    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.controls.open_pack();
    studio.controls.pack_add_paths(vec![root.to_path_buf()]);
    let mut differences = Vec::new();
    for (format, bytes) in [(PackFormat::DdsBc7, 368), (PackFormat::DdsBc1, 184)] {
        assert!(studio.controls.pack.set_format(0, format));
        settle_pack(&mut studio);
        let pack = &studio.controls.pack;
        let preview = &pack.preview.as_ref().unwrap().1;
        assert!(preview.compressed.is_some());
        let view = View {
            difference: true,
            ..View::default()
        };
        differences.push(center::display_pixels(preview, view));
        assert_eq!(pack.set_vram(pack.selected().unwrap())[0], (0, bytes));
    }
    assert_ne!(differences[0], differences[1]);
}
