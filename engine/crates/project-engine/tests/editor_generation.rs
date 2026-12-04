use project_engine::application::{
    silent_sink, ApplicationService, CheckedChapterParagraph, CheckedChapterRevision,
    CheckedChapterSave, CheckedChapterTitle, CheckedManualEdit, TranslationConfig,
};
use std::fs;

#[test]
fn old_editor_generation_cannot_write_after_same_prose_is_retranslated() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("draft.md");
    let root = dir.path().join("book");
    let first = "---\ntitle: The House\nauthor: A. Writer\n---\n\n# Chapter 1\n\nThe wind came down the ravine.\n";
    fs::write(&source, first).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Fixture", Some(&source), &mut sink).unwrap();
    let config = TranslationConfig {
        provider: "echo".into(),
        ..TranslationConfig::default()
    };
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(&project, &config, &mut sink)
        .unwrap();

    let old = service.get_editor_chapter_snapshot(&project, 0).unwrap();
    let serialized = serde_json::to_value(&old).unwrap();
    assert_eq!(serialized["chapter_index"], 0);
    assert_eq!(serialized["generation"], old.generation);
    assert!(serialized["chapter"].is_null());
    let chapter = &old.chapter;
    let old_gen = &old.generation;
    let paragraph = &chapter.paragraphs[0];
    let project_id = service.snapshot(&project).unwrap().project_id;
    let title = || CheckedChapterTitle {
        project_id: project_id.clone(),
        chapter_index: 0,
        chapter_id: chapter.chapter_id.clone(),
        source_fingerprint: chapter.source_fingerprint.clone(),
        context_fingerprint: chapter.context_fingerprint.clone(),
        translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
        expected_title: chapter
            .translated_title
            .clone()
            .unwrap_or(chapter.title.clone()),
        expected_revision_count: chapter.title_revisions.len(),
        new_title: "دره و باد".into(),
        reviewer: None,
    };
    let prose = || CheckedChapterRevision {
        project_id: project_id.clone(),
        chapter_index: 0,
        chapter_id: chapter.chapter_id.clone(),
        source_fingerprint: chapter.source_fingerprint.clone(),
        context_fingerprint: chapter.context_fingerprint.clone(),
        translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
        edits: vec![CheckedChapterParagraph {
            paragraph_id: paragraph.paragraph_id.clone(),
            expected_text: paragraph.translated.clone(),
            expected_revision_count: paragraph.revisions.len(),
            new_text: "باد از دره می‌گذشت.".into(),
            publication_split: None,
        }],
        reviewer: None,
    };
    let single = || CheckedManualEdit {
        chapter_index: 0,
        paragraph_id: &paragraph.paragraph_id,
        expected_text: &paragraph.translated,
        expected_revision_count: paragraph.revisions.len(),
        new_text: "باد از دره می‌گذشت.",
        reviewer: None,
    };

    fs::write(&source, first.replace("A. Writer", "B. Writer")).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    service.analyze_book(&project, &mut sink).unwrap();
    service
        .start_translation(&project, &config, &mut sink)
        .unwrap();
    let current = service.get_editor_chapter_snapshot(&project, 0).unwrap();
    assert_eq!(
        &current.chapter, chapter,
        "the old text/identity guards must be identical"
    );
    assert_ne!(&current.generation, old_gen);
    let history = service.history(&project).unwrap();
    let manifest = fs::read(&project.layout.manifest).unwrap();

    for result in [
        service
            .apply_manual_translation_edit_checked_from_generation(
                &project,
                single(),
                old_gen,
                &mut sink,
            )
            .map(|_| ()),
        service
            .apply_checked_chapter_revision_from_generation(&project, &prose(), old_gen, &mut sink)
            .map(|_| ()),
        service
            .apply_checked_chapter_title_from_generation(&project, &title(), old_gen, &mut sink)
            .map(|_| ()),
        service
            .apply_checked_chapter_save_from_generation(
                &project,
                &CheckedChapterSave {
                    title: title(),
                    prose: prose(),
                },
                old_gen,
                &mut sink,
            )
            .map(|_| ()),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.code(), "edit_conflict");
        assert!(error
            .to_string()
            .contains("different source or translation run"));
    }
    assert_eq!(service.history(&project).unwrap(), history);
    assert_eq!(fs::read(&project.layout.manifest).unwrap(), manifest);
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        current.chapter
    );

    let committed = service
        .apply_checked_chapter_save_from_generation(
            &project,
            &CheckedChapterSave {
                title: title(),
                prose: prose(),
            },
            &current.generation,
            &mut sink,
        )
        .unwrap();
    assert_eq!(committed.saved_paragraphs, 1);
    let saved = service.get_editor_chapter_snapshot(&project, 0).unwrap();
    assert_eq!(
        saved.generation, current.generation,
        "successful saves keep their run token"
    );
    assert_eq!(saved.chapter.translated_title.as_deref(), Some("دره و باد"));
    assert_eq!(saved.chapter.paragraphs[0].translated, "باد از دره می‌گذشت.");
}
