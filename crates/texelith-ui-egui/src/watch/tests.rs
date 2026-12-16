use super::*;
use crate::{command_adapter::UiAction, export_jobs::ExportJobs};
use std::sync::Arc;
use texelith_core::{
    CommandRequest, Effect, Extent, InputInterpretation, MapKind, ParameterAddress, ParameterId,
    ParameterValue, SourceDescriptor,
};

fn photo(extent: Extent) -> Controls {
    crate::test_support::photo_controls(7, extent).unwrap()
}

/// A parameter edit: one new document revision.
fn edit(c: &mut Controls, value: f32) {
    let snapshot = c.session().snapshot().unwrap();
    let mut node = snapshot.graph.material_outputs().unwrap()[&MapKind::Roughness].node;
    while snapshot
        .graph
        .material_node(node)
        .unwrap()
        .params
        .parameter(ParameterId::Curve)
        .is_err()
    {
        node = snapshot.graph.material_node(node).unwrap().inputs[0]
            .source
            .node;
    }
    c.action(UiAction::Change {
        address: ParameterAddress {
            node,
            parameter: ParameterId::Curve,
        },
        value: ParameterValue::Curve(vec![[0.0, value], [1.0, value]]),
    });
}

/// What a save does: store the export settings (`save_project_to`), then,
/// when the project worker finishes, mark the document saved at its path.
fn finish_save(c: &mut Controls, path: &Path) {
    let settings = c.packing_plan().unwrap();
    c.action(UiAction::Request(CommandRequest::SetExportSettings {
        settings,
    }));
    let (revision, view) = (c.session.document_revision(), c.session.view_revision());
    assert!(c.session.mark_project_saved(revision, view));
    c.projects.path = Some(path.to_owned());
}

fn export_effects(c: &mut Controls) -> Vec<(Effect, ExportOptions)> {
    c.take_export_effects()
        .into_iter()
        .filter(|(effect, _)| matches!(effect, Effect::Export { .. }))
        .collect()
}

#[test]
fn a_finished_save_queues_one_auto_export_into_the_last_folder() {
    let root = crate::test_support::unique_temp_dir("auto-export-request");
    let mut c = photo(Extent::new(8, 8).unwrap());
    let project = root.join("doc.texelith");
    finish_save(&mut c, &project);
    c.watch.auto_export = true;
    c.tick_watch();

    // No manual export yet: one message, shown once.
    edit(&mut c, 0.3);
    c.tick_watch();
    finish_save(&mut c, &project);
    c.messages.toast = None;
    c.tick_watch();
    assert!(export_effects(&mut c).is_empty());
    assert_eq!(
        c.watch.error.as_deref(),
        Some(text("auto-export-needs-export").as_str())
    );
    assert!(c.messages.toast.is_some());
    c.messages.toast = None;
    edit(&mut c, 0.35);
    c.tick_watch();
    finish_save(&mut c, &project);
    c.tick_watch();
    assert!(c.messages.toast.is_none(), "the same error is not repeated");

    // After a manual export the save exports there, replacing its files only.
    let confirmed = root.join("confirmed");
    c.watch.last = Some(LastExport {
        options: ExportOptions {
            destination: confirmed.clone(),
            ..c.export_options().clone()
        },
        revision: 0,
    });
    let typed = root.join("typed-but-not-exported");
    c.export_options_mut().destination = typed.clone();
    edit(&mut c, 0.4);
    c.tick_watch();
    assert!(
        export_effects(&mut c).is_empty(),
        "editing alone does not export"
    );
    finish_save(&mut c, &project);
    c.tick_watch();
    assert!(c.auto_export_requested());
    let effects = export_effects(&mut c);
    assert_eq!(effects.len(), 1);
    let options = &effects[0].1;
    assert!(options.replace_existing);
    // The captured folder is the confirmed one, made absolute.
    assert_eq!(options.destination.file_name(), confirmed.file_name());
    assert!(options.destination.is_absolute());
    assert_eq!(c.export_options().destination, typed);
    assert!(!c.export_options().replace_existing);
    assert!(
        !c.session.has_unsaved_project(),
        "the export keeps the save clean"
    );
    assert_eq!(c.auto_export_status(), Some(text("auto-export-running")));
}

