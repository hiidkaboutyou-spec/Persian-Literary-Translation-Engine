//! Publication state follows durable edits, never merely attempted edits.
use project_engine::application::{
    silent_sink, ApplicationError, ApplicationService, CheckedChapterTitle, CheckedManualEdit,
    NextAction, ProjectStatus, TranslationConfig,
};
use std::fs;

#[test]
fn previous_word_output_survives_saved_prose_and_title_changes_but_is_not_current() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.txt");
    fs::write(&source, "Chapter 1\n\nThe wind came down the ravine.\n").unwrap();
    let root = dir.path().join("book");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Fixture", Some(&source), &mut sink).unwrap();
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(
            &project,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();
    let first = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let path = project.layout.export_dir.join(&first.relative_path);
    let original = fs::read(&path).unwrap();
    let manifest = fs::read(&project.layout.manifest).unwrap();
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = &chapter.paragraphs[0];

    let draft = |expected_text| CheckedManualEdit {
        chapter_index: 0,
        paragraph_id: &paragraph.paragraph_id,
        expected_text,
        expected_revision_count: 0,
        new_text: "باد از دره می‌گذشت.",
        reviewer: None,
    };
    assert!(matches!(
        service.apply_manual_translation_edit_checked(
            &project,
            draft("not the current text"),
            &mut sink
        ),
        Err(ApplicationError::EditConflict)
    ));
    assert_eq!(fs::read(&project.layout.manifest).unwrap(), manifest);
    assert!(!service.snapshot(&project).unwrap().export.unwrap().stale);

    // Block the staged artifact file after validation; the old chapter and
    // the current publication remain unchanged when the save never commits.
    let artifact = fs::read_dir(&project.layout.chapters_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let artifact_before = fs::read(&artifact).unwrap();
    let staged = artifact.with_extension("json.tmp");
    fs::create_dir(&staged).unwrap();
    assert!(matches!(
        service.apply_manual_translation_edit_checked(
            &project,
            draft(&paragraph.translated),
            &mut sink
        ),
        Err(ApplicationError::PersistenceFailure(_))
    ));
    fs::remove_dir(staged).unwrap();
    assert_eq!(fs::read(&artifact).unwrap(), artifact_before);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&project.layout.manifest).unwrap(), manifest);

    service
        .apply_manual_translation_edit_checked(&project, draft(&paragraph.translated), &mut sink)
        .unwrap();
    let project = ApplicationService::open_project(&root).unwrap();
    let snapshot = service.snapshot(&project).unwrap();
    let saved_export = snapshot.export.unwrap();
    assert!(saved_export.stale && saved_export.exists);
    assert_eq!(saved_export.relative_path, first.relative_path);
    assert_eq!(snapshot.status, ProjectStatus::ReadyToExport);
    assert_eq!(snapshot.next_action, NextAction::Export);
    assert_eq!(fs::read(&path).unwrap(), original);

    let regenerated = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let regenerated_path = project.layout.export_dir.join(regenerated.relative_path);
    let second = fs::read(&regenerated_path).unwrap();
    assert_ne!(second, original);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!service.snapshot(&project).unwrap().export.unwrap().stale);
    let title = CheckedChapterTitle {
        project_id: snapshot.project_id,
        chapter_index: 0,
        chapter_id: chapter.chapter_id,
        source_fingerprint: chapter.source_fingerprint,
        context_fingerprint: chapter.context_fingerprint,
        translation_plan_fingerprint: chapter.translation_plan_fingerprint,
        expected_title: chapter.translated_title.unwrap_or(chapter.title),
        expected_revision_count: 0,
        new_title: "فصل نخست: دره".into(),
        reviewer: None,
    };
    service
        .apply_checked_chapter_title(&project, &title, &mut sink)
        .unwrap();
    assert!(service.snapshot(&project).unwrap().export.unwrap().stale);
    assert_eq!(fs::read(path).unwrap(), original);
    assert_eq!(fs::read(regenerated_path).unwrap(), second);
}

