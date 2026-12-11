use super::*;
use crate::startup::Config;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texelith_gpu::{GpuWorker, WorkerEvent};
fn err(e: impl ToString) -> String {
    e.to_string()
}
fn check(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.into()) }
}
fn pump(c: &mut Controls, device: &wgpu::Device, gpu: &GpuWorker) -> Result<(), String> {
    let start = Instant::now();
    while c.project_busy() {
        c.poll_project_io();
        if let Some(upload) = c.take_project_upload() {
            gpu.install_typed_source(upload).map_err(err)?;
        }
        device.poll(wgpu::PollType::Poll).map_err(err)?;
        while let Some(event) = gpu.try_event() {
            match event {
                WorkerEvent::SourceReady { content_hash } => {
                    c.ack_project_upload(content_hash);
                }
                other => return Err(format!("Project GPU upload: {other:?}")),
            }
        }
        if start.elapsed() > Duration::from_secs(60) {
            return Err("Project diagnostic timed out".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}
pub fn exercise(config: &Config) -> Result<serde_json::Value, String> {
    let parent = config
        .report
        .as_ref()
        .and_then(|p| p.parent())
        .unwrap_or(std::path::Path::new("target/evidence/T-088"));
    let root = parent.join(format!(
        "projects-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).map_err(err)?;
    let root = std::fs::canonicalize(root).map_err(err)?;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = config.backends()?;
    let instance = wgpu::Instance::new(desc);
    let adapter = crate::material_ui::block_on(instance.enumerate_adapters(config.backends()?))
        .into_iter()
        .find(|a| {
            config
                .adapter_name
                .as_ref()
                .is_none_or(|n| a.get_info().name.to_lowercase().contains(&n.to_lowercase()))
        })
        .ok_or("Requested native GPU adapter unavailable")?;
    crate::startup::validate_adapter(&adapter)?;
    let info = adapter.get_info();
    let (device, queue) =
        crate::material_ui::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: 4096,
                ..Default::default()
            },
            ..Default::default()
        }))
        .map_err(err)?;
    let device = Arc::new(device);
    let gpu = GpuWorker::spawn(device.clone(), Arc::new(queue), Default::default()).map_err(err)?;
    let result = (|| {
        let source = root.join("source.png");
        texelith_io::write_normal_png(
            &source,
            config.size,
            config.size,
            &[128, 64, 32].repeat(config.size as usize * config.size as usize),
            false,
        )
        .map_err(err)?;
        let upload = crate::material_ui::presenter::decode(
            &source,
            crate::material_ui::ImportKind::Photo,
            NormalConvention::OpenGl,
        )?;
        let mut c = Controls::new_material();
        c.open_image(source.clone());
        let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
            return Err("Missing import effect".into());
        };
        c.complete_import(token, upload.descriptor).map_err(err)?;
        c.action(UiAction::Request(CommandRequest::SetLocked {
            map: MapKind::Normal,
            locked: true,
        }));
        let project = root.join("material.texelith.json");
        c.save_project_to(project.clone(), true)?;
        pump(&mut c, &device, &gpu)?;
        check(!c.session().is_dirty(), c.project_feedback())?;
        let exact = c.session().snapshot().unwrap().graph;
        let mut reopened = Controls::new_material();
        reopened.open_project_path(project.clone());
        pump(&mut reopened, &device, &gpu)?;
        check(
            reopened.session().snapshot().is_some(),
            reopened.project_feedback(),
        )?;
        check(
            MaterialGraphDto::from(reopened.session().snapshot().unwrap().graph)
                == MaterialGraphDto::from(exact),
            "Recipe roundtrip changed graph",
        )?;
        check(
            reopened.session().view_state().maps[&MapKind::Normal].locked,
            "Lock was not restored",
        )?;
        let before = reopened.session().snapshot().unwrap();
        reopened.open_project_path(root.join("missing.texelith.json"));
        pump(&mut reopened, &device, &gpu)?;
        check(
            reopened.session().snapshot().unwrap() == before,
            "Failed open replaced the document",
        )?;
        reopened.save_project_to(project.clone(), false)?;
        reopened.action(UiAction::Request(CommandRequest::SetLocked {
            map: MapKind::Height,
            locked: true,
        }));
        pump(&mut reopened, &device, &gpu)?;
        check(
            reopened.session().is_dirty(),
            "Save cleaned edits made after capture",
        )?;
        // Two accepted opens race; the invalid newest token must retain the old recipe.
        reopened.open_project_path(project.clone());
        reopened.poll_project_io();
        reopened.open_project_path(root.join("newest-missing.texelith.json"));
        pump(&mut reopened, &device, &gpu)?;
        check(
            reopened.session().view_state().maps[&MapKind::Height].locked,
            "Stale open crossed the newest token",
        )?;
        texelith_io::write_normal_png(
            &source,
            config.size,
            config.size,
            &[200, 120, 40].repeat(config.size as usize * config.size as usize),
            true,
        )
        .map_err(err)?;
        let mut changed = Controls::new_material();
        changed.open_project_path(project.clone());
        pump(&mut changed, &device, &gpu)?;
        check(
            changed.session().snapshot().is_none() && !changed.project_asset_issues().is_empty(),
            "Changed asset was accepted without a prompt",
        )?;
        changed.resolve_project_asset(AssetChoice::UseChanged)?;
        pump(&mut changed, &device, &gpu)?;
        check(
            changed.session().snapshot().is_some() && changed.session().is_dirty(),
            "Use changed did not publish a dirty updated recipe",
        )?;
        std::fs::rename(&source, root.join("relinked.png")).map_err(err)?;
        let mut missing = Controls::new_material();
        missing.open_project_path(project);
        pump(&mut missing, &device, &gpu)?;
        check(
            missing
                .project_asset_issues()
                .first()
                .is_some_and(|i| !i.changed),
            "Missing asset was not offered for relink",
        )?;
        missing.resolve_project_asset(AssetChoice::Relink(root.join("relinked.png")))?;
        pump(&mut missing, &device, &gpu)?;
        check(
            missing
                .project_asset_issues()
                .first()
                .is_some_and(|i| i.changed),
            "Relink bypassed changed hash choice",
        )?;
        missing.resolve_project_asset(AssetChoice::Cancel)?;
        exercise_restart(&mut changed)?;
        Ok(
            serde_json::json!({"task":"T-088","passed":true,"adapter":info.name,"backend":format!("{:?}",info.backend),"size":config.size,"artifacts":root,"checks":["save/reopen exact recipe and locks","failed-open preservation","save during edits","pending-open token races","changed-asset choice","missing-asset relink and cancel","restart incomplete keep-stopped/retry choices and registry start","real typed GPU source upload"]}),
        )
    })();
    gpu.close();
    gpu.join().map_err(err)?;
    result
}
fn exercise_restart(c: &mut Controls) -> Result<(), String> {
    let snapshot = c.session.snapshot().ok_or("Missing restart fixture")?;
    let settings = c
        .session
        .export_settings()
        .ok_or("Missing captured settings")?
        .clone();
    let capture =
        ExportCapture::new(&snapshot, c.session.document_revision(), &settings).map_err(err)?;
    let items = (0..2)
        .map(|i| BatchInput {
            source: OpaqueLocator(format!("restart-{i}")),
            source_digest: [i as u8; 32],
            destinations: (0..settings.outputs.len())
                .map(|o| OpaqueLocator(format!("restart-{i}-{o}")))
                .collect(),
        })
        .collect();
    let job = BatchJob::new(88, capture, settings, items, false).map_err(|e| format!("{e:?}"))?;
    let mut checkpoint = job.checkpoint();
    checkpoint.items[0].state = BatchState::Committed;
    checkpoint.items[1].state = BatchState::Evaluating;
    let stopped = BatchJob::restore(checkpoint).map_err(|e| format!("{e:?}"))?;
    let recipe = stopped.recipe().clone();
    c.session.set_batch(stopped).map_err(|e| format!("{e:?}"))?;
    c.resolve_batch_restart(RestartChoice::KeepStopped)?;
    check(
        !c.session.batch().unwrap().can_start(),
        "Restart began without consent",
    )?;
    c.resolve_batch_restart(RestartChoice::RetryIncomplete)?;
    let resumed = c.session.batch().unwrap();
    check(
        resumed.items().len() == 1
            && resumed.items()[0].index == 1
            && resumed.recipe() == &recipe
            && resumed.pending_work().is_some(),
        "Restart requeued completed work or lost captured recipe/start command",
    )
}
pub fn run(config: &Config) -> Result<(), String> {
    let result = if config.workflow_smoke {
        (|| {
            let export = crate::export_jobs::smoke::exercise(config)?;
            let packing = crate::packing_editor::smoke::exercise(config)?;
            let batch = crate::batch_jobs::smoke::exercise(config)?;
            let projects = exercise(config)?;
            Ok(
                serde_json::json!({"task":"T-088","scenario":"workflow","passed":true,"export":export,"packing_ui":packing,"batch":batch,"projects":projects}),
            )
        })()
    } else {
        exercise(config)
    };
    let report = match &result {
        Ok(v) => v.clone(),
        Err(e) => serde_json::json!({"task":"T-088","passed":false,"error":e}),
    };
    let path = config.report.as_ref().ok_or("Missing report")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(err)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(&report).map_err(err)?).map_err(err)?;
    result.map(|_| ())
}

