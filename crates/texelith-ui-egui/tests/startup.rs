use texelith_ui_egui::startup::Config;

#[cfg(all(windows, feature = "harness"))]
#[path = "../../texelith-gpu/tests/common/gpu_availability.rs"]
mod gpu_availability;

#[cfg(all(windows, feature = "harness"))]
static SNAPSHOT_RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(all(windows, feature = "harness"))]
fn run_studio_snapshots(resize: bool) -> (std::path::PathBuf, serde_json::Value) {
    let _run = SNAPSHOT_RUN.lock().unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("studio-{stamp}"));
    std::fs::create_dir(&dir).unwrap();
    let input = dir.join("input.png");
    let size = if resize { 1024 } else { 128 };
    let pixels: Vec<u8> = (0..size * size * 3).map(|i| (i % 251) as u8).collect();
    texelith_io::write_normal_png(&input, size, size, &pixels, false).unwrap();
    let report = dir.join("report.json");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_texelith-ui-egui"));
    if resize {
        command.arg("--studio-resize-smoke");
    }
    let output = command
        .args(["--backend", "dx12", "--readme-snapshots", "--input"])
        .arg(input)
        .arg("--ui-snapshot")
        .arg(&dir)
        .arg("--report")
        .arg(&report)
        .output()
        .expect("launch studio snapshot run");
    let log = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success() && !log.contains("Validation Error"),
        "{}\n{log}",
        dir.display()
    );
    let result = serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap();
    (dir, result)
}

#[cfg(all(windows, feature = "harness"))]
#[test]
fn dx12_studio_snapshots_close_without_validation_errors() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let (dir, _) = run_studio_snapshots(false);
    assert!(
        dir.join("studio-workspace-export-1920x1080-1.0.png")
            .is_file()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(windows, feature = "harness"))]
#[test]
fn dx12_growing_resize_renders_at_the_held_size() {
    if gpu_availability::skip_if_no_gpu() {
        return;
    }
    let (dir, report) = run_studio_snapshots(true);
    assert_eq!(report["passed"], true);
    assert_eq!(report["validation_errors"], serde_json::json!([]));
    assert!(report["surface_reconfigure_timeouts"].as_u64().unwrap() > 0);
    let probe = &report["resize_recovery"];
    assert_eq!(probe["captured_size"], probe["held_size"]);
    assert!(probe["held_size"][0].as_u64().unwrap() > 1920);
    assert!(matches!(probe["frame_after_timeout"].as_u64(), Some(1..=3)));

    let count = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("studio-")
        })
        .count();
    assert_eq!(count, 19);
    for state in ["2d", "workspace-export"] {
        let image = texelith_io::decode_path(
            dir.join(format!("studio-{state}-1920x1080-1.0.png")),
            texelith_io::ColorIntent::PhotoSrgb,
        )
        .unwrap();
        assert_eq!(
            serde_json::json!([image.width, image.height]),
            probe["held_size"],
            "{state}"
        );
    }
    eprintln!(
        "DX12 held {}x{}, rendered frame {}, warnings {}, errors 0, captures {count}",
        probe["held_size"][0],
        probe["held_size"][1],
        probe["frame_after_timeout"],
        report["surface_reconfigure_timeouts"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

fn parse(args: &[&str]) -> Result<Config, String> {
    Config::parse(args.iter().map(|arg| (*arg).to_owned()))
}

#[test]
fn default_shell_uses_native_wgpu_without_a_smoke_exit() {
    let config = parse(&[]).unwrap();
    assert!(!config.render_smoke);
    #[cfg(target_os = "windows")]
    assert_eq!(config.backends().unwrap(), wgpu::Backends::DX12);
    #[cfg(target_os = "macos")]
    assert_eq!(config.backends().unwrap(), wgpu::Backends::METAL);
    #[cfg(target_os = "linux")]
    assert_eq!(config.backends().unwrap(), wgpu::Backends::VULKAN);
    let options = config.native_options().unwrap();
    assert!(matches!(options.renderer, eframe::Renderer::Wgpu));
    assert_eq!(
        options.wgpu_options.surface.present_mode,
        wgpu::PresentMode::Fifo
    );
    let egui_wgpu::WgpuSetup::CreateNew(setup) = options.wgpu_options.wgpu_setup else {
        panic!("must let eframe create the device")
    };
    assert_eq!(
        setup.power_preference,
        wgpu::PowerPreference::HighPerformance
    );
    assert!(
        setup
            .instance_descriptor
            .flags
            .contains(wgpu::InstanceFlags::VALIDATION)
    );
    assert!(setup.native_adapter_selector.unwrap()(&[], None).is_err());
}

#[test]
fn parses_the_lifetime_acceptance_command() {
    let config = parse(&[
        "--render-smoke",
        "--backend",
        "dx12",
        "--adapter-name",
        "RTX 5070 Ti",
        "--replace-texture-every-frame",
        "--frames",
        "600",
        "--report",
        "target/evidence/T-013/lifetime-smoke.json",
    ])
    .unwrap();
    assert!(config.render_smoke && config.replace_texture_every_frame);
    assert_eq!(config.frames, 600);
    assert_eq!(config.adapter_name.as_deref(), Some("RTX 5070 Ti"));
    assert!(config.report.unwrap().ends_with("lifetime-smoke.json"));
}

#[test]
fn rejects_invalid_or_ambiguous_diagnostics() {
    for args in [
        vec!["--frames", "0"],
        vec!["--frames", "-1"],
        vec!["--frames"],
        vec!["--backend", "glow"],
        vec!["--adapter-name", ""],
        vec!["--report"],
        vec!["--replace-texture-every-frame"],
        vec!["--typo"],
    ] {
        assert!(parse(&args).is_err(), "{args:?}");
    }
}

#[test]
fn integration_smoke_requires_real_input_and_save_destination() {
    let config = parse(&[
        "--input",
        "input.png",
        "--integration-smoke",
        "--save-normal",
        "normal.png",
    ])
    .unwrap();
    assert!(config.integration_smoke);
    for args in [
        vec!["--integration-smoke"],
        vec!["--input"],
        vec!["--save-normal", "out.png"],
        vec!["--input", "in.png", "--render-smoke"],
        vec!["--preview-height"],
    ] {
        assert!(parse(&args).is_err(), "{args:?}");
    }
    assert!(
        parse(&[
            "--input",
            "in.png",
            "--preview-height",
            "--ui-snapshot",
            "captures"
        ])
        .unwrap()
        .preview_height
    );
}
