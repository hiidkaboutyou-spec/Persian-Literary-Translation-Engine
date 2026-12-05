//! An editor draft is not proof that its source and translation plan are still current.
use project_engine::application::{
    silent_sink, ApplicationService, CheckedChapterTitle, CheckedManualEdit, TranslationConfig,
};
use std::fs;

const ORIGINAL: &str = "---\ntitle: The House\nauthor: A. Writer\n---\n\n# Chapter 1\n\nThe wind came down the ravine.\n";
const CHANGED: &str = "---\ntitle: The House\nauthor: B. Writer\n---\n\n# Chapter 1\n\nThe wind came down the ravine.\n";
const EDIT: &str = "باد از دره می‌گذشت.";

#[test]
fn same_prose_new_source_rejects_old_editor_drafts_before_writing() {
    assert_eq!(ORIGINAL.len(), CHANGED.len());
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.md");
    let root = dir.path().join("book");
    fs::write(&input, ORIGINAL).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Fixture", Some(&input), &mut sink).unwrap();
    let translate = |sink: &mut project_engine::application::VecEventSink| {
        service.analyze_book(&project, sink).unwrap();
        service
            .start_translation(
                &project,
                &TranslationConfig {
                    provider: "echo".into(),
                    ..TranslationConfig::default()
                },
                sink,
            )
            .unwrap();
    };
    translate(&mut sink);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let draft = |chapter: &project_engine::application::TranslatedChapter| {
        let p = &chapter.paragraphs[0];
        service.apply_manual_translation_edit_checked(
            &project,
            CheckedManualEdit {
                chapter_index: 0,
                paragraph_id: &p.paragraph_id,
                expected_text: &p.translated,
                expected_revision_count: p.revisions.len(),
                new_text: EDIT,
                reviewer: None,
            },
            &mut silent_sink(),
        )
    };
    let stored = project.layout.source_dir.join("source.md");
    let artifact = fs::read_dir(&project.layout.chapters_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let raw_baseline = fs::read(&artifact).unwrap();
    let raw_manifest = fs::read(&project.layout.manifest).unwrap();
    let raw_events = service.history(&project).unwrap();

    // The full content changes, but the chapter text and file size do not.
    fs::write(&stored, CHANGED).unwrap();
    let blocked = draft(&chapter).unwrap_err();
    assert_eq!(blocked.code(), "edit_conflict");
    assert!(blocked.to_string().contains("stored source changed"));
    assert_eq!(fs::read(&artifact).unwrap(), raw_baseline);
    assert_eq!(fs::read(&project.layout.manifest).unwrap(), raw_manifest);
    assert_eq!(service.history(&project).unwrap(), raw_events);

    fs::write(&stored, ORIGINAL).unwrap();
    assert_eq!(draft(&chapter).unwrap().new, EDIT);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(chapter.paragraphs[0].translated, EDIT);
    let title = CheckedChapterTitle {
        project_id: service.snapshot(&project).unwrap().project_id,
        chapter_index: 0,
        chapter_id: chapter.chapter_id.clone(),
        source_fingerprint: chapter.source_fingerprint.clone(),
        context_fingerprint: chapter.context_fingerprint.clone(),
        translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
        expected_title: chapter
            .translated_title
            .clone()
            .unwrap_or(chapter.title.clone()),
        expected_revision_count: 0,
        new_title: "فصل نخست: دره".into(),
        reviewer: None,
    };

    let initial = fs::read(&artifact).unwrap();
    fs::write(&input, CHANGED).unwrap();
    let replacement = service.import_book(&project, &input, &mut sink).unwrap();
    assert_eq!(fs::read_to_string(&stored).unwrap(), ORIGINAL);
    assert_eq!(
        fs::read_to_string(root.join(replacement.stored_relative_path)).unwrap(),
        CHANGED
    );
    let after_import = fs::read(&project.layout.manifest).unwrap();
    let events = service.history(&project).unwrap();
    let blocked = draft(&chapter).unwrap_err();
    assert_eq!(blocked.code(), "edit_conflict");
    assert!(blocked
        .to_string()
        .contains("older source or translation run"));
    assert_eq!(
        service
            .apply_checked_chapter_title(&project, &title, &mut sink)
            .unwrap_err()
            .code(),
        "edit_conflict"
    );
    assert_eq!(fs::read(&artifact).unwrap(), initial);
    assert_eq!(fs::read(&project.layout.manifest).unwrap(), after_import);
    assert_eq!(service.history(&project).unwrap(), events);
}

#[test]
fn reimport_same_filename_keeps_both_source_copies_and_reuses_identical_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.md");
    let root = dir.path().join("book");
    fs::write(&input, ORIGINAL).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Fixture", Some(&input), &mut sink).unwrap();
    let original = root.join("source/source.md");
    fs::write(&input, CHANGED).unwrap();
    let replacement = service.import_book(&project, &input, &mut sink).unwrap();
    assert_ne!(root.join(&replacement.stored_relative_path), original);
    assert_eq!(fs::read_to_string(&original).unwrap(), ORIGINAL);
    let next = root.join(&replacement.stored_relative_path);
    assert_eq!(fs::read_to_string(&next).unwrap(), CHANGED);
    assert_eq!(replacement.original_filename, "source.md");
    assert_eq!(next.file_name().unwrap(), "source.md");
    let duplicate = service.import_book(&project, &input, &mut sink).unwrap();
    assert_eq!(
        duplicate.stored_relative_path,
        replacement.stored_relative_path
    );
    fs::write(&input, ORIGINAL).unwrap();
    let restored = service.import_book(&project, &input, &mut sink).unwrap();
    assert_eq!(root.join(restored.stored_relative_path), original);
    assert_eq!(fs::read_to_string(next).unwrap(), CHANGED);
}

