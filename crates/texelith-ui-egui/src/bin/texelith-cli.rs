//! `texelith-cli`: the console front end for the headless subcommands
//! (`material`, `export`, `pack`, `help`). It never opens a window. As a
//! console program, terminals and scripts wait for it and get its exit code.

fn main() -> std::process::ExitCode {
    texelith_ui_egui::startup::cli::console_main(std::env::args_os().skip(1))
}
