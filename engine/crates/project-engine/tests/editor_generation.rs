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

#[test]
fn refreshed_editor_and_other_writer_remain_coherent_in_word_and_epub() {
    use project_engine::application::{EditorChapterSnapshot, ExportCopyState};

    const SOURCE: &str =
        "Chapter 1\n\nThe wind came down the ravine.\n\nThe lantern stood by the wall.\n";
    const SAVED_A: &str = "باد در دره می‌پیچید.";
    const SAVED_B: &str = "چراغ کنار دیوار بود.";
    const DRAFT_TITLE: &str = "باد و چراغ";
    const DRAFT_FIRST: &str = "باد از دره می‌گذرد.";
    const DRAFT_SECOND: &str = "نشان ISBN 978-1 کنار در می‌ماند.";
    const OTHER_WRITER: &str = "چراغِ روشن کنار دیوار می‌ماند.";
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("synthetic-novel.txt");
    let root = dir.path().join("book");
    fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let editor =
        ApplicationService::create_project(&root, "کتاب نمونه", Some(&source), &mut sink).unwrap();
    service.analyze_book(&editor, &mut sink).unwrap();
    service
        .start_translation(
            &editor,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();
    let second_window = ApplicationService::open_project(&root).unwrap();

    let id = service.snapshot(&editor).unwrap().project_id;
    let edit = |basis: &EditorChapterSnapshot, n: usize, new: &str, split: Option<bool>| {
        let p = &basis.chapter.paragraphs[n];
        CheckedChapterParagraph {
            paragraph_id: p.paragraph_id.clone(),
            expected_text: p.translated.clone(),
            expected_revision_count: p.revisions.len(),
            new_text: new.into(),
            publication_split: split,
        }
    };
    let prose = |basis: &EditorChapterSnapshot, edits| CheckedChapterRevision {
        project_id: id.clone(),
        chapter_index: 0,
        chapter_id: basis.chapter.chapter_id.clone(),
        source_fingerprint: basis.chapter.source_fingerprint.clone(),
        context_fingerprint: basis.chapter.context_fingerprint.clone(),
        translation_plan_fingerprint: basis.chapter.translation_plan_fingerprint.clone(),
        edits,
        reviewer: None,
    };
    let draft_title = |basis: &EditorChapterSnapshot, new: &str| CheckedChapterTitle {
        project_id: id.clone(),
        chapter_index: 0,
        chapter_id: basis.chapter.chapter_id.clone(),
        source_fingerprint: basis.chapter.source_fingerprint.clone(),
        context_fingerprint: basis.chapter.context_fingerprint.clone(),
        translation_plan_fingerprint: basis.chapter.translation_plan_fingerprint.clone(),
        expected_title: basis
            .chapter
            .translated_title
            .as_ref()
            .unwrap_or(&basis.chapter.title)
            .clone(),
        expected_revision_count: basis.chapter.title_revisions.len(),
        new_title: new.into(),
        reviewer: None,
    };

    let initial = service.get_editor_chapter_snapshot(&editor, 0).unwrap();
    assert_eq!(initial.chapter.paragraphs.len(), 2);
    service
        .apply_checked_chapter_revision_from_generation(
            &editor,
            &prose(
                &initial,
                vec![
                    edit(&initial, 0, SAVED_A, None),
                    edit(&initial, 1, SAVED_B, None),
                ],
            ),
            &initial.generation,
            &mut sink,
        )
        .unwrap();
    let word = service
        .export_project_as(&editor, "docx", &mut sink)
        .unwrap();
    let epub = service
        .export_project_as(&editor, "epub", &mut sink)
        .unwrap();
    let word_file = editor.layout.export_dir.join(&word.relative_path);
    let epub_file = editor.layout.export_dir.join(&epub.relative_path);
    let original_word = fs::read(&word_file).unwrap();
    let original_epub = fs::read(&epub_file).unwrap();

    let draft = service.get_editor_chapter_snapshot(&editor, 0).unwrap();
    let concurrent = service
        .get_editor_chapter_snapshot(&second_window, 0)
        .unwrap();
    service
        .apply_checked_chapter_revision_from_generation(
            &second_window,
            &prose(&concurrent, vec![edit(&concurrent, 1, OTHER_WRITER, None)]),
            &concurrent.generation,
            &mut sink,
        )
        .unwrap();

    let history_before_read = service.history(&editor).unwrap();
    let manifest_before_read = fs::read(&editor.layout.manifest).unwrap();
    let refreshed = service.get_editor_chapter_snapshot(&editor, 0).unwrap();
    assert_eq!(refreshed.generation, draft.generation);
    assert_eq!(refreshed.chapter.paragraphs[0], draft.chapter.paragraphs[0]);
    assert_eq!(
        refreshed.chapter.title_revisions,
        draft.chapter.title_revisions
    );
    assert_eq!(refreshed.chapter.paragraphs[1].translated, OTHER_WRITER);
    assert_eq!(service.history(&editor).unwrap(), history_before_read);
    assert_eq!(
        fs::read(&editor.layout.manifest).unwrap(),
        manifest_before_read
    );

    let split_text = format!("{DRAFT_FIRST}\n\n{DRAFT_SECOND}");
    let save = CheckedChapterSave {
        title: draft_title(&refreshed, DRAFT_TITLE),
        prose: prose(
            &refreshed,
            vec![edit(&refreshed, 0, &split_text, Some(true))],
        ),
    };
    let receipt = service
        .apply_checked_chapter_save_from_generation(
            &editor,
            &save,
            &refreshed.generation,
            &mut sink,
        )
        .unwrap();
    assert_eq!(receipt.saved_paragraphs, 1);
    let persisted = service
        .get_editor_chapter_snapshot(&second_window, 0)
        .unwrap();
    assert_eq!(
        persisted.chapter.translated_title.as_deref(),
        Some(DRAFT_TITLE)
    );
    assert_eq!(persisted.chapter.paragraphs[0].translated, split_text);
    assert!(persisted.chapter.paragraphs[0].publication_split);
    assert_eq!(
        persisted.chapter.paragraphs[1],
        refreshed.chapter.paragraphs[1]
    );
    assert_eq!(fs::read(&word_file).unwrap(), original_word);
    assert_eq!(fs::read(&epub_file).unwrap(), original_epub);
    let stale = service.snapshot(&editor).unwrap();
    assert_eq!(stale.exports.len(), 2);
    assert!(stale.exports.iter().all(|record| record.stale));

    // A separate writer can change away and back to the same visible bytes.
    // The old optimistic revision count still has to reject the whole title+prose save.
    let overlap = CheckedChapterSave {
        title: draft_title(&persisted, "عنوانِ ذخیره‌نشده"),
        prose: prose(
            &persisted,
            vec![edit(&persisted, 0, &split_text, Some(false))],
        ),
    };
    let temporary = format!("{DRAFT_FIRST}\n\nبند میانی.");
    let mut current = persisted;
    for text in [&temporary, &split_text] {
        service
            .apply_checked_chapter_revision_from_generation(
                &second_window,
                &prose(&current, vec![edit(&current, 0, text, Some(true))]),
                &current.generation,
                &mut sink,
            )
            .unwrap();
        current = service
            .get_editor_chapter_snapshot(&second_window, 0)
            .unwrap();
    }
    assert_eq!(current.chapter.paragraphs[0].translated, split_text);
    let history_before_conflict = service.history(&editor).unwrap();
    let manifest_before_conflict = fs::read(&editor.layout.manifest).unwrap();
    let error = service
        .apply_checked_chapter_save_from_generation(
            &editor,
            &overlap,
            &current.generation,
            &mut sink,
        )
        .unwrap_err();
    assert_eq!(error.code(), "edit_conflict");
    assert_eq!(service.history(&editor).unwrap(), history_before_conflict);
    assert_eq!(
        fs::read(&editor.layout.manifest).unwrap(),
        manifest_before_conflict
    );
    assert_eq!(
        service
            .get_editor_chapter_snapshot(&editor, 0)
            .unwrap()
            .chapter,
        current.chapter
    );

    let reopened = ApplicationService::open_project(&root).unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    let order = [DRAFT_TITLE, DRAFT_FIRST, DRAFT_SECOND, OTHER_WRITER];
    let positions = order.map(|value| preview.find(value).unwrap());
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    for (format, previous) in [("docx", original_word), ("epub", original_epub)] {
        let output = service
            .export_project_as(&reopened, format, &mut sink)
            .unwrap();
        let path = reopened.layout.export_dir.join(&output.relative_path);
        assert_ne!(fs::read(&path).unwrap(), previous);
        let book = document_engine::ingest_file(path).unwrap();
        let text = book
            .translation_units()
            .map(|p| {
                if format == "epub" {
                    document_engine::visible_epub_publication_with_roles(
                        &p.original_text,
                        &p.original_text,
                        &p.source.epub_strong_marker_ids,
                        &p.source.epub_em_marker_ids,
                        &p.source.epub_break_marker_ids,
                    )
                    .unwrap()
                    .0
                    .into_owned()
                } else {
                    p.original_text.clone()
                }
            })
            .collect::<Vec<_>>();
        let recovered = [DRAFT_FIRST, DRAFT_SECOND, OTHER_WRITER];
        assert!(
            text.windows(recovered.len())
                .any(|window| window == recovered),
            "{format} did not preserve the published paragraph order: {text:?}"
        );
    }
    let checks = service.verify_export_copies(&reopened).unwrap();
    assert_eq!(checks.len(), 2);
    assert!(checks
        .iter()
        .all(|check| check.state == ExportCopyState::Verified));
    assert_eq!(fs::read_to_string(source).unwrap(), SOURCE);
}
