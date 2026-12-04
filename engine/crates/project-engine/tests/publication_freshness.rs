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
