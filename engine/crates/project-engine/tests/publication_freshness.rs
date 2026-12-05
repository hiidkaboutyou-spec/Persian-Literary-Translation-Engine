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

    service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let second = fs::read(&path).unwrap();
    assert_ne!(second, original);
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
    assert_eq!(fs::read(path).unwrap(), second);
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
    for (path, old_bytes) in &initial {
        let state = after_rows
            .iter()
            .find(|row| row["relative_path"] == *path)
            .unwrap();
        let new_bytes = fs::read(project.layout.export_dir.join(path)).unwrap();
        if path == &latest.relative_path {
            assert_ne!(new_bytes, *old_bytes);
        } else {
            assert_eq!(state["stale"], true);
            assert_eq!(new_bytes, *old_bytes);
        }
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

    let replacement = dir.path().join("replacement.txt");
    fs::write(&replacement, "Chapter 1\n\nThen the lantern went dark.\n").unwrap();
    service
        .import_book(&project, &replacement, &mut sink)
        .unwrap();
    let new_source = service.snapshot(&reopen()).unwrap();
    assert!(new_source.export.is_none());
    assert!(rows(&new_source).is_empty());
    assert!(project
        .layout
        .export_dir
        .join(&latest.relative_path)
        .is_file());
}
