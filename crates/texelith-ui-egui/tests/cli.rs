//! The command line through the real executables: console output, exit codes
//! and the JSON summary. These runs finish on their own; none opens a window.
use std::{path::Path, process::Command};

#[path = "../../test_support.rs"]
mod test_support;

fn run(executable: &str) -> Command {
    let mut command = Command::new(executable);
    // A prompt must never wait for input in a test.
    command.stdin(std::process::Stdio::null());
    command
}

fn texelith() -> Command {
    run(env!("CARGO_BIN_EXE_texelith-cli"))
}

#[test]
fn texelith_cli_without_arguments_prints_help_and_exits_two() {
    let output = texelith().output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("texelith-cli material"), "{stderr}");
    let output = texelith().arg("--input").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("unknown command")
    );
}

#[test]
fn the_app_executable_forwards_commands() {
    let output = run(env!("CARGO_BIN_EXE_texelith-ui-egui"))
        .args(["help", "pack"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("texelith-cli pack")
    );
    let output = run(env!("CARGO_BIN_EXE_texelith-ui-egui"))
        .arg("material")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

fn write_png(path: &Path, rgb: [u8; 3]) {
    let pixels: Vec<u8> = (0..32 * 32)
        .flat_map(|i: u32| rgb.map(|c| c.wrapping_add((i % 17) as u8)))
        .collect();
    let png = texelith_io::encoders::encode_png8(
        32,
        32,
        texelith_io::encoders::PngChannels::Rgb,
        texelith_io::encoders::PngColorIntent::Srgb,
        &pixels,
    )
    .unwrap();
    std::fs::write(path, png).unwrap();
}

#[test]
fn help_prints_to_stdout_and_exits_zero() {
    for args in [&["--help"][..], &["help", "material"], &["pack", "--help"]] {
        let output = texelith().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("Usage:"), "{args:?}: {stdout}");
        assert!(output.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn usage_errors_exit_two_on_stderr() {
    for args in [
        &["material"][..],
        &["export", "projects"],
        &["pack", ".", "--out", "o", "--target", "quake"],
        &["help", "paint"],
    ] {
        let output = texelith().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("--help"), "{args:?}: {stderr}");
    }
}

#[test]
fn pack_reports_json_on_stdout_and_progress_on_stderr() {
    let root = test_support::unique_temp_dir("cli-binary-pack");
    let input = root.join("sets");
    std::fs::create_dir_all(&input).unwrap();
    write_png(&input.join("crate_BaseColor.png"), [120, 80, 40]);
    write_png(&input.join("crate_Normal.png"), [128, 128, 255]);
    let out = root.join("packed");
    let output = texelith()
        .arg("pack")
        .arg(&input)
        .args(["--target", "godot", "--format", "png", "--json", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["schema"], "texelith.cli.summary");
    assert_eq!(value["exit_code"], 0);
    assert_eq!(value["counts"]["written"], 1);
    assert!(stderr.contains("[1/1] crate"), "{stderr}");
    let destination = Path::new(value["items"][0]["destination"].as_str().unwrap());
    assert!(destination.join("IMPORT.txt").is_file());

    // Re-running keeps the result and still exits zero.
    let output = texelith()
        .arg("pack")
        .arg(&input)
        .args(["--target", "godot", "--overwrite", "ask", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("no terminal to ask"), "{stdout}");
    assert!(
        stdout.contains("pack: 0 written, 1 skipped, 0 failed"),
        "{stdout}"
    );
}