#[test]
fn regenerating_one_format_keeps_older_other_exports_visible_and_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.txt");
    fs::write(&source, "Chapter 1\n\nThe wind came down the ravine.\n").unwrap();
    let root = dir.path().join("book");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Fixture", Some(&source), &mut sink).unwrap();
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(
            &project,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();
    let mut initial = Vec::new();
    for format in ["docx", "epub", "epub-vazirmatn"] {
        let written = service
            .export_project_as(&project, format, &mut sink)
            .unwrap();
        let data = fs::read(project.layout.export_dir.join(&written.relative_path)).unwrap();
        initial.push((written.relative_path, data));
    }
    let contents = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    initial.push((
        contents.relative_path.clone(),
        fs::read(project.layout.export_dir.join(&contents.relative_path)).unwrap(),
    ));
    let reopen = || ApplicationService::open_project(&root).unwrap();
    let before = service.snapshot(&reopen()).unwrap();
    let rows = |snap: &project_engine::application::ProjectSnapshot| {
        serde_json::to_value(snap).unwrap()["exports"]
            .as_array()
            .cloned()
            .expect("snapshot retains current and previous format records")
    };
    let before_rows = rows(&before);
    assert_eq!(before_rows.len(), 4);
    assert_eq!(before_rows[0]["relative_path"], contents.relative_path);
    assert!(before_rows
        .iter()
        .all(|row| row["exists"] == true && row["stale"] == false));

    let old = before.publication_metadata.unwrap();
    service
        .save_publication_metadata(
            &project,
            project_engine::application::CheckedPublicationMetadata {
                basis: old.basis,
                title: Some("عنوان تازه".into()),
                author: None,
            },
        )
        .unwrap();
    assert!(rows(&service.snapshot(&reopen()).unwrap())
        .iter()
        .all(|row| row["stale"] == true));
    let latest = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let after = service.snapshot(&reopen()).unwrap();
    assert_eq!(after.status, ProjectStatus::Exported);
    assert_eq!(
        after.export.as_ref().unwrap().relative_path,
        latest.relative_path
    );
    let after_rows = rows(&after);
    assert_eq!(after_rows.len(), 4);
    assert_eq!(after_rows[0]["relative_path"], latest.relative_path);
    assert_eq!(after_rows[0]["stale"], false);
    let regenerated = fs::read(project.layout.export_dir.join(&latest.relative_path)).unwrap();
    assert_eq!(latest.default_path.as_deref(), Some(initial[0].0.as_str()));
    assert_ne!(regenerated, initial[0].1);
    for (index, (path, old_bytes)) in initial.iter().enumerate() {
        let state = after_rows.iter().find(|row| row["relative_path"] == *path);
        if index == 0 {
            assert!(
                state.is_none(),
                "latest replaces the record, never the older file"
            );
        } else {
            assert_eq!(state.unwrap()["stale"], true);
        }
        assert_eq!(
            fs::read(project.layout.export_dir.join(path)).unwrap(),
            *old_bytes
        );
    }
    fs::remove_file(project.layout.export_dir.join(&contents.relative_path)).unwrap();
    let rows_after_missing = rows(&service.snapshot(&reopen()).unwrap());
    assert_eq!(
        rows_after_missing
            .iter()
            .find(|row| row["relative_path"] == contents.relative_path)
            .unwrap()["exists"],
        false
    );

    fs::write(&source, "Chapter 1\n\nThen the lantern went dark.\n").unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    let new_source = service.snapshot(&reopen()).unwrap();
    assert!(new_source.export.is_none());
    assert!(rows(&new_source).is_empty());
    let first_edition = project.layout.export_dir.join(&latest.relative_path);
    assert!(first_edition.is_file());
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(
            &project,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();
    let updated = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    assert_ne!(updated.relative_path, latest.relative_path);
    assert_eq!(fs::read(first_edition).unwrap(), regenerated);
    assert_eq!(
        fs::read(project.layout.export_dir.join(&initial[0].0)).unwrap(),
        initial[0].1
    );
    assert!(
        document_engine::ingest_file(project.layout.export_dir.join(updated.relative_path))
            .unwrap()
            .translation_units()
            .any(|p| p.original_text == "Then the lantern went dark.")
    );
    assert_eq!(service.snapshot(&reopen()).unwrap().exports.len(), 1);
}

#[test]
fn regenerating_word_never_overwrites_a_copy_edited_outside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.txt");
    fs::write(&source, "Chapter 1\n\nآزمایش کتاب و ویرایش فارسی.\n").unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        dir.path().join("book"),
        "Fixture",
        Some(&source),
        &mut sink,
    )
    .unwrap();
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(
            &project,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();

    let first = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let first_path = project.layout.export_dir.join(&first.relative_path);
    // Simulate the file being edited in another app. Even an unknown archive
    // must not be overwritten when regenerating from this saved project.
    let independent_bytes = b"independent book editor's copy";
    fs::write(&first_path, independent_bytes).unwrap();
    let next = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    assert_ne!(first.relative_path, next.relative_path);
    assert_eq!(fs::read(first_path).unwrap(), independent_bytes);
    let reopened = ApplicationService::open_project(&project.layout.root).unwrap();
    let snapshot = service.snapshot(&reopened).unwrap();
    assert_eq!(snapshot.exports.len(), 1);
    assert_eq!(snapshot.export.unwrap().relative_path, next.relative_path);
    let parsed =
        document_engine::ingest_file(project.layout.export_dir.join(next.relative_path)).unwrap();
    assert!(parsed
        .translation_units()
        .any(|p| p.original_text == "آزمایش کتاب و ویرایش فارسی."));
}

