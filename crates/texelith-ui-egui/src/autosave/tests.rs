use super::*;
use crate::{
    command_adapter::UiAction,
    test_support::{POLL_TIMEOUT, Studio, unique_temp_dir},
};
use texelith_core::CommandRequest;

/// Poll until `done`, running project IO and autosave replies.
fn wait(c: &mut Controls, done: impl Fn(&Controls) -> bool) {
    let start = Instant::now();
    while !done(c) {
        c.poll_project_io();
        c.autosave_poll();
        assert!(start.elapsed() < POLL_TIMEOUT, "{}", c.project_feedback());
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A dirty Mix document with autosave writing into `dir`.
fn mix_controls(dir: &Path) -> Controls {
    let mut c = Controls::new_material();
    c.autosave.dir = Some(dir.to_path_buf());
    c.start_mix(Some(crate::library::SOLIDS[0].1), 1024);
    c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
    assert!(
        c.family_dirty(DocumentFamily::Mix),
        "active {:?}, document {}, dirty {} / {}, {:?}",
        c.active,
        c.session.has_document(),
        c.session.is_dirty(),
        c.session.has_unsaved_project(),
        c.messages.command
    );
    c
}

fn edit(c: &mut Controls) {
    c.action(UiAction::Request(CommandRequest::AddPaintLayer {}));
}

fn copy_count(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(COPY_EXTENSION))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn autosave_writes_rotates_and_skips_unchanged() {
    let root = unique_temp_dir("autosave-rotate");
    let dir = root.join("recovery");
    let mut c = mix_controls(&dir);
    assert!(c.autosave_document(), "{:?}", c.autosave.error);
    wait(&mut c, |c| !c.autosave.busy());
    assert_eq!(c.autosave.error, None);
    assert_eq!(copy_count(&dir), 1);
    // Nothing changed: no second copy.
    assert!(!c.autosave_document());
    assert_eq!(copy_count(&dir), 1);
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(3));
        edit(&mut c);
        assert!(c.autosave_document());
        wait(&mut c, |c| !c.autosave.busy());
    }
    // Five copies written, the newest three kept.
    assert_eq!(copy_count(&dir), KEEP);
    let entries = scan(&dir);
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.meta.family, DocumentFamily::Mix);
    assert_eq!(entry.meta.original, None);
    // The copy is marked as a recovery file, never a shareable project; a
    // document never saved resolves its links against the copy itself.
    assert!(is_recovery_file(&entry.copy));
    assert!(!crate::library::is_project_file(&entry.copy));
    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&entry.copy).unwrap()).unwrap();
    assert_eq!(value["format"], "texelith.recovery");
    assert_eq!(
        crate::library::path_key(Path::new(value["base"].as_str().unwrap())),
        crate::library::path_key(&entry.copy)
    );
    assert_eq!(value["project"]["format"], "texelith.project");
    // A clean document drops its copies at the next tick.
    let revisions = (c.session.document_revision(), c.session.view_revision());
    let _ = c.session.mark_project_saved(revisions.0, revisions.1);
    c.autosave_tick();
    assert_eq!(copy_count(&dir), 0);
    assert!(scan(&dir).is_empty());
}

#[test]
fn switching_documents_writes_the_parked_one_and_the_timer_can_be_off() {
    let root = unique_temp_dir("autosave-switch");
    let dir = root.join("recovery");
    let mut c = mix_controls(&dir);
    c.set_autosave_minutes(0);
    c.autosave_tick();
    assert!(!c.autosave.busy(), "the timer is off");
    c.activate_document(DocumentFamily::Material);
    wait(&mut c, |c| !c.autosave.busy());
    assert_eq!(copy_count(&dir), 1);
    // The interval is remembered beside the recovery folder.
    assert_eq!(load_minutes(&dir), 0);
}

