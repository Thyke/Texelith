//! Per-item results, the `--json` summary and exit codes.
use super::args::Overwrite;
use std::{
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) const EXIT_OK: u8 = 0;
pub(crate) const EXIT_FAILED: u8 = 1;
pub(crate) const EXIT_USAGE: u8 = 2;
/// `schema` of the JSON summary; `version` changes when fields change meaning.
pub(crate) const SCHEMA: &str = "texelith.cli.summary";
pub(crate) const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Written,
    /// The result folder exists and the overwrite policy kept it.
    Skipped,
    Failed,
}

impl Status {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub input: PathBuf,
    pub destination: Option<PathBuf>,
    pub status: Status,
    /// Files in the written result folder, sorted.
    pub files: Vec<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

impl Item {
    pub(crate) fn new(input: &Path, destination: Option<PathBuf>) -> Self {
        Self {
            input: input.to_owned(),
            destination,
            status: Status::Failed,
            files: Vec::new(),
            warnings: Vec::new(),
            error: None,
        }
    }

    pub(crate) fn failed(mut self, error: impl Into<String>) -> Self {
        self.status = Status::Failed;
        self.error = Some(error.into());
        self
    }

    pub(crate) fn skipped(mut self, reason: impl Into<String>) -> Self {
        self.status = Status::Skipped;
        self.warnings.push(reason.into());
        self
    }

    /// Mark written and list what the result folder now holds.
    pub(crate) fn written(mut self) -> Self {
        self.status = Status::Written;
        self.files = self
            .destination
            .as_deref()
            .map(list_files)
            .unwrap_or_default();
        self
    }
}

/// Marker the export transaction leaves in each published folder.
const TRANSACTION_MARKER: &str = ".texelith-transaction";

/// File names in a folder, sorted; subfolders are listed with a trailing `/`.
/// The transaction marker is bookkeeping, not output, and is left out.
pub(crate) fn list_files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name() != TRANSACTION_MARKER)
        .map(|entry| {
            let mut name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                name.push('/');
            }
            name
        })
        .collect();
    names.sort();
    names
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Summary {
    pub command: &'static str,
    pub out: PathBuf,
    pub overwrite: Overwrite,
    pub items: Vec<Item>,
    /// A failure that stopped the run before or between items.
    pub error: Option<String>,
    /// The GPU used, for the commands that need one.
    pub adapter: Option<String>,
}

impl Summary {
    pub(crate) fn new(command: &'static str, out: &Path, overwrite: Overwrite) -> Self {
        Self {
            command,
            out: out.to_owned(),
            overwrite,
            items: Vec::new(),
            error: None,
            adapter: None,
        }
    }

    fn count(&self, status: Status) -> usize {
        self.items.iter().filter(|i| i.status == status).count()
    }

    pub(crate) fn exit_code(&self) -> u8 {
        if self.error.is_some() || self.count(Status::Failed) > 0 {
            EXIT_FAILED
        } else {
            EXIT_OK
        }
    }

    pub(crate) fn to_json(&self) -> serde_json::Value {
        let path = |p: &Path| serde_json::Value::from(p.to_string_lossy().into_owned());
        serde_json::json!({
            "schema": SCHEMA,
            "version": SCHEMA_VERSION,
            "command": self.command,
            "ok": self.exit_code() == EXIT_OK,
            "exit_code": self.exit_code(),
            "out": path(&self.out),
            "overwrite": self.overwrite.name(),
            "adapter": self.adapter,
            "error": self.error,
            "counts": {
                "total": self.items.len(),
                "written": self.count(Status::Written),
                "skipped": self.count(Status::Skipped),
                "failed": self.count(Status::Failed),
            },
            "items": self.items.iter().map(|item| serde_json::json!({
                "input": path(&item.input),
                "destination": item.destination.as_deref().map(path),
                "status": item.status.name(),
                "files": item.files,
                "warnings": item.warnings,
                "error": item.error,
            })).collect::<Vec<_>>(),
        })
    }

    /// The summary on stdout: JSON with `--json`, otherwise one line per item.
    pub(crate) fn print(&self, json: bool, out: &mut dyn Write) {
        if json {
            let text =
                serde_json::to_string_pretty(&self.to_json()).unwrap_or_else(|_| "{}".to_owned());
            let _ = writeln!(out, "{text}");
            return;
        }
        for item in &self.items {
            let target = item
                .destination
                .as_deref()
                .map(|d| format!(" -> {}", d.display()))
                .unwrap_or_default();
            let detail = match item.status {
                Status::Written => format!("{} files", item.files.len()),
                Status::Skipped => item.warnings.join("; "),
                Status::Failed => item.error.clone().unwrap_or_default(),
            };
            let _ = writeln!(
                out,
                "{:<8} {}{target}  ({detail})",
                item.status.name(),
                item.input.display()
            );
        }
        if let Some(error) = &self.error {
            let _ = writeln!(out, "error: {error}");
        }
        let _ = writeln!(
            out,
            "{}: {} written, {} skipped, {} failed",
            self.command,
            self.count(Status::Written),
            self.count(Status::Skipped),
            self.count(Status::Failed)
        );
    }
}