#[test]
fn idle_edits_export_once_per_revision_and_only_when_enabled() {
    let root = crate::test_support::unique_temp_dir("auto-export-idle");
    let mut c = photo(Extent::new(8, 8).unwrap());
    c.watch.auto_export = true;
    c.watch.last = Some(LastExport {
        options: ExportOptions {
            destination: root.join("set"),
            ..c.export_options().clone()
        },
        revision: c.session.document_revision(),
    });
    c.watch.idle_seconds = 0;
    edit(&mut c, 0.6);
    c.tick_watch();
    assert!(export_effects(&mut c).is_empty(), "idle exports are opt-in");

    c.watch.idle = true;
    c.tick_watch();
    assert_eq!(export_effects(&mut c).len(), 1);
    // A failed idle export is not retried for the same revision.
    let revision = c.session.document_revision();
    c.auto_export_failed("disk full".into(), revision);
    c.tick_watch();
    assert!(export_effects(&mut c).is_empty());
    assert_eq!(
        c.auto_export_status(),
        Some(with("auto-export-failed", &[("error", "disk full".into())]))
    );
    edit(&mut c, 0.7);
    c.tick_watch();
    assert_eq!(export_effects(&mut c).len(), 1);
}

#[test]
fn a_new_document_starts_with_auto_export_off() {
    let mut c = photo(Extent::new(8, 8).unwrap());
    c.watch.auto_export = true;
    c.tick_watch();
    c.new_project_document();
    c.tick_watch();
    assert!(!c.watch.auto_export);
}

#[test]
fn a_changed_source_photo_is_offered_for_reload() {
    let root = crate::test_support::unique_temp_dir("watch-source");
    let source_path = root.join("photo.png");
    std::fs::write(&source_path, b"first").unwrap();
    let mut c = photo(Extent::new(8, 8).unwrap());
    let source = SourceDescriptor {
        content_hash: [7; 32],
        extent: Extent::new(8, 8).unwrap(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    c.record_project_source(&source, source_path.clone());
    assert_eq!(c.watched_source_path(), Some(source_path.clone()));

    c.watch.watch_source = true;
    c.tick_watch();
    assert!(
        c.watch.source_changed.is_none(),
        "the first look is the baseline"
    );
    let rewind = |c: &mut Controls| {
        let source = c.watch.source.as_mut().unwrap();
        source.checked = Instant::now()
            .checked_sub(SOURCE_POLL * 2)
            .unwrap_or(source.checked);
    };
    rewind(&mut c);
    c.tick_watch();
    assert!(
        c.watch.source_changed.is_none(),
        "an unchanged file is quiet"
    );

    std::fs::write(&source_path, b"second, longer").unwrap();
    rewind(&mut c);
    c.tick_watch();
    assert_eq!(c.watch.source_changed, Some(source_path.clone()));
    // Unsaved documents cannot reload: the person is told to save first.
    c.reload_watched_source();
    assert_eq!(c.projects.feedback, text("watch-source-save-first"));
    assert!(c.watch.reloading.is_none());

    // Ignoring clears the offer; the next change offers again.
    c.watch.source_changed = Some(source_path.clone());
    c.ignore_watched_source();
    assert!(c.watch.source_changed.is_none());
    std::fs::write(&source_path, b"third, longer still").unwrap();
    rewind(&mut c);
    c.tick_watch();
    assert_eq!(c.watch.source_changed, Some(source_path));
    // The Mix document never watches a source.
    c.activate_document(DocumentFamily::Mix);
    assert_eq!(c.watched_source_path(), None);
}

/// A native adapter for GPU tests, or `None` without one.
pub(crate) fn device() -> Option<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
    let backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::PRIMARY
    };
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = crate::material_ui::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
        .min_by_key(|a| a.get_info().device_type != wgpu::DeviceType::DiscreteGpu)?;
    let (device, queue) =
        crate::material_ui::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: 4096,
                ..Default::default()
            },
            ..Default::default()
        }))
        .ok()?;
    Some((Arc::new(device), Arc::new(queue)))
}