#[test]
fn recovery_never_touches_the_original_file_and_reopens_as_it() {
    let root = unique_temp_dir("autosave-original");
    let dir = root.join("recovery");
    let original = root.join("wall.texelith");
    let mut c = mix_controls(&dir);
    c.save_project_to(original.clone(), true).unwrap();
    wait(&mut c, |c| !c.project_busy());
    assert!(!c.family_dirty(DocumentFamily::Mix));
    let saved = std::fs::read(&original).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    edit(&mut c);
    assert!(c.autosave_document());
    wait(&mut c, |c| !c.autosave.busy());
    assert_eq!(std::fs::read(&original).unwrap(), saved);
    // A crash: nothing removes the copy, and the next start offers it.
    drop(c);
    let entries = scan(&dir);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0]
            .meta
            .original
            .as_deref()
            .map(crate::library::path_key),
        Some(crate::library::path_key(&original))
    );
    assert_eq!(entries[0].meta.title, "wall");
    assert!(entries[0].copy.starts_with(&dir));
    // Links are relative to the original project's location.
    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&entries[0].copy).unwrap()).unwrap();
    assert_eq!(
        crate::library::path_key(Path::new(value["base"].as_str().unwrap())),
        crate::library::path_key(&original)
    );

    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.controls.enable_autosave(Some(dir.clone()));
    assert!(studio.controls.autosave.dialog);
    studio.settle();
    let layout = studio.controls.autosave.layout.clone();
    assert!(layout.window.is_some() && layout.later.is_some());
    studio.click(layout.recover[0].center());
    assert!(!studio.controls.autosave.dialog, "the only entry was taken");
    let start = Instant::now();
    while studio.controls.active != DocumentFamily::Mix
        || studio.controls.projects.path.is_none()
        || studio.controls.project_busy()
    {
        studio.frame(Vec::new());
        studio.controls.poll_project_io();
        assert!(
            start.elapsed() < POLL_TIMEOUT,
            "{}",
            studio.controls.project_feedback()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let c = &mut studio.controls;
    assert_eq!(
        c.projects.path.as_deref().map(crate::library::path_key),
        Some(crate::library::path_key(&original))
    );
    assert!(
        c.family_dirty(DocumentFamily::Mix),
        "recovered work opens dirty"
    );
    assert_eq!(c.projects.name.as_deref(), Some("wall"));
    assert_eq!(std::fs::read(&original).unwrap(), saved);
    // Recovered work keeps the copy's key; saving it to the original file
    // makes it clean and its copies go.
    assert_eq!(c.autosave_key(DocumentFamily::Mix), entries[0].key);
    c.save_project_to(original.clone(), false).unwrap();
    wait(c, |c| !c.project_busy());
    assert!(
        !c.family_dirty(DocumentFamily::Mix),
        "{}",
        c.project_feedback()
    );
    assert_ne!(
        std::fs::read(&original).unwrap(),
        saved,
        "the person's save"
    );
    c.autosave_tick();
    assert_eq!(copy_count(&dir), 0);
}

#[test]
fn exit_keeps_unsaved_copies_unless_the_close_was_reviewed() {
    let root = unique_temp_dir("autosave-exit");
    let dir = root.join("recovery");
    let mut c = mix_controls(&dir);
    assert!(c.autosave_document());
    wait(&mut c, |c| !c.autosave.busy());
    c.autosave_exit();
    assert_eq!(
        copy_count(&dir),
        1,
        "unsaved work survives an unreviewed end"
    );
    c.close_approved = true;
    c.autosave_exit();
    assert_eq!(copy_count(&dir), 0);
    assert!(scan(&dir).is_empty());
}

#[test]
fn dialog_discards_one_entry_and_later_keeps_the_rest() {
    let root = unique_temp_dir("autosave-dialog");
    let dir = root.join("recovery");
    for title in ["first", "second"] {
        let mut c = mix_controls(&dir);
        c.projects.name = Some(title.into());
        // Untitled documents of different runs get different keys.
        c.autosave.nonce += u128::from(title == "second");
        assert!(c.autosave_document());
        wait(&mut c, |c| !c.autosave.busy());
        std::thread::sleep(Duration::from_millis(3));
    }
    let mut studio = Studio::new([1600., 1000.], 1.);
    studio.controls.enable_autosave(Some(dir.clone()));
    assert_eq!(studio.controls.autosave.offers.len(), 2);
    studio.settle();
    let discarded = studio.controls.autosave.offers[0].key.clone();
    let discard = studio.controls.autosave.layout.discard[0];
    studio.click(discard.center());
    assert_eq!(studio.controls.autosave.offers.len(), 1);
    assert!(copies(&dir, &discarded).is_empty());
    studio.settle();
    let later = studio.controls.autosave.layout.later.unwrap();
    studio.click(later.center());
    assert!(!studio.controls.autosave.dialog);
    studio.settle();
    assert!(studio.controls.autosave.layout.window.is_none());
    // Later keeps the copy for the next start.
    assert_eq!(scan(&dir).len(), 1);
    assert_eq!(copy_count(&dir), 1);
}

#[test]
fn copies_older_than_their_saved_project_are_dropped_on_start() {
    let root = unique_temp_dir("autosave-stale");
    let dir = root.join("recovery");
    std::fs::create_dir_all(&dir).unwrap();
    let original = root.join("saved.texelith");
    let key = "pstale";
    std::fs::write(
        dir.join(format!("{key}-0000000000001{COPY_EXTENSION}")),
        b"{}",
    )
    .unwrap();
    let meta = Meta {
        original: Some(original.clone()),
        title: "saved".into(),
        family: DocumentFamily::Material,
    };
    std::fs::write(meta_path(&dir, key), serde_json::to_vec(&meta).unwrap()).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    // Saved after the copy was taken.
    std::fs::write(&original, b"saved").unwrap();
    assert!(scan(&dir).is_empty());
    assert_eq!(copy_count(&dir), 0);
    assert!(!meta_path(&dir, key).exists());
    assert_eq!(std::fs::read(&original).unwrap(), b"saved");
}