#[cfg(test)]
mod layer_photo_tests {
    use super::*;
    use crate::{controls::LayerPhotoKind, material_ui::MaterialIntegration};
    use std::{fs, path::Path};
    use texelith_io::{
        encoders::{PngChannels, PngColorIntent, encode_png8},
        project_io::read_project,
    };

    fn write_rgba(path: &Path, rgba: [u8; 4]) -> SourceDescriptor {
        let pixels = rgba.repeat(32 * 32);
        let png = encode_png8(32, 32, PngChannels::Rgba, PngColorIntent::Srgb, &pixels).unwrap();
        fs::write(path, png).unwrap();
        SourceDescriptor::from_rgba8(
            &pixels,
            Extent::new(32, 32).unwrap(),
            InputInterpretation::SrgbPhoto,
        )
        .unwrap()
    }

    fn until(
        runtime: &mut MaterialIntegration,
        c: &mut Controls,
        done: impl Fn(&MaterialIntegration, &Controls) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            c.poll_project_io();
            runtime.tick(c);
            if done(runtime, c) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{} | {}",
                runtime.status,
                c.project_feedback()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn project(path: &Path) -> ProjectFile {
        read_project(&fs::read(path).unwrap())
            .unwrap()
            .into_document()
    }

    fn project_device() -> (Arc<wgpu::Device>, Arc<wgpu::Queue>) {
        let backends = if cfg!(windows) {
            wgpu::Backends::DX12
        } else {
            wgpu::Backends::PRIMARY
        };
        let mut instance = wgpu::InstanceDescriptor::new_without_display_handle();
        instance.backends = backends;
        let instance = wgpu::Instance::new(instance);
        let adapter = crate::material_ui::block_on(instance.enumerate_adapters(backends))
            .into_iter()
            .find(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
            .unwrap();
        let (device, queue) =
            crate::material_ui::block_on(adapter.request_device(&Default::default())).unwrap();
        (Arc::new(device), Arc::new(queue))
    }

    #[test]
    fn fresh_decal_import_saves_reopens_rebases_and_relinks() {
        if crate::gpu_availability::skip_if_no_gpu() {
            return;
        }
        let (device, queue) = project_device();
        let fresh_gpu = || {
            Arc::new(GpuWorker::spawn(device.clone(), queue.clone(), Default::default()).unwrap())
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/evidence/T-220")
            .join(format!(
                "{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(root.join("moved")).unwrap();
        let input = root.join("input.png");
        let decal = root.join("decal.png");
        let input_source = write_rgba(&input, [23, 80, 128, 255]);
        let decal_source = write_rgba(&decal, [120, 50, 16, 93]);
        let bad = root.join("bad.png");
        fs::write(&bad, b"bad png").unwrap();

        let mut c = Controls::new_material();
        c.preview.split_view = false;
        let gpu = fresh_gpu();
        let mut runtime =
            MaterialIntegration::new(gpu.clone(), device.clone(), queue.clone()).unwrap();
        c.open_image(input.clone());
        until(&mut runtime, &mut c, |_, c| {
            c.session().snapshot().is_some()
        });
        c.action(UiAction::Request(CommandRequest::SelectMap {
            map: MapKind::Albedo,
        }));
        until(&mut runtime, &mut c, |r, _| r.publications > 0);
        let publications = runtime.publications;
        c.request_layer_photo(LayerPhotoKind::Decal, decal.clone(), None);
        until(&mut runtime, &mut c, |r, c| {
            c.session().view_state().selected_layer.is_some() && r.publications > publications
        });
        let layer = c.session().view_state().selected_layer.unwrap();
        let snapshot = c.session().snapshot().unwrap();

        let history = c.session().history();
        c.request_layer_photo(LayerPhotoKind::Decal, bad, None);
        until(&mut runtime, &mut c, |r, _| {
            r.status.contains("Import failed")
        });
        assert_eq!(c.session().snapshot(), Some(snapshot.clone()));
        assert_eq!(c.session().history(), history);

        let first = root.join("first.texelith.json");
        c.save_project_to(first.clone(), false).unwrap();
        until(&mut runtime, &mut c, |_, c| !c.project_busy());
        let saved = project(&first);
        assert_eq!(saved.assets.len(), 2);
        for (expected, path) in [(&input_source, "input.png"), (&decal_source, "decal.png")] {
            assert!(
                saved
                    .assets
                    .iter()
                    .any(|asset| asset.decoded_hash == expected.content_hash
                        && asset.interpretation == expected.interpretation
                        && asset.relative_path == path)
            );
        }

        c.action(UiAction::Request(CommandRequest::RemoveLayer {
            node: layer,
        }));
        let pruned = root.join("pruned.texelith.json");
        c.save_project_to(pruned.clone(), true).unwrap();
        until(&mut runtime, &mut c, |_, c| !c.project_busy());
        let pruned_assets = project(&pruned).assets;
        assert_eq!(pruned_assets.len(), 1);
        assert_eq!(pruned_assets[0].decoded_hash, input_source.content_hash);
        drop(runtime);
        gpu.close();
        gpu.join().unwrap();

        let mut reopened = Controls::new_material();
        reopened.preview.split_view = false;
        let gpu = fresh_gpu();
        let mut runtime = MaterialIntegration::new(gpu.clone(), device, queue).unwrap();
        reopened.open_project_path(first);
        until(&mut runtime, &mut reopened, |r, _| r.publications > 0);
        assert_eq!(reopened.session().snapshot().unwrap().graph, snapshot.graph);
        assert_eq!(reopened.session().project_assets(), saved.assets.as_slice());
        assert_eq!(
            SavedView::from(reopened.session().view_state().clone()),
            saved.view
        );
        assert_eq!(reopened.session().export_settings(), Some(&saved.export));

        let moved = root.join("moved/rebased.texelith.json");
        reopened.save_project_to(moved.clone(), true).unwrap();
        until(&mut runtime, &mut reopened, |_, c| !c.project_busy());
        let rebased = project(&moved);
        for asset in saved.assets {
            let updated = rebased.assets.iter().find(|a| a.id == asset.id).unwrap();
            assert_eq!(updated.relative_path, format!("../{}", asset.relative_path));
            assert_eq!(updated.decoded_hash, asset.decoded_hash);
        }
        assert_eq!(rebased.graph, saved.graph);

        let replacement = root.join("replacement.png");
        let replaced_source = write_rgba(&replacement, [100, 200, 80, 37]);
        fs::remove_file(decal).unwrap();
        reopened.open_project_path(moved);
        until(&mut runtime, &mut reopened, |_, c| !c.project_busy());
        assert!(!reopened.project_asset_issues()[0].changed);
        reopened
            .resolve_project_asset(AssetChoice::Relink(replacement))
            .unwrap();
        until(&mut runtime, &mut reopened, |_, c| !c.project_busy());
        assert!(reopened.project_asset_issues()[0].changed);
        reopened
            .resolve_project_asset(AssetChoice::UseChanged)
            .unwrap();
        until(&mut runtime, &mut reopened, |_, c| !c.project_busy());
        assert!(reopened.project_asset_issues().is_empty());
        let relinked = reopened.session().snapshot().unwrap();
        assert_eq!(
            relinked.graph.material_node(layer),
            snapshot.graph.material_node(layer)
        );
        let capture = ExportCapture::new(
            &relinked,
            reopened.session().document_revision(),
            reopened.session().export_settings().unwrap(),
        )
        .unwrap();
        assert!(capture.sources.contains(&replaced_source));
        assert!(!capture.sources.contains(&decal_source));
        assert!(reopened.session().is_dirty());
        drop(runtime);
        gpu.close();
        gpu.join().unwrap();
    }

    #[test]
    fn material_layer_real_photo_installs_and_first_save_reopens_both_sources() {
        if crate::gpu_availability::skip_if_no_gpu() {
            return;
        }
        let (device, queue) = project_device();
        let fresh_gpu = || {
            Arc::new(GpuWorker::spawn(device.clone(), queue.clone(), Default::default()).unwrap())
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/evidence/T-226")
            .join(format!(
                "{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&root).unwrap();
        let input = root.join("base.png");
        let photo = root.join("layer.png");
        let bad = root.join("bad.png");
        let input_source = write_rgba(&input, [23, 80, 128, 255]);
        let photo_source = write_rgba(&photo, [120, 50, 16, 255]);
        fs::write(&bad, b"bad png").unwrap();

        let mut c = Controls::new_material();
        c.preview.split_view = false;
        let gpu = fresh_gpu();
        let mut runtime =
            MaterialIntegration::new(gpu.clone(), device.clone(), queue.clone()).unwrap();
        c.open_image(input);
        until(&mut runtime, &mut c, |r, _| r.publications > 0);
        let base = c.session().snapshot().unwrap();
        let history = c.session().history();
        c.request_layer_photo(LayerPhotoKind::Material, bad, None);
        until(&mut runtime, &mut c, |_, c| {
            c.message.contains("Import failed")
        });
        assert_eq!(c.session().snapshot(), Some(base));
        assert_eq!(c.session().history(), history);
        assert!(c.session().view_state().selected_layer.is_none());

        let publications = runtime.publications;
        c.request_layer_photo(LayerPhotoKind::Material, photo.clone(), None);
        until(&mut runtime, &mut c, |r, c| {
            c.selected_material_layer() && r.publications > publications
        });
        let layer = c.session().view_state().selected_layer.unwrap();
        let snapshot = c.session().snapshot().unwrap();
        assert_eq!(c.project_source_path(&photo_source), Some(photo.as_path()));
        assert_eq!(texelith_core::layer_stack(&snapshot.graph), [layer]);

        let path = root.join("first.texelith.json");
        c.save_project_to(path.clone(), false).unwrap();
        until(&mut runtime, &mut c, |_, c| !c.project_busy());
        let saved = project(&path);
        assert_eq!(saved.assets.len(), 2);
        for (source, filename) in [(&input_source, "base.png"), (&photo_source, "layer.png")] {
            assert!(saved.assets.iter().any(|asset| {
                asset.decoded_hash == source.content_hash
                    && asset.interpretation == source.interpretation
                    && asset.relative_path == filename
            }));
        }
        drop(runtime);
        gpu.close();
        gpu.join().unwrap();

        let mut reopened = Controls::new_material();
        reopened.preview.split_view = false;
        let gpu = fresh_gpu();
        let mut runtime = MaterialIntegration::new(gpu.clone(), device, queue).unwrap();
        reopened.start_mix(crate::library::SOLIDS[0].1, 1024);
        let parked_mix = reopened.session().snapshot().unwrap();
        reopened.open_project_path(path);
        until(&mut runtime, &mut reopened, |r, c| {
            c.family == crate::controls::DocumentFamily::Material
                && !c.project_busy()
                && c.session().has_document()
                && r.publications > 0
        });
        let opened = reopened.session().snapshot().unwrap();
        assert_eq!(opened.graph, snapshot.graph);
        assert_eq!(reopened.session().project_assets(), saved.assets.as_slice());
        assert_eq!(
            SavedView::from(reopened.session().view_state().clone()),
            saved.view
        );
        let capture = ExportCapture::new(
            &opened,
            reopened.session().document_revision(),
            reopened.session().export_settings().unwrap(),
        )
        .unwrap();
        assert!(capture.sources.contains(&input_source));
        assert!(capture.sources.contains(&photo_source));
        reopened.activate_document(crate::controls::DocumentFamily::Mix);
        assert_eq!(reopened.session().snapshot(), Some(parked_mix));
        drop(runtime);
        gpu.close();
        gpu.join().unwrap();
    }
}
