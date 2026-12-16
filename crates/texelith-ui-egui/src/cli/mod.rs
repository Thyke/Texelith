//! Headless subcommands: `material`, `export` and `pack` run without a window
//! or surface. Material and project exports evaluate on a GPU device created
//! without a display, through the same export coordinator and transactions as
//! the desktop app; Pack runs on the CPU through the Pack module's worker.
//!
//! Two executables reach this module. `texelith-cli` is a console program:
//! a terminal waits for it, shows its output and gets its exit code. The
//! desktop executable forwards the same subcommands. On Windows its shipped
//! builds are GUI-subsystem programs, so it attaches to the parent console
//! for output, but terminals do not wait for it; scripts use `texelith-cli`.
mod args;
mod material;
mod pack;
mod summary;
#[cfg(test)]
mod tests;

use args::{Command, Overwrite};
use std::{
    ffi::OsString,
    io::{BufRead, IsTerminal, Write},
    path::Path,
};
use summary::{EXIT_USAGE, Summary};

/// Where a run writes and how it asks before replacing a result folder.
pub(crate) struct Console<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// Ask to replace an existing folder. None when nobody can answer.
    pub ask: &'a mut dyn FnMut(&Path) -> Option<bool>,
}

impl Console<'_> {
    /// One progress line on stderr.
    pub(crate) fn progress(&mut self, line: std::fmt::Arguments<'_>) {
        let _ = writeln!(self.err, "{line}");
    }
}

/// Whether these arguments name a subcommand or help.
pub fn is_command(first: Option<&OsString>) -> bool {
    args::is_cli(first)
}

/// Run a subcommand when the first argument names one; None opens the app.
pub fn dispatch(args: impl IntoIterator<Item = OsString>) -> Option<std::process::ExitCode> {
    let args: Vec<OsString> = args.into_iter().collect();
    if !args::is_cli(args.first()) {
        return None;
    }
    Some(run_std(args))
}

/// `texelith-cli`: always the command line. Without arguments it prints the
/// help on stderr and exits with the usage code.
pub fn console_main(args: impl IntoIterator<Item = OsString>) -> std::process::ExitCode {
    let args: Vec<OsString> = args.into_iter().collect();
    if args.is_empty() {
        eprint!("{}", args::help(None));
        return std::process::ExitCode::from(EXIT_USAGE);
    }
    run_std(args)
}

fn run_std(args: Vec<OsString>) -> std::process::ExitCode {
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    let mut out = stdout.lock();
    let mut err = stderr.lock();
    let mut ask = terminal_prompt;
    let code = run(
        args,
        &mut Console {
            out: &mut out,
            err: &mut err,
            ask: &mut ask,
        },
    );
    let _ = out.flush();
    std::process::ExitCode::from(code)
}

/// Ask on stderr and read the answer from stdin, when stdin is a terminal.
fn terminal_prompt(destination: &Path) -> Option<bool> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return None;
    }
    eprint!("Replace existing {}? [y/N] ", destination.display());
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    stdin.lock().read_line(&mut answer).ok()?;
    Some(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// Parse and run; returns the process exit code.
pub(crate) fn run(args: Vec<OsString>, console: &mut Console<'_>) -> u8 {
    let command = match args::parse(args) {
        Ok(command) => command,
        Err(usage) => {
            let _ = writeln!(
                console.err,
                "{}{}: {}",
                args::PROGRAM,
                usage.command.map(|c| format!(" {c}")).unwrap_or_default(),
                usage.message
            );
            let _ = writeln!(
                console.err,
                "Run '{} {}--help' for usage.",
                args::PROGRAM,
                usage.command.map(|c| format!("{c} ")).unwrap_or_default()
            );
            return EXIT_USAGE;
        }
    };
    let (summary, json) = match command {
        Command::Help(topic) => {
            let _ = write!(console.out, "{}", args::help(topic));
            return summary::EXIT_OK;
        }
        Command::Material(args) => {
            if let Err(message) = check_input(&args.input) {
                return input_usage(console, "material", &message);
            }
            let json = args.common.json;
            (material::run_material(&args, console), json)
        }
        Command::Export(args) => {
            if let Err(message) = check_input(&args.input) {
                return input_usage(console, "export", &message);
            }
            let json = args.common.json;
            (material::run_export(&args, console), json)
        }
        Command::Pack(args) => {
            if let Err(message) = check_input(&args.input) {
                return input_usage(console, "pack", &message);
            }
            let json = args.common.json;
            (pack::run(&args, console), json)
        }
    };
    summary.print(json, console.out);
    summary.exit_code()
}

fn check_input(input: &Path) -> Result<(), String> {
    match std::fs::metadata(input) {
        Ok(_) => Ok(()),
        Err(error) => Err(format!("cannot read input {}: {error}", input.display())),
    }
}

fn input_usage(console: &mut Console<'_>, command: &str, message: &str) -> u8 {
    let _ = writeln!(console.err, "{} {command}: {message}", args::PROGRAM);
    EXIT_USAGE
}

/// What to do with one result folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Write; `replace` lets the transaction swap out an existing folder.
    Write {
        replace: bool,
    },
    Skip(String),
}

/// Apply the overwrite policy to one destination before any work starts.
pub(crate) fn decide(
    policy: Overwrite,
    destination: &Path,
    ask: &mut dyn FnMut(&Path) -> Option<bool>,
) -> Decision {
    // Only an existing entry needs a decision; a new folder is always written.
    if std::fs::symlink_metadata(destination).is_err() {
        return Decision::Write { replace: false };
    }
    match policy {
        Overwrite::Always => Decision::Write { replace: true },
        Overwrite::Never => Decision::Skip("exists; kept (--overwrite never)".into()),
        Overwrite::Ask => match ask(destination) {
            Some(true) => Decision::Write { replace: true },
            Some(false) => Decision::Skip("exists; kept (answered no)".into()),
            None => Decision::Skip("exists; kept (no terminal to ask)".into()),
        },
    }
}

/// Start a summary for a command's common options.
pub(crate) fn summary_for(command: &'static str, common: &args::Common) -> Summary {
    let out = std::path::absolute(&common.out).unwrap_or_else(|_| common.out.clone());
    Summary::new(command, &out, common.overwrite)
}