#[test]
fn explicit_new_run_for_reimported_source_keeps_previous_translation_and_export() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.md");
    let root = dir.path().join("book");
    fs::write(&input, ORIGINAL).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Fixture", Some(&input), &mut sink).unwrap();
    let config = TranslationConfig {
        provider: "echo".into(),
        ..TranslationConfig::default()
    };
    service.analyze_book(&project, &mut sink).unwrap();
    let before = service
        .start_translation(&project, &config, &mut sink)
        .unwrap();
    let word = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let exported_path = project.layout.export_dir.join(word.relative_path);
    let exported_before = fs::read(&exported_path).unwrap();
    let progress_before = fs::read(&project.layout.progress_file).unwrap();
    let artifact = fs::read_dir(&project.layout.chapters_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let artifact_before = fs::read(&artifact).unwrap();

    fs::write(&input, CHANGED).unwrap();
    let next = service.import_book(&project, &input, &mut sink).unwrap();
    let archive_root = root.join("translation-archive");
    assert_eq!(
        service.snapshot(&project).unwrap().next_action,
        project_engine::application::NextAction::RunAnalysis
    );
    assert!(matches!(
        service.start_translation(&project, &config, &mut sink),
        Err(project_engine::application::ApplicationError::AnalysisFailed(_))
    ));
    assert!(
        !archive_root.exists(),
        "re-import alone may not move the old run"
    );
    service.analyze_book(&project, &mut sink).unwrap();
    assert!(matches!(
        service.resume_translation(&project, &config, &mut sink),
        Err(project_engine::application::ApplicationError::ResumeIncompatible(_))
    ));
    assert_eq!(
        fs::read(&project.layout.progress_file).unwrap(),
        progress_before
    );

    fs::write(&archive_root, "reserved").unwrap();
    assert!(matches!(
        service.start_translation(&project, &config, &mut sink),
        Err(project_engine::application::ApplicationError::PersistenceFailure(_))
    ));
    assert_eq!(
        fs::read(&project.layout.progress_file).unwrap(),
        progress_before
    );
    assert_eq!(fs::read(&artifact).unwrap(), artifact_before);
    assert_eq!(fs::read(&exported_path).unwrap(), exported_before);
    fs::remove_file(&archive_root).unwrap();

    let active = service
        .start_translation(&project, &config, &mut sink)
        .unwrap();
    assert_eq!(active.source_fingerprint, next.fingerprint);
    assert_ne!(before.source_fingerprint, active.source_fingerprint);
    let archived = fs::read_dir(&archive_root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::read(archived.join("run/progress.json")).unwrap(),
        progress_before
    );
    assert_eq!(
        fs::read(
            archived
                .join("run/chapters")
                .join(artifact.file_name().unwrap())
        )
        .unwrap(),
        artifact_before
    );
    assert_eq!(fs::read(&exported_path).unwrap(), exported_before);
    assert_eq!(
        fs::read_to_string(root.join("source/source.md")).unwrap(),
        ORIGINAL
    );
    assert!(service
        .render_book_preview_html(&project)
        .unwrap()
        .contains("B. Writer"));
}

