//! Background thread for scanning, previews and exports, so the UI never
//! decodes or encodes pixels itself.
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use texelith_core::pack::{BlockFormat, PackProfile, PackSet};
use texelith_io::pack::{
    SourceCache, pack_file_name, pack_output, pack_set_destination, png_tagged_srgb,
    publish_pack_set, scan_pack_folder, scan_pack_sets,
};

/// Longest edge of preview images.
pub(crate) const PREVIEW_EDGE: u32 = 1024;

pub(crate) enum Task {
    Scan {
        paths: Vec<PathBuf>,
        recursive: bool,
    },
    Preview {
        key: u64,
        set: Box<PackSet>,
        profile: Box<PackProfile>,
        output: usize,
    },
    Export {
        /// `IMPORT.txt` per set, None when switched off.
        notes: Vec<Option<String>>,
        sets: Vec<PackSet>,
        profile: Box<PackProfile>,
        folder: PathBuf,
        replace: bool,
        cancel: Arc<AtomicBool>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewImages {
    pub size: [usize; 2],
    pub original: Vec<u8>,
    pub compressed: Option<Vec<u8>>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SetOutcome {
    Written { files: Vec<String>, warnings: usize },
    Exists,
    Failed(String),
    Cancelled,
}

pub(crate) enum Reply {
    Scanned {
        sets: Vec<PackSet>,
        unrecognized: usize,
        srgb_tagged: Vec<PathBuf>,
    },
    Preview {
        key: u64,
        result: Result<PreviewImages, String>,
    },
    Progress {
        set: usize,
        done: usize,
        total: usize,
    },
    SetDone {
        set: usize,
        outcome: SetOutcome,
    },
    Finished,
}

pub(crate) struct Worker {
    send: Sender<Task>,
    pub(crate) receive: Receiver<Reply>,
}

impl Worker {
    pub(crate) fn spawn() -> Result<Self, String> {
        let (send, tasks) = unbounded::<Task>();
        let (reply, receive) = unbounded();
        std::thread::Builder::new()
            .name("texelith-pack".into())
            .spawn(move || {
                let mut cache = SourceCache::default();
                for task in tasks {
                    if !run(task, &reply, &mut cache) {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { send, receive })
    }

    pub(crate) fn send(&self, task: Task) -> bool {
        self.send.send(task).is_ok()
    }
}

/// Run one task; false once the UI side is gone.
fn run(task: Task, reply: &Sender<Reply>, cache: &mut SourceCache) -> bool {
    match task {
        Task::Scan { paths, recursive } => {
            let mut files = Vec::new();
            for path in paths {
                if path.is_dir() {
                    files.extend(scan_pack_folder(&path, recursive).unwrap_or_default());
                } else {
                    files.push(path);
                }
            }
            let (sets, unrecognized) = scan_pack_sets(&files);
            let srgb_tagged = sets
                .iter()
                .flat_map(|set| &set.files)
                .map(|file| &file.path)
                .filter(|path| png_tagged_srgb(path))
                .cloned()
                .collect();
            reply
                .send(Reply::Scanned {
                    sets,
                    unrecognized,
                    srgb_tagged,
                })
                .is_ok()
        }
        Task::Preview {
            key,
            set,
            profile,
            output,
        } => {
            cache.keep(&set);
            let result = preview(&set, &profile, output, cache);
            reply.send(Reply::Preview { key, result }).is_ok()
        }
        Task::Export {
            notes,
            sets,
            profile,
            folder,
            replace,
            cancel,
        } => {
            cache.clear();
            for (index, set) in sets.iter().enumerate() {
                let outcome = if cancel.load(Ordering::Acquire) {
                    SetOutcome::Cancelled
                } else {
                    let target = Target {
                        profile: &profile,
                        folder: &folder,
                        replace,
                        note: notes.get(index).and_then(Option::as_deref),
                    };
                    export_set(index, set, target, &cancel, reply, cache)
                };
                cache.clear();
                if reply
                    .send(Reply::SetDone {
                        set: index,
                        outcome,
                    })
                    .is_err()
                {
                    return false;
                }
            }
            reply.send(Reply::Finished).is_ok()
        }
    }
}

/// The extent outputs of `set` are written at.
pub(crate) fn output_extent(set: &PackSet, profile: &PackProfile) -> Option<[u32; 2]> {
    set.extent().map(|extent| profile.resize.target(extent))
}

fn preview(
    set: &PackSet,
    profile: &PackProfile,
    output: usize,
    cache: &mut SourceCache,
) -> Result<PreviewImages, String> {
    let output = profile.outputs.get(output).ok_or("no output")?;
    let [w, h] = output_extent(set, profile).ok_or("no readable maps")?;
    let longest = w.max(h);
    // Keep extra-search colour codecs responsive in the interactive preview.
    let edge = match output.format.block_format() {
        Some(BlockFormat::Bc4 | BlockFormat::Bc5) | None => PREVIEW_EDGE,
        Some(_) => 256,
    };
    let extent = if longest > edge {
        [w, h].map(|d| (d * edge / longest).max(1))
    } else {
        [w, h]
    };
    let (image, notes) =
        pack_output(set, profile, output, extent, cache).map_err(|e| e.to_string())?;
    Ok(PreviewImages {
        size: [extent[0] as usize, extent[1] as usize],
        original: super::encode::display_rgba(&image, output.normal),
        compressed: super::encode::compressed_rgba(output, profile.quality, &image)
            .map_err(|e| e.to_string())?,
        notes,
    })
}

/// Where and how one set is exported.
struct Target<'a> {
    profile: &'a PackProfile,
    folder: &'a std::path::Path,
    replace: bool,
    /// Text of `IMPORT.txt`, written beside the outputs.
    note: Option<&'a str>,
}

/// File name of the engine import checklist in each set folder.
pub(crate) const IMPORT_NOTE: &str = "IMPORT.txt";

fn export_set(
    index: usize,
    set: &PackSet,
    target: Target<'_>,
    cancel: &AtomicBool,
    reply: &Sender<Reply>,
    cache: &mut SourceCache,
) -> SetOutcome {
    let Target {
        profile,
        folder,
        replace,
        note,
    } = target;
    let Some(extent) = output_extent(set, profile) else {
        return SetOutcome::Failed("no readable maps".into());
    };
    let outputs: Vec<_> = profile
        .outputs
        .iter()
        .filter(|output| !set.skips(output))
        .collect();
    let names = match outputs
        .iter()
        .map(|output| pack_file_name(profile, set, output, extent))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(names) => names,
        Err(error) => return SetOutcome::Failed(error.to_string()),
    };
    if names.is_empty() {
        return SetOutcome::Failed("no outputs".into());
    }
    let mut names = names;
    let images = names.len();
    if note.is_some() {
        names.push(IMPORT_NOTE.into());
    }
    let destination = pack_set_destination(folder, set);
    let total = names.len();
    let mut notes = 0;
    let result = publish_pack_set(&destination, set, &names, replace, |file, writer| {
        if cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        if file >= images {
            return writer.write_all(note.unwrap_or_default().as_bytes());
        }
        let output = outputs[file];
        let (image, normalized) = pack_output(set, profile, output, extent, cache)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        notes += normalized.len();
        let bytes = super::encode::encode_output(output, profile.quality, image)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        writer.write_all(&bytes)?;
        let _ = reply.send(Reply::Progress {
            set: index,
            done: file + 1,
            total,
        });
        Ok(())
    });
    match result {
        Ok(_) => SetOutcome::Written {
            // Texture files only; the checklist note is not counted.
            files: names[..images].to_vec(),
            warnings: set.warnings(profile).len() + notes,
        },
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => SetOutcome::Exists,
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => SetOutcome::Cancelled,
        Err(error) => SetOutcome::Failed(error.to_string()),
    }
}