#[test]
#[cfg(any(
    windows,
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "aarch64", target_arch = "x86_64")
    )
))]
fn export_copy_verification_does_not_confuse_external_bytes_with_manuscript_freshness() {
    use project_engine::application::ExportCopyState::*;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("sample.txt");
    fs::write(
        &source,
        "Chapter 1: نخستین سطر\n\nدر باغ کوچک یک نامه پیدا شد.\n",
    )
    .unwrap();
    let root = dir.path().join("book");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Sample", Some(&source), &mut sink).unwrap();
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(
            &project,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();
    let word = service.export_project(&project, &mut sink).unwrap();
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let word_path = project.layout.export_dir.join(&word.relative_path);
    let touch_epub = project.layout.export_dir.join(&epub.relative_path);
    let original_word = fs::read(&word_path).unwrap();
    let original_epub = fs::read(&touch_epub).unwrap();
    let original_manifest = fs::read(&project.layout.manifest).unwrap();
    let verify = |relative: &str| {
        service
            .verify_export_copies(&project)
            .unwrap()
            .into_iter()
            .find(|r| r.relative_path == relative)
            .unwrap()
            .state
    };
    let snapshot_word = || {
        service
            .snapshot(&project)
            .unwrap()
            .exports
            .into_iter()
            .find(|r| r.relative_path == word.relative_path)
            .unwrap()
    };
    assert_eq!(verify(&word.relative_path), Verified);
    assert_eq!(verify(&epub.relative_path), Verified);
    assert_eq!(snapshot_word().copy_state, Unverified);
    fs::write(&touch_epub, &original_epub).unwrap();
    assert_eq!(verify(&epub.relative_path), Verified);

    let mut same_size_word = original_word.clone();
    same_size_word[0] ^= 1;
    fs::write(&word_path, &same_size_word).unwrap();
    assert_eq!(snapshot_word().copy_state, Unverified);
    assert_eq!(verify(&word.relative_path), ChangedOutsideProject);
    assert!(!snapshot_word().stale);
    assert_eq!(verify(&epub.relative_path), Verified);
    fs::write(&word_path, b"external edit, different length").unwrap();
    assert_eq!(snapshot_word().copy_state, ChangedOutsideProject);
    assert_eq!(verify(&word.relative_path), ChangedOutsideProject);
    fs::remove_file(&word_path).unwrap();
    assert_eq!(verify(&word.relative_path), Missing);
    fs::write(&word_path, &original_word).unwrap();
    assert_eq!(verify(&word.relative_path), Verified);
    assert_eq!(
        fs::read(&project.layout.manifest).unwrap(),
        original_manifest
    );

    #[cfg(unix)]
    {
        fs::remove_file(&word_path).unwrap();
        let other = dir.path().join("untracked.docx");
        fs::write(&other, &original_word).unwrap();
        std::os::unix::fs::symlink(&other, &word_path).unwrap();
        assert_eq!(snapshot_word().copy_state, Unavailable);
        assert_eq!(verify(&word.relative_path), Unavailable);
        fs::remove_file(&word_path).unwrap();
    }
    fs::write(&word_path, &same_size_word).unwrap();
    let regenerated = service.export_project(&project, &mut sink).unwrap();
    assert_ne!(regenerated.relative_path, word.relative_path);
    assert_eq!(fs::read(&word_path).unwrap(), same_size_word);
    assert_eq!(verify(&regenerated.relative_path), Verified);
    assert_eq!(verify(&epub.relative_path), Verified);
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&project.layout.manifest).unwrap()).unwrap();
    legacy["export"].as_object_mut().unwrap().remove("content");
    fs::write(
        &project.layout.manifest,
        serde_json::to_vec(&legacy).unwrap(),
    )
    .unwrap();
    assert_eq!(verify(&regenerated.relative_path), Unverified);
}
