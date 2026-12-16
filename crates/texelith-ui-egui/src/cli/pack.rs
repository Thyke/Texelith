//! `pack`: Pack & optimize without the window. Scanning, grouping, packing,
//! encoding and publication are the Pack module's own.
use super::{
    Console, Decision,
    args::{FormatChoice, PackArgs, Target},
    decide,
    summary::{Item, Summary},
    summary_for,
};
use crate::pack::SetOutcome;
use texelith_core::pack::PackProfile;
use texelith_io::pack::{pack_set_destination, scan_pack_folder, scan_pack_sets};

pub(super) fn run(args: &PackArgs, console: &mut Console<'_>) -> Summary {
    let mut summary = summary_for("pack", &args.common);
    if let Err(error) = run_sets(args, console, &mut summary) {
        summary.error = Some(error);
    }
    summary
}

fn run_sets(
    args: &PackArgs,
    console: &mut Console<'_>,
    summary: &mut Summary,
) -> Result<(), String> {
    let mut profile = match &args.target {
        Target::Engine(preset) => PackProfile::preset(*preset),
        Target::File(path) => texelith_io::pack::load_pack_profile(path)
            .map_err(|error| format!("cannot load profile {}: {error}", path.display()))?,
    };
    let notes = match args.format {
        Some(choice) => apply_format(&mut profile, choice),
        None => Vec::new(),
    };
    profile
        .validate()
        .map_err(crate::pack::profile_error_text)?;
    for note in &notes {
        console.progress(format_args!("note: {note}"));
    }
    let files = if args.input.is_dir() {
        scan_pack_folder(&args.input, args.common.recursive)
            .map_err(|error| format!("cannot scan {}: {error}", args.input.display()))?
    } else {
        vec![args.input.clone()]
    };
    let (sets, unrecognized) = scan_pack_sets(&files);
    if unrecognized > 0 {
        console.progress(format_args!(
            "note: {unrecognized} file(s) were not recognised as texture maps"
        ));
    }
    if sets.is_empty() {
        return Err(format!("no texture sets found in {}", args.input.display()));
    }
    std::fs::create_dir_all(&summary.out)
        .map_err(|error| format!("cannot create {}: {error}", summary.out.display()))?;
    let total = sets.len();
    let mut items = Vec::with_capacity(total);
    let mut queued = Vec::new();
    for set in sets {
        let destination = pack_set_destination(&summary.out, &set);
        let input = set
            .files
            .first()
            .and_then(|file| file.path.parent())
            .unwrap_or(&args.input)
            .join(&set.name);
        let mut item = Item::new(&input, Some(destination.clone()));
        item.warnings = set
            .warnings(&profile)
            .iter()
            .map(crate::pack::warning_text)
            .chain(notes.iter().cloned())
            .collect();
        match decide(args.common.overwrite, &destination, &mut *console.ask) {
            Decision::Write { replace } => {
                queued.push((items.len(), set.name.clone()));
                items.push((item, Some((set, replace))));
            }
            Decision::Skip(reason) => {
                console.progress(format_args!("{}: skipped, {reason}", set.name));
                items.push((item.skipped(reason), None));
            }
        }
    }
    // One set per call, so each result is reported as soon as it is published.
    for (index, name) in &queued {
        let set = items[*index].1.take().ok_or("queued set missing")?;
        let mut last = None;
        let outcome =
            crate::pack::export_sets_blocking(&profile, &summary.out, vec![set], |_, done, of| {
                if last != Some(done) {
                    last = Some(done);
                    console.progress(format_args!(
                        "[{}/{total}] {name}: {done}/{of} files",
                        index + 1
                    ));
                }
            })?
            .pop()
            .unwrap_or(SetOutcome::Cancelled);
        let item = std::mem::replace(&mut items[*index].0, Item::new(&args.input, None));
        let item = match outcome {
            SetOutcome::Written { .. } => item.written(),
            // Another process created the folder after the policy check.
            SetOutcome::Exists => item.skipped("exists; kept (created during the run)"),
            SetOutcome::Failed(error) => item.failed(error),
            SetOutcome::Cancelled => item.failed("cancelled"),
        };
        console.progress(format_args!(
            "[{}/{total}] {name}: {}",
            index + 1,
            match &item.error {
                Some(error) => format!("failed, {error}"),
                None => item.status.name().to_owned(),
            }
        ));
        items[*index].0 = item;
    }
    summary.items = items.into_iter().map(|(item, _)| item).collect();
    Ok(())
}

/// Apply `--format` to every enabled output that can hold it. Outputs whose
/// channel count or sRGB tag the format cannot carry keep their own format.
pub(super) fn apply_format(profile: &mut PackProfile, choice: FormatChoice) -> Vec<String> {
    let mut notes = Vec::new();
    for output in profile.outputs.iter_mut().filter(|output| output.enabled) {
        let format = match choice {
            FormatChoice::Fixed(format) => format,
            FormatChoice::Block { dds, ktx2 } => {
                if output.format.extension() == "ktx2" {
                    ktx2
                } else {
                    dds
                }
            }
        };
        let channels = output.channels.len();
        let reason = if !format.allows_channels(channels) {
            Some(format!("{channels} channel(s)"))
        } else if output.srgb && !format.allows_srgb(channels) {
            Some("sRGB colour".to_owned())
        } else {
            None
        };
        match reason {
            Some(reason) => notes.push(format!(
                "{} kept {}: {} cannot hold {reason}",
                output.label,
                output.format.label(),
                format.label()
            )),
            None => output.format = format,
        }
    }
    notes
}
