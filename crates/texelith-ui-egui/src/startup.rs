use std::{ffi::OsString, path::PathBuf, sync::Arc};
use texelith_core::MaskSource;

use crate::platform;

/// The headless subcommands, chosen before the window's own arguments are read.
#[path = "cli/mod.rs"]
pub mod cli;

/// Shipped Windows builds of the desktop app are GUI-subsystem programs and
/// start without a console. When started from a terminal, connect stdout and
/// stderr to that terminal so argument errors and forwarded commands can print.
/// Redirected handles, such as a pipe or a file, are kept as they are.
#[cfg(windows)]
pub fn attach_parent_console() {
    use std::{ffi::c_void, os::windows::io::IntoRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetStdHandle(which: u32, handle: *mut c_void) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    let missing = |which: u32| {
        // SAFETY: GetStdHandle has no preconditions.
        let handle = unsafe { GetStdHandle(which) };
        handle.is_null() || handle as isize == -1
    };
    if !missing(STD_OUTPUT_HANDLE) && !missing(STD_ERROR_HANDLE) {
        return;
    }
    // SAFETY: no preconditions; it fails without a parent console or when
    // this process already has one.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return;
    }
    let Ok(console) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("CONOUT$")
    else {
        return;
    };
    // The handle stays open for the life of the process, as standard handles do.
    let console = console.into_raw_handle();
    for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        if missing(which) {
            // SAFETY: `console` is a valid console output handle owned for the
            // rest of the process; std reads the standard handle on each write.
            unsafe { SetStdHandle(which, console) };
        }
    }
}

/// No console to attach outside Windows.
#[cfg(not(windows))]
pub fn attach_parent_console() {}

#[cfg(test)]
mod readme_tests {
    use super::Config;

