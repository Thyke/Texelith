// Shipped Windows builds start without a console window. Debug and harness
// builds keep the console, which developer scripts and terminals wait on.
#![cfg_attr(
    all(windows, not(debug_assertions), not(feature = "harness")),
    windows_subsystem = "windows"
)]

use texelith_ui_egui::startup::{self, attach_parent_console, cli};

fn main() -> std::process::ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // `material`, `export`, `pack` and `help` run headless and never open a
    // window. Scripts use `texelith-cli`, which terminals wait for. The app
    // attaches to a terminal only to print, so a running window never shares
    // that terminal's Ctrl+C or close.
    if cli::is_command(args.first()) {
        attach_parent_console();
    }
    if let Some(code) = cli::dispatch(args.clone()) {
        return code;
    }
    #[cfg(feature = "harness")]
    if let Some(result) = texelith_ui_egui::export_perf::dispatch(args.clone()) {
        return match result {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Texelith: {error}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    let config = match startup::Config::parse_os(args) {
        Ok(config) => config,
        Err(error) => {
            attach_parent_console();
            eprintln!("{error}");
            eprintln!("Run 'texelith-cli help' for the command-line tools.");
            return std::process::ExitCode::FAILURE;
        }
    };
    match texelith_ui_egui::run(config) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            attach_parent_console();
            eprintln!("Texelith: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