#[test]
fn renamed_source_starts_fresh_review_and_keeps_old_human_decisions() {
    use project_engine::application::{ApplicationError, DecisionAction};
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first.txt");
    let revised = temp.path().join("revised.txt");
    fs::write(
        &first,
        "Chapter 1\n\nFarhad waited there. Farhad remembered the garden.\n",
    )
    .unwrap();
    fs::write(
        &revised,
        "Chapter 1\n\nNiloofar carried the lantern. Niloofar listened.\n",
    )
    .unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        temp.path().join("book"),
        "Book",
        Some(&first),
        &mut sink,
    )
    .unwrap();
    let original_analysis = service.analyze_book(&project, &mut sink).unwrap();
    let old = service
        .list_review_items(&project, None, None)
        .unwrap()
        .into_iter()
        .find(|item| item.subject.contains("Farhad"))
        .expect("old character proposal");
    service
        .decide_review_item(
            &project,
            &old.id,
            DecisionAction::Reject,
            None,
            "Reader",
            "Reviewed older source",
            &mut sink,
        )
        .unwrap();
    let old_ledger = fs::read(&project.layout.review_file).unwrap();
    let analytical = project.layout.intelligence_dir.join("deterministic.json");
    let old_analysis = fs::read(&analytical).unwrap();
    let archive_root = project.layout.root.join("review/archive");
    service.import_book(&project, &revised, &mut sink).unwrap();

    assert_eq!(service.snapshot(&project).unwrap().review.total, 0);
    assert!(matches!(
        service.get_review_item(&project, &old.id),
        Err(ApplicationError::AnalysisFailed(_))
    ));
    assert!(matches!(
        service.decide_review_item(
            &project,
            &old.id,
            DecisionAction::Defer,
            None,
            "Reader",
            "Old source",
            &mut sink
        ),
        Err(ApplicationError::AnalysisFailed(_))
    ));
    assert_eq!(fs::read(&project.layout.review_file).unwrap(), old_ledger);

    // A ledger that cannot be tied to the project's last analyzed source is
    // neither silently attached nor used to generate replacement artifacts.
    let mut unrelated: serde_json::Value = serde_json::from_slice(&old_ledger).unwrap();
    unrelated["manuscript_id"] = serde_json::json!("unrelated-manuscript");
    let unrelated = serde_json::to_vec(&unrelated).unwrap();
    fs::write(&project.layout.review_file, &unrelated).unwrap();
    assert!(service.analyze_book(&project, &mut sink).is_err());
    assert_eq!(fs::read(&project.layout.review_file).unwrap(), unrelated);
    assert_eq!(fs::read(&analytical).unwrap(), old_analysis);
    assert!(!archive_root.exists());
    fs::write(&project.layout.review_file, &old_ledger).unwrap();

    fs::write(&archive_root, "reserved").unwrap();
    assert!(service.analyze_book(&project, &mut sink).is_err());
    assert_eq!(fs::read(&project.layout.review_file).unwrap(), old_ledger);
    assert_eq!(fs::read(&analytical).unwrap(), old_analysis);
    fs::remove_file(&archive_root).unwrap();

    let new_analysis = service.analyze_book(&project, &mut sink).unwrap();
    assert_ne!(original_analysis.manuscript_id, new_analysis.manuscript_id);
    let list = service.list_review_items(&project, None, None).unwrap();
    assert!(list.iter().any(|item| item.subject.contains("Niloofar")));
    assert!(!list.iter().any(|item| item.id == old.id));
    assert_eq!(service.snapshot(&project).unwrap().review.rejected, 0);
    let stored = fs::read_dir(&archive_root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::read(stored.join("review-ledger.json")).unwrap(),
        old_ledger
    );
    let earlier = fs::read_dir(&stored)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("deterministic-")
        })
        .unwrap();
    assert_eq!(fs::read(earlier).unwrap(), old_analysis);
    service.analyze_book(&project, &mut sink).unwrap();
    assert_eq!(fs::read_dir(&archive_root).unwrap().count(), 1);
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
    assert!(service
        .render_book_preview_html(&project)
        .unwrap()
        .contains("Niloofar"));
}