    #[test]
    fn readme_captures_require_input_destination_and_native_scale() {
        let args = [
            "--readme-snapshots",
            "--input",
            "photo.jpg",
            "--ui-snapshot",
            "captures",
        ];
        let config = Config::parse(args.map(str::to_owned)).unwrap();
        assert!(config.studio_snapshots && config.readme_snapshots);
        assert_eq!(config.studio_snapshot_size, Some([1920, 1080]));
        assert_eq!(config.scale, "1.0");
        for invalid in [
            vec!["--readme-snapshots"],
            vec!["--readme-snapshots", "--input", "photo.jpg"],
            vec!["--readme-snapshots", "--ui-snapshot", "captures"],
            [args.as_slice(), &["--scale", "1.5"]].concat(),
            [args.as_slice(), &["--studio-snapshot-size", "1280x800"]].concat(),
        ] {
            assert!(Config::parse(invalid.into_iter().map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn gallery_captures_need_a_base_photo_and_native_scale() {
        let args = [
            "--gallery-snapshots",
            "brick.jpg",
            "--input",
            "rock.jpg",
            "--ui-snapshot",
            "captures",
        ];
        let config = Config::parse(args.map(str::to_owned)).unwrap();
        assert_eq!(config.gallery_snapshots, Some("brick.jpg".into()));
        assert!(config.studio_snapshots && !config.readme_snapshots);
        assert_eq!(config.studio_snapshot_size, Some([1920, 1080]));
        for invalid in [
            vec!["--gallery-snapshots"],
            vec![
                "--gallery-snapshots",
                "brick.jpg",
                "--ui-snapshot",
                "captures",
            ],
            [args.as_slice(), &["--scale", "1.5"]].concat(),
            [args.as_slice(), &["--readme-snapshots"]].concat(),
            [args.as_slice(), &["--studio-snapshot-size", "1280x800"]].concat(),
            [args.as_slice(), &["--gallery-pack", "photos"]].concat(),
        ] {
            assert!(Config::parse(invalid.into_iter().map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn pack_and_trim_gallery_captures_require_an_isolated_native_session() {
        for flag in ["--gallery-pack", "--gallery-trim"] {
            let args = [flag, "photos", "--ui-snapshot", "captures"];
            let config = Config::parse(args.map(str::to_owned)).unwrap();
            assert!(config.studio_snapshots);
            assert_eq!(config.studio_snapshot_size, Some([1920, 1080]));
            assert_eq!(config.scale, "1.0");
            assert_eq!(config.gallery_pack.is_some(), flag == "--gallery-pack");
            assert_eq!(config.gallery_trim.is_some(), flag == "--gallery-trim");
            for extra in [
                ["--scale", "1.5"],
                ["--input", "photo.jpg"],
                ["--studio-snapshot-size", "1280x800"],
            ] {
                let invalid = [args.as_slice(), &extra].concat();
                assert!(Config::parse(invalid.into_iter().map(str::to_owned)).is_err());
            }
            assert!(Config::parse([flag, "photos"].map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn daily_loop_captures_name_a_part_and_need_the_brick_photo() {
        let args = [
            "--snapshot-daily-loop",
            "cube",
            "--input",
            "brick.jpg",
            "--ui-snapshot",
            "captures",
        ];
        let config = Config::parse(args.map(str::to_owned)).unwrap();
        assert_eq!(config.snapshot_daily_loop.as_deref(), Some("cube"));
        assert!(config.studio_snapshots);
        assert_eq!(config.studio_snapshot_size, Some([1600, 900]));
        for invalid in [
            vec!["--snapshot-daily-loop"],
            vec!["--snapshot-daily-loop", "cube"],
            vec!["--snapshot-daily-loop", "walls", "--input", "brick.jpg"],
        ] {
            assert!(Config::parse(invalid.into_iter().map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn material_layer_and_decal_snapshots_require_the_readme_capture_path() {
        for flag in ["--snapshot-decal", "--snapshot-material"] {
            assert!(Config::parse([flag, "photo.png"].map(str::to_owned)).is_err());
        }
        let args = [
            "--readme-snapshots",
            "--input",
            "photo.jpg",
            "--ui-snapshot",
            "captures",
            "--snapshot-decal",
            "stamp.png",
            "--snapshot-material",
            "rock.jpg",
        ];
        let config = Config::parse(args.map(str::to_owned)).unwrap();
        assert_eq!(config.snapshot_decal, Some("stamp.png".into()));
        assert_eq!(config.snapshot_material, Some("rock.jpg".into()));
        assert_eq!(config.studio_snapshot_size, Some([1920, 1080]));
    }

    #[test]
    fn smart_snapshots_require_a_builtin_id_and_the_readme_capture_path() {
        let args = [
            "--readme-snapshots",
            "--input",
            "photo.jpg",
            "--ui-snapshot",
            "captures",
            "--snapshot-smart",
            "edge-wear",
        ];
        let config = Config::parse(args.map(str::to_owned)).unwrap();
        assert_eq!(
            crate::library::smart::BUILTINS[config.snapshot_smart.unwrap()].id,
            "edge-wear",
        );
        assert!(Config::parse(args[1..].iter().copied().map(str::to_owned)).is_err());
        assert!(Config::parse(args[..6].iter().copied().map(str::to_owned)).is_err());
        let mut unknown = args;
        unknown[6] = "user-package";
        assert!(Config::parse(unknown.map(str::to_owned)).is_err());
    }

    #[test]
    fn mask_snapshots_require_the_material_stage() {
        let args = [
            "--readme-snapshots",
            "--input",
            "photo.jpg",
            "--ui-snapshot",
            "captures",
            "--snapshot-mask",
        ];
        assert_eq!(
            Config::parse(args.map(str::to_owned)).unwrap_err(),
            "--snapshot-mask requires --snapshot-material"
        );
        let with_material = [args.as_slice(), &["--snapshot-material", "rock.jpg"]].concat();
        let defaults = Config::parse(with_material.iter().copied().map(str::to_owned)).unwrap();
        assert!(defaults.snapshot_mask);
        assert_eq!(defaults.snapshot_mask_source, None);
        assert_eq!(defaults.snapshot_mask_breakup, None);

        let options = [
            with_material.as_slice(),
            &[
                "--snapshot-mask-source",
                "ao",
                "--snapshot-mask-breakup",
                "0.3",
            ],
        ]
        .concat();
        let config = Config::parse(options.into_iter().map(str::to_owned)).unwrap();
        assert_eq!(
            config.snapshot_mask_source,
            Some(texelith_core::MaskSource::AmbientOcclusion)
        );
        assert_eq!(config.snapshot_mask_breakup, Some(0.3));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotSurface {
    Liquid,
    Noise,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub studio_resize_smoke: bool,
    pub readme_snapshots: bool,
    pub snapshot_decal: Option<PathBuf>,
    pub snapshot_material: Option<PathBuf>,
    pub snapshot_smart: Option<usize>,
    pub smart_thumbnail_dir: Option<PathBuf>,
    pub panel_cleanup_snapshots: bool,
    pub mix_snapshots: bool,
    pub mix_base_snapshots: bool,
    pub library_menu_snapshots: bool,
    pub painting_snapshots: bool,
    pub mix_start_snapshots: bool,
    pub panel_click_snapshots: bool,
    pub layer_tools_snapshots: bool,
    pub viewport_snapshots: bool,
    pub send_snapshots: bool,
    pub snapshot_mask: bool,
    pub snapshot_mask_image: Option<PathBuf>,
    pub snapshot_uv_mesh: Option<PathBuf>,
    pub snapshot_model: Option<PathBuf>,
    pub snapshot_displacement: Option<PathBuf>,
    pub snapshot_weathering: bool,
    /// Tone mapping, PBR validator and triplanar evidence (`--snapshot-quick-wins`).
    pub snapshot_quick_wins: bool,
    pub snapshot_trim: bool,
    /// The Mix daily-loop evidence (`--snapshot-daily-loop <part>`, A-1):
    /// `brick`, `rock`, `misc`, `cube` or `all`.
    pub snapshot_daily_loop: Option<String>,
    /// Pack & optimize evidence from the CC0 photos in this folder (`--snapshot-pack`).
    pub snapshot_pack: Option<PathBuf>,
    /// Pack polish and recovery evidence from the CC0 photos in this folder
    /// (`--snapshot-a2`).
    pub snapshot_a2: Option<PathBuf>,
    pub snapshot_flatten: bool,
    pub snapshot_surface: Option<SnapshotSurface>,
    pub snapshot_atlas: Option<PathBuf>,
    pub snapshot_placement: Option<PathBuf>,
    pub snapshot_channels: Option<PathBuf>,
    pub snapshot_blend_modes: bool,
    /// The README Mix gallery: this photo layered over the `--input` base.
    pub gallery_snapshots: Option<PathBuf>,
    pub gallery_pack: Option<PathBuf>,
    pub gallery_trim: Option<PathBuf>,
    pub snapshot_mask_source: Option<MaskSource>,
    pub snapshot_mask_breakup: Option<f32>,
    pub studio_snapshots: bool,
    pub studio_snapshot_size: Option<[u32; 2]>,
    pub studio_snapshot_only: Option<String>,
    pub debug_layers: bool,
    pub projects_smoke: bool,
    pub workflow_smoke: bool,
    pub projects_snapshots: bool,
    pub mvp_smoke: bool,
    pub batch_smoke: bool,
    pub export_smoke: bool,
    pub packing_smoke: bool,
    pub packing_snapshots: bool,
    pub export_snapshots: bool,
    pub viewport: bool,
    pub viewport_mesh: String,
    pub simple_layout_smoke: bool,
    pub inspectors_smoke: bool,
    pub input_smoke: bool,
    pub input_snapshots: bool,
    pub locale: String,
    pub render_smoke: bool,
    pub command_smoke: bool,
    pub ui_snapshot: Option<PathBuf>,
    pub scale: String,
    pub backend: String,
    pub adapter_name: Option<String>,
    pub replace_texture_every_frame: bool,
    pub frames: u64,
    pub report: Option<PathBuf>,
    pub input: Option<PathBuf>,
    pub integration_smoke: bool,
    pub save_normal: Option<PathBuf>,
    pub preview_height: bool,
    pub perf_scenario: bool,
    pub size: u32,
    pub duration_seconds: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            studio_resize_smoke: false,
            readme_snapshots: false,
            snapshot_decal: None,
            snapshot_material: None,
            snapshot_smart: None,
            smart_thumbnail_dir: None,
            panel_cleanup_snapshots: false,
            mix_snapshots: false,
            mix_base_snapshots: false,
            library_menu_snapshots: false,
            painting_snapshots: false,
            mix_start_snapshots: false,
            panel_click_snapshots: false,
            layer_tools_snapshots: false,
            viewport_snapshots: false,
            send_snapshots: false,
            snapshot_mask: false,
            snapshot_mask_image: None,
            snapshot_uv_mesh: None,
            snapshot_model: None,
            snapshot_displacement: None,
            snapshot_weathering: false,
            snapshot_quick_wins: false,
            snapshot_trim: false,
            snapshot_daily_loop: None,
            snapshot_pack: None,
            snapshot_a2: None,
            snapshot_flatten: false,
            snapshot_surface: None,
            snapshot_atlas: None,
            snapshot_placement: None,
            snapshot_channels: None,
            snapshot_blend_modes: false,
            gallery_snapshots: None,
            gallery_pack: None,
            gallery_trim: None,
            snapshot_mask_source: None,
            snapshot_mask_breakup: None,
            studio_snapshots: false,
            studio_snapshot_size: None,
            studio_snapshot_only: None,
            debug_layers: false,
            projects_smoke: false,
            workflow_smoke: false,
            projects_snapshots: false,
            mvp_smoke: false,
            batch_smoke: false,
            export_smoke: false,
            packing_smoke: false,
            packing_snapshots: false,
            export_snapshots: false,
            viewport: false,
            viewport_mesh: "preview-ball".into(),
            simple_layout_smoke: false,
            inspectors_smoke: false,
            input_smoke: false,
            input_snapshots: false,
            locale: "en-US".into(),
            render_smoke: false,
            command_smoke: false,
            ui_snapshot: None,
            scale: "1.0".into(),
            backend: platform::default_backend().into(),
            adapter_name: None,
            replace_texture_every_frame: false,
            frames: 180,
            report: None,
            input: None,
            integration_smoke: false,
            save_normal: None,
            preview_height: false,
            perf_scenario: false,
            size: 4096,
            duration_seconds: 10,
        }
    }
}

impl Config {
    #[cfg(any(test, feature = "harness"))]
    pub(crate) fn gallery_capture(&self) -> bool {
        self.gallery_snapshots.is_some()
            || self.gallery_pack.is_some()
            || self.gallery_trim.is_some()
    }

    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        Self::parse_os(args.into_iter().map(OsString::from))
    }

    /// Parse native arguments without converting filesystem paths to Unicode.
    /// Explicit backend selection takes precedence over WGPU_BACKEND, then the OS default.
    pub fn parse_os(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut config = Self::default();
        let mut explicit_backend = false;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let arg = arg.to_str().ok_or("argument names must be Unicode text")?;
            match arg {
                "--locale" => {
                    config.locale = next_text(&mut args, "--locale")?;
                    if !["en-US", "tr-TR"].contains(&config.locale.as_str()) {
                        return Err("--locale must be en-US or tr-TR".into());
                    }
                }
                "--viewport" => config.viewport = true,
                "--viewport-mesh" => {
                    config.viewport_mesh = next_text(&mut args, "--viewport-mesh")?;
                    if ![
                        "preview-ball",
                        "rounded-cube",
                        "plane",
                        "cube",
                        "sphere",
                        "cylinder",
                    ]
                    .contains(&config.viewport_mesh.as_str())
                    {
                        return Err("unknown viewport mesh".into());
                    }
                    config.viewport = true;
                }
                "--input-snapshots" => config.input_snapshots = true,
                "--packing-snapshots" => config.packing_snapshots = true,
                "--export-snapshots" => config.export_snapshots = true,
                "--projects-snapshots" => config.projects_snapshots = true,
                "--mvp-smoke" => {
                    let scenario = next_text(&mut args, "--mvp-smoke")?;
                    if scenario != "maps"
                        && scenario != "simple_layout"
                        && scenario != "inspectors"
                        && scenario != "input"
                        && scenario != "viewport"
                        && scenario != "export"
                        && scenario != "packing_ui"
                        && scenario != "batch"
                        && scenario != "projects"
                        && scenario != "workflow"
                    {
                        return Err("unknown --mvp-smoke scenario".into());
                    }
                    config.export_smoke = scenario == "export";
                    config.projects_smoke = scenario == "projects";
                    config.workflow_smoke = scenario == "workflow";
                    config.batch_smoke = scenario == "batch";
                    config.packing_smoke = scenario == "packing_ui";
                    config.viewport = scenario == "viewport";
                    config.simple_layout_smoke = scenario == "simple_layout";
                    config.inspectors_smoke = scenario == "inspectors";
                    config.input_smoke = scenario == "input";
                    config.mvp_smoke = true;
                }
                "--perf-scenario" => {
                    if next_text(&mut args, "--perf-scenario")? != "normal-drag" {
                        return Err("--perf-scenario requires normal-drag".into());
                    }
                    config.perf_scenario = true;
                }
                "--size" => {
                    config.size = next_text(&mut args, "--size")?
                        .parse()
                        .map_err(|_| "invalid --size")?
                }
                "--duration-seconds" => {
                    config.duration_seconds = next_text(&mut args, "--duration-seconds")?
                        .parse()
                        .map_err(|_| "duration must be an integer")?
                }
                "--render-smoke" => config.render_smoke = true,
                "--integration-smoke" => config.integration_smoke = true,
                "--preview-height" => config.preview_height = true,
                "--input" => config.input = Some(args.next().ok_or("missing --input path")?.into()),
                "--save-normal" => {
                    config.save_normal =
                        Some(args.next().ok_or("missing --save-normal path")?.into())
                }
                "--command-smoke" => config.command_smoke = true,
                "--ui-snapshot" => {
                    config.ui_snapshot =
                        Some(args.next().ok_or("missing --ui-snapshot directory")?.into())
                }
                "--studio-snapshots" => config.studio_snapshots = true,
                "--send-to-mix-snapshots" => {
                    config.send_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--mix-snapshots" => {
                    config.studio_snapshots = true;
                    config.mix_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--studio-resize-smoke" => config.studio_resize_smoke = true,
                "--readme-snapshots" => {
                    config.readme_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1920, 1080]);
                }
                "--snapshot-decal" => {
                    config.snapshot_decal =
                        Some(args.next().ok_or("missing decal image path")?.into());
                }
                "--snapshot-material" => {
                    config.snapshot_material = Some(
                        args.next()
                            .ok_or("missing material photo or PBR set folder")?
                            .into(),
                    );
                }
                "--snapshot-smart" => {
                    let id = next_text(&mut args, "--snapshot-smart")?;
                    config.snapshot_smart = Some(
                        crate::library::smart::builtin_index(&id)
                            .ok_or_else(|| format!("Unknown built-in smart material: {id}"))?,
                    );
                }
                "--smart-thumbnail-dir" => {
                    config.smart_thumbnail_dir = Some(PathBuf::from(next_text(
                        &mut args,
                        "--smart-thumbnail-dir",
                    )?));
                }
                "--panel-cleanup-snapshots" => config.panel_cleanup_snapshots = true,
                "--snapshot-mask" => config.snapshot_mask = true,
                "--snapshot-mask-image" => {
                    config.snapshot_mask_image =
                        Some(args.next().ok_or("missing mask image path")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--snapshot-uv-mesh" => {
                    config.snapshot_uv_mesh =
                        Some(args.next().ok_or("missing UV mesh path")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--snapshot-model" => {
                    config.snapshot_model =
                        Some(args.next().ok_or("missing Model mesh path")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 900]);
                }
                "--snapshot-displacement" => {
                    config.snapshot_displacement =
                        Some(args.next().ok_or("missing displacement model path")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 900]);
                }
                "--mix-base-snapshots" => {
                    config.mix_base_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 900]);
                }
                "--library-menu-snapshots" => {
                    config.library_menu_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1440, 900]);
                }
                "--mix-start-snapshots" => {
                    config.mix_start_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                // Starts on the start screen and maximizes the window, as reported.
                "--panel-click-snapshots" => {
                    config.panel_click_snapshots = true;
                    config.studio_snapshots = true;
                }
                "--painting-snapshots" => {
                    config.painting_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--viewport-snapshots" => {
                    config.viewport_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 900]);
                }
                "--layer-tools-snapshots" => {
                    config.layer_tools_snapshots = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1100]);
                }
                option @ ("--snapshot-liquid" | "--snapshot-noise") => {
                    config.snapshot_surface = Some(if option == "--snapshot-liquid" {
                        SnapshotSurface::Liquid
                    } else {
                        SnapshotSurface::Noise
                    });
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--snapshot-quick-wins" => {
                    config.snapshot_quick_wins = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 900]);
                }
                "--snapshot-trim" => {
                    config.snapshot_trim = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--snapshot-daily-loop" => {
                    let part = next_text(&mut args, "--snapshot-daily-loop")?;
                    if !["brick", "rock", "misc", "cube", "all"].contains(&part.as_str()) {
                        return Err(
                            "--snapshot-daily-loop takes brick, rock, misc, cube or all".into()
                        );
                    }
                    config.snapshot_daily_loop = Some(part);
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 900]);
                }
                "--snapshot-weathering" => {
                    config.snapshot_weathering = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--snapshot-flatten" => {
                    config.snapshot_flatten = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--snapshot-channels" => {
                    config.snapshot_channels =
                        Some(args.next().ok_or("missing surface photo")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--snapshot-blend-modes" => {
                    config.snapshot_blend_modes = true;
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--gallery-snapshots" => {
                    config.gallery_snapshots =
                        Some(args.next().ok_or("missing gallery layer photo")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1920, 1080]);
                }
                "--gallery-pack" | "--gallery-trim" => {
                    let photos = args.next().ok_or("missing gallery photo folder")?.into();
                    if arg == "--gallery-pack" {
                        config.gallery_pack = Some(photos);
                    } else {
                        config.gallery_trim = Some(photos);
                    }
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1920, 1080]);
                }
                "--snapshot-pack" => {
                    config.snapshot_pack = Some(args.next().ok_or("missing photo folder")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--snapshot-a2" => {
                    config.snapshot_a2 = Some(args.next().ok_or("missing photo folder")?.into());
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--snapshot-atlas" => {
                    config.snapshot_atlas = Some(args.next().ok_or("missing atlas folder")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1280, 800]);
                }
                "--snapshot-placement" => {
                    config.snapshot_placement =
                        Some(args.next().ok_or("missing placement photo")?.into());
                    config.studio_snapshots = true;
                    config.studio_snapshot_size = Some([1600, 1000]);
                }
                "--snapshot-mask-source" => {
                    let source = match next_text(&mut args, "--snapshot-mask-source")?.as_str() {
                        "edges" => MaskSource::Edges,
                        "cavities" => MaskSource::Cavities,
                        "ao" => MaskSource::AmbientOcclusion,
                        "height" => MaskSource::Height,
                        _ => {
                            return Err(
                                "--snapshot-mask-source must be edges, cavities, ao or height"
                                    .into(),
                            );
                        }
                    };
                    config.snapshot_mask_source = Some(source);
                }
                "--snapshot-mask-breakup" => {
                    let invalid = "--snapshot-mask-breakup must be a number in 0..=1";
                    let value = next_text(&mut args, "--snapshot-mask-breakup")?
                        .parse::<f32>()
                        .map_err(|_| invalid)?;
                    if !(0.0..=1.0).contains(&value) {
                        return Err(invalid.into());
                    }
                    config.snapshot_mask_breakup = Some(value);
                }
                "--studio-snapshot-only" => {
                    config.studio_snapshot_only =
                        Some(next_text(&mut args, "--studio-snapshot-only")?);
                }
                "--studio-snapshot-size" => {
                    config.studio_snapshot_size =
                        Some(
                            match next_text(&mut args, "--studio-snapshot-size")?.as_str() {
                                "1920x1080" => [1920, 1080],
                                "1600x1000" => [1600, 1000],
                                "1280x800" => [1280, 800],
                                "1152x720" => [1152, 720],
                                "960x600" => [960, 600],
                                _ => return Err(
                                    "--studio-snapshot-size must be 1920x1080, 1600x1000, 1280x800, 1152x720 or 960x600"
                                        .into(),
                                ),
                            },
                        );
                }
                "--debug-layers" => config.debug_layers = true,
                "--scale" => config.scale = next_text(&mut args, "--scale")?,
                "--replace-texture-every-frame" => config.replace_texture_every_frame = true,
                "--backend" => {
                    config.backend = next_text(&mut args, "--backend")?;
                    explicit_backend = true;
                }
                "--adapter-name" => {
                    let name = next_text(&mut args, "--adapter-name")?;
                    if name.trim().is_empty() {
                        return Err("adapter name must not be empty".into());
                    }
                    config.adapter_name = Some(name);
                }
                "--frames" => {
                    config.frames = next_text(&mut args, "--frames")?
                        .parse()
                        .map_err(|_| "--frames must be a positive integer")?;
                    if config.frames == 0 {
                        return Err("--frames must be positive".into());
                    }
                }
                "--report" => {
                    config.report = Some(args.next().ok_or("missing --report value")?.into());
                }
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        if !explicit_backend && let Some(backend) = platform::backend_from_environment()? {
            config.backend = backend;
        }
        config.backends()?;
        if config.send_snapshots && (config.input.is_none() || config.ui_snapshot.is_none()) {
            return Err("--send-to-mix-snapshots requires --input and --ui-snapshot".into());
        }
        if config.mix_snapshots && (config.input.is_some() || config.readme_snapshots) {
            return Err("--mix-snapshots requires an empty starting workspace".into());
        }
        if config.studio_resize_smoke && !config.readme_snapshots {
            return Err("--studio-resize-smoke requires --readme-snapshots".into());
        }
        if config.snapshot_decal.is_some() && !config.readme_snapshots {
            return Err("--snapshot-decal requires --readme-snapshots".into());
        }
        if config.snapshot_material.is_some() && !config.readme_snapshots {
            return Err("--snapshot-material requires --readme-snapshots".into());
        }
        if config.snapshot_smart.is_some() && !config.readme_snapshots {
            return Err("--snapshot-smart requires --readme-snapshots".into());
        }
        if config.smart_thumbnail_dir.is_some() && config.snapshot_smart.is_none() {
            return Err("--smart-thumbnail-dir requires --snapshot-smart".into());
        }
        if config.panel_cleanup_snapshots && !config.readme_snapshots {
            return Err("--panel-cleanup-snapshots requires --readme-snapshots".into());
        }
        if config.snapshot_mask && config.snapshot_material.is_none() {
            return Err("--snapshot-mask requires --snapshot-material".into());
        }
        if !config.snapshot_mask
            && (config.snapshot_mask_source.is_some() || config.snapshot_mask_breakup.is_some())
        {
            return Err("mask snapshot options require --snapshot-mask".into());
        }
        if config.readme_snapshots
            && (config.input.is_none()
                || config.ui_snapshot.is_none()
                || config.scale != "1.0"
                || config.studio_snapshot_size != Some([1920, 1080]))
        {
            return Err(
                "--readme-snapshots requires --input, --ui-snapshot and scale 1.0 at 1920x1080"
                    .into(),
            );
        }
        if config.snapshot_mask_image.is_some() && config.input.is_none() {
            return Err("--snapshot-mask-image requires a base --input".into());
        }
        if config.snapshot_uv_mesh.is_some() && config.input.is_none() {
            return Err("--snapshot-uv-mesh requires an atlas --input".into());
        }
        if config.snapshot_model.is_some() && config.input.is_none() {
            return Err("--snapshot-model requires a base --input".into());
        }
        if config.snapshot_displacement.is_some() && config.input.is_none() {
            return Err("--snapshot-displacement requires a base --input".into());
        }
        if config.mix_base_snapshots && config.input.is_none() {
            return Err("--mix-base-snapshots requires a base --input".into());
        }
        if config.mix_start_snapshots && config.input.is_none() {
            return Err("--mix-start-snapshots requires a base --input".into());
        }
        if config.painting_snapshots && config.input.is_none() {
            return Err("--painting-snapshots requires a base --input".into());
        }
        if config.viewport_snapshots && config.input.is_none() {
            return Err("--viewport-snapshots requires a base --input".into());
        }
        if config.layer_tools_snapshots && config.input.is_none() {
            return Err("--layer-tools-snapshots requires a base --input".into());
        }
        if config.snapshot_surface.is_some() && config.input.is_none() {
            return Err("surface snapshots require a base --input".into());
        }
        if config.snapshot_quick_wins && config.input.is_none() {
            return Err("--snapshot-quick-wins requires a photo --input".into());
        }
        if config.snapshot_daily_loop.is_some() && config.input.is_none() {
            return Err("--snapshot-daily-loop requires the brick photo --input".into());
        }
        if config.snapshot_weathering && config.input.is_none() {
            return Err("--snapshot-weathering requires a base --input".into());
        }
        if config.snapshot_channels.is_some() && config.input.is_none() {
            return Err("--snapshot-channels requires a base --input".into());
        }
        if config.snapshot_blend_modes && config.input.is_none() {
            return Err("--snapshot-blend-modes requires a base --input".into());
        }
        if config.gallery_snapshots.is_some()
            && (config.input.is_none()
                || config.readme_snapshots
                || config.scale != "1.0"
                || config.studio_snapshot_size != Some([1920, 1080]))
        {
            return Err(
                "--gallery-snapshots requires a base --input at 1920x1080 and scale 1.0, without --readme-snapshots"
                    .into(),
            );
        }
        if (config.gallery_pack.is_some() || config.gallery_trim.is_some())
            && (config.gallery_pack.is_some() && config.gallery_trim.is_some()
                || config.gallery_snapshots.is_some()
                || config.readme_snapshots
                || config.input.is_some()
                || config.scale != "1.0"
                || config.studio_snapshot_size != Some([1920, 1080]))
        {
            return Err(
                "--gallery-pack and --gallery-trim run alone at 1920x1080 and scale 1.0".into(),
            );
        }
        if config.snapshot_atlas.is_some() && config.input.is_none() {
            return Err("--snapshot-atlas requires a base --input".into());
        }
        if config.snapshot_placement.is_some() && config.input.is_none() {
            return Err("--snapshot-placement requires a base --input".into());
        }
        if config.studio_snapshots && config.ui_snapshot.is_none() {
            return Err("--studio-snapshots requires --ui-snapshot".into());
        }
        if config.studio_snapshot_only.is_some() && !config.studio_snapshots {
            return Err("--studio-snapshot-only requires --studio-snapshots".into());
        }
        if config.studio_snapshot_size.is_some()
            && !config.studio_snapshots
            && config.snapshot_a2.is_none()
        {
            return Err("--studio-snapshot-size requires --studio-snapshots".into());
        }
        if config.snapshot_a2.is_some() && config.ui_snapshot.is_none() {
            return Err("--snapshot-a2 requires --ui-snapshot".into());
        }
        if config.projects_snapshots && config.ui_snapshot.is_none() {
            return Err("--projects-snapshots requires --ui-snapshot".into());
        }
        if config.mvp_smoke {
            if config.render_smoke
                || config.command_smoke
                || config.integration_smoke
                || config.perf_scenario
                || config.ui_snapshot.is_some()
                || config.input.is_some()
            {
                return Err("--mvp-smoke cannot be combined with other modes".into());
            }
            if !(1..=4096).contains(&config.size) {
                return Err("--size must be in 1..=4096".into());
            }
            if config.report.is_none() {
                return Err("--mvp-smoke requires --report".into());
            }
        }
        if config.perf_scenario {
            if config.render_smoke
                || config.command_smoke
                || config.integration_smoke
                || config.ui_snapshot.is_some()
                || config.preview_height
            {
                return Err("--perf-scenario cannot be combined with other diagnostics".into());
            }
            if config.size != 4096 || !(10..=60).contains(&config.duration_seconds) {
                return Err("normal-drag requires --size 4096 and duration 10..=60 seconds".into());
            }
            if config.report.is_none() {
                config.report = Some("target/evidence/T-020/single-run.json".into());
            }
        }
        if config.preview_height && (config.input.is_none() || config.integration_smoke) {
            return Err(
                "--preview-height requires --input and cannot be used with --integration-smoke"
                    .into(),
            );
        }
        if config.integration_smoke && (config.input.is_none() || config.save_normal.is_none()) {
            return Err("--integration-smoke requires --input and --save-normal".into());
        }
        if config.integration_smoke
            && (config.render_smoke || config.command_smoke || config.ui_snapshot.is_some())
        {
            return Err(
                "--integration-smoke cannot be combined with other diagnostic modes".into(),
            );
        }
        if config.input.is_some() && (config.render_smoke || config.command_smoke) {
            return Err("--input cannot be combined with synthetic diagnostic modes".into());
        }
        if config.save_normal.is_some() && !config.integration_smoke {
            return Err("--save-normal requires --integration-smoke".into());
        }
        if !["1.0", "1.5"].contains(&config.scale.as_str()) {
            return Err("--scale must be 1.0 or 1.5".into());
        }
        if config.ui_snapshot.is_some() && config.render_smoke {
            return Err("--ui-snapshot cannot be combined with --render-smoke".into());
        }
        if config.input_snapshots && (config.ui_snapshot.is_none() || config.input.is_none()) {
            return Err("--input-snapshots requires --ui-snapshot and --input".into());
        }
        if config.packing_snapshots && (config.ui_snapshot.is_none() || config.input.is_none()) {
            return Err("--packing-snapshots requires --ui-snapshot and --input".into());
        }
        if config.export_snapshots && (config.ui_snapshot.is_none() || config.input.is_none()) {
            return Err("--export-snapshots requires --ui-snapshot and --input".into());
        }
        if config.replace_texture_every_frame && !config.render_smoke {
            return Err("--replace-texture-every-frame requires --render-smoke".into());
        }
        Ok(config)
    }

    pub fn backends(&self) -> Result<wgpu::Backends, String> {
        match self.backend.as_str() {
            "dx12" => Ok(wgpu::Backends::DX12),
            "vulkan" => Ok(wgpu::Backends::VULKAN),
            "metal" => Ok(wgpu::Backends::METAL),
            _ => Err(format!(
                "unsupported backend: {} (use dx12, vulkan, metal)",
                self.backend
            )),
        }
    }

    pub fn native_options(&self) -> Result<eframe::NativeOptions, String> {
        self.native_options_measured(
            #[cfg(any(test, feature = "harness"))]
            None,
        )
    }

    pub(crate) fn native_options_measured(
        &self,
        #[cfg(any(test, feature = "harness"))] measurement: Option<crate::measurement::Shared>,
    ) -> Result<eframe::NativeOptions, String> {
        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = self.backends()?;
        setup
            .instance_descriptor
            .flags
            .insert(wgpu::InstanceFlags::VALIDATION);
        setup.power_preference = wgpu::PowerPreference::HighPerformance;
        let requested_name = self.adapter_name.clone();
        #[cfg(any(test, feature = "harness"))]
        let selector_measurement = measurement.clone();
        setup.native_adapter_selector =
            Some(Arc::new(move |adapters, surface| {
                let mut candidates: Vec<_> = adapters
                    .iter()
                    .filter(|adapter| {
                        let info = adapter.get_info();
                        requested_name.as_ref().is_none_or(|name| {
                            info.name.to_lowercase().contains(&name.to_lowercase())
                        }) && surface.is_none_or(|surface| adapter.is_surface_supported(surface))
                    })
                    .collect();
                candidates.sort_by_key(|adapter| match adapter.get_info().device_type {
                    wgpu::DeviceType::DiscreteGpu => 0,
                    wgpu::DeviceType::IntegratedGpu => 1,
                    _ => 2,
                });
                let adapter = candidates.first().ok_or_else(|| format!(
                "no surface-compatible adapter matching {requested_name:?}; available: {:?}",
                adapters.iter().map(|a| a.get_info()).collect::<Vec<_>>()
            ))?;
                validate_adapter(adapter)?;
                #[cfg(any(test, feature = "harness"))]
                if let Some(monitor) = &selector_measurement {
                    monitor.phase("adapter_selected");
                }
                Ok((*adapter).clone())
            }));
        let diagnostic = self.perf_scenario;
        setup.device_descriptor = Arc::new(move |adapter| {
            #[cfg(any(test, feature = "harness"))]
            if let Some(monitor) = &measurement {
                monitor.phase("device_requested");
            }
            wgpu::DeviceDescriptor {
                label: Some("Texelith shared eframe device"),
                required_limits: wgpu::Limits {
                    max_texture_dimension_2d: 4096,
                    ..wgpu::Limits::default()
                },
                required_features: adapter.features()
                    & (wgpu::Features::TIMESTAMP_QUERY
                        | if diagnostic {
                            wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                        } else {
                            wgpu::Features::empty()
                        }),
                ..Default::default()
            }
        });
        let material_shell = !self.render_smoke
            && !self.command_smoke
            && !self.integration_smoke
            && !self.perf_scenario;
        Ok(eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: egui::ViewportBuilder::default()
                .with_title("Texelith")
                .with_decorations(!material_shell)
                .with_inner_size(if let Some([width, height]) = self.studio_snapshot_size {
                    [width as f32, height as f32]
                } else if self.studio_snapshots {
                    [1600.0, 1000.0]
                } else if material_shell {
                    [1280.0, 800.0]
                } else {
                    [1000.0, 720.0]
                })
                .with_min_inner_size(if material_shell && self.studio_snapshot_size.is_none() {
                    [960.0, 600.0]
                } else {
                    [560.0, 420.0]
                })
                .with_resizable(true),
            wgpu_options: egui_wgpu::WgpuConfiguration {
                wgpu_setup: setup.into(),
                surface: egui_wgpu::SurfaceConfig {
                    present_mode: wgpu::PresentMode::Fifo,
                    desired_maximum_frame_latency: Some(2),
                },
                ..Default::default()
            },
            centered: true,
            dithering: false,
            ..Default::default()
        })
    }
}

fn next_text(args: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("missing {flag} value"))?
        .into_string()
        .map_err(|_| format!("{flag} requires Unicode text"))
}

pub(crate) fn validate_adapter(adapter: &wgpu::Adapter) -> Result<(), String> {
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return Err("software/CPU adapters are unsupported; a native GPU is required".into());
    }
    if adapter.limits().max_texture_dimension_2d < 4096 {
        return Err("adapter cannot support required 4096 texture dimensions".into());
    }
    for format in [
        wgpu::TextureFormat::R32Float,
        wgpu::TextureFormat::Rgba16Float,
    ] {
        let required = wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let support = adapter.get_texture_format_features(format);
        if !support.allowed_usages.contains(required)
            || !support
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::STORAGE_WRITE_ONLY)
        {
            return Err(format!(
                "required storage/sample/copy format unsupported: {format:?}: {support:?}"
            ));
        }
    }
    let support = adapter.get_texture_format_features(wgpu::TextureFormat::Rgba8Unorm);
    if !support
        .allowed_usages
        .contains(wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST)
        || !support
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
    {
        return Err(format!(
            "required linear-filtered Rgba8Unorm display unsupported: {support:?}"
        ));
    }
    Ok(())
}