fn files(folder: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            (file_name(&path), std::fs::read(&path).unwrap())
        })
        .collect()
}

#[test]
fn auto_export_after_save_writes_the_files_of_a_manual_export() {
    if crate::gpu_availability::skip_if_no_gpu() {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("SKIP GPU: no GPU adapter (auto_export_after_save)");
        return;
    };
    let gpu = Arc::new(
        texelith_gpu::GpuWorker::spawn(device.clone(), queue, Default::default()).unwrap(),
    );
    let extent = Extent::new(32, 32).unwrap();
    let pixels = texelith_gpu::TypedSourcePixels::Rgba8 {
        pixels: [150, 90, 60, 255].repeat(32 * 32).into(),
        interpretation: InputInterpretation::SrgbPhoto,
    };
    let source = pixels.descriptor(extent).unwrap();
    gpu.install_typed_source(texelith_gpu::TypedSourceUpload {
        descriptor: source.clone(),
        pixels,
    })
    .unwrap();
    let wait = |mut done: Box<dyn FnMut() -> bool + '_>| {
        let started = Instant::now();
        while !done() {
            let _ = device.poll(wgpu::PollType::Poll);
            assert!(started.elapsed() < Duration::from_secs(90), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    wait(Box::new(|| {
        matches!(
            gpu.try_event(),
            Some(texelith_gpu::WorkerEvent::SourceReady { content_hash })
                if content_hash == source.content_hash
        )
    }));
    let root = crate::test_support::unique_temp_dir("auto-export-gpu");
    let mut c = Controls::new_material();
    c.open_image("auto-export-fixture.png".into());
    let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
        panic!("missing import effect");
    };
    c.complete_import(token, source).unwrap();
    let mut jobs = ExportJobs::spawn(gpu.clone()).unwrap();
    let finish = |c: &mut Controls, jobs: &mut ExportJobs| {
        jobs.tick(c);
        wait(Box::new(|| {
            jobs.tick(c);
            !c.export_busy() && c.watch.job == AutoJob::Idle
        }));
        c.export_status().cloned().unwrap()
    };

    // A manual export chooses the folder.
    let folder = root.join("set");
    c.export_options_mut().destination = folder.clone();
    c.request_material_export().unwrap();
    let status = finish(&mut c, &mut jobs);
    assert_eq!(status.stage, texelith_gpu::ExportStage::Completed);
    assert!(c.watch.last.is_some());
    let before = files(&folder);

    // Edit and save: the save exports again into the same folder.
    let project = root.join("doc.texelith");
    finish_save(&mut c, &project);
    jobs.tick(&mut c);
    c.watch.auto_export = true;
    edit(&mut c, 0.15);
    jobs.tick(&mut c);
    finish_save(&mut c, &project);
    let status = finish(&mut c, &mut jobs);
    assert_eq!(status.stage, texelith_gpu::ExportStage::Completed);
    assert_eq!(c.watch.error, None);
    assert_eq!(c.auto_export_status(), Some(text("auto-export-done-now")));
    assert!(c.export.feedback.is_empty());
    let automatic = files(&folder);
    assert_eq!(
        automatic.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>()
    );
    assert_ne!(automatic, before, "the edit reached the exported files");

    // A manual export of the same state elsewhere writes identical files.
    let manual = root.join("manual");
    c.export_options_mut().destination = manual.clone();
    c.request_material_export().unwrap();
    assert_eq!(
        finish(&mut c, &mut jobs).stage,
        texelith_gpu::ExportStage::Completed
    );
    let manual = files(&manual);
    assert_eq!(
        manual.keys().collect::<Vec<_>>(),
        automatic.keys().collect::<Vec<_>>()
    );
    // Maps match byte for byte; only the JSON records name their folder.
    let differing: Vec<_> = manual
        .iter()
        .filter(|(name, bytes)| automatic[*name] != **bytes)
        .map(|(name, _)| name.clone())
        .collect();
    assert!(
        differing.iter().all(|name| name.ends_with(".json")),
        "{differing:?}"
    );
    assert!(manual.keys().any(|name| name.ends_with(".png")));
    drop(jobs);
    gpu.close();
    let _ = gpu.join();
}
