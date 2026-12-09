//! Phase 16 — application orchestration layer tests.
//!
//! Everything here goes through `ApplicationService` (the same boundary the
//! CLI and the future desktop app use). No test orchestrates engine crates
//! directly and no test touches engine JSON files except where the test *is*
//! about persistence/crash behavior.

use literary_review_engine::{ReviewDimension, ReviewSeverity};
use project_engine::application::{
    silent_sink, AdvancedAnalysisSettings, ApplicationService, ArtifactState, DecisionAction,
    HumanPilotFinding, LiteraryReviewSettings, NextAction, PilotAuditIssueCode, PilotReviewOutcome,
    PilotReviewSubmission, PilotSampleReason, ProjectEvent, ProjectStatus, ReviewCharSpan,
    TranslationConfig, TranslationState,
};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Unique temp root per test invocation.
fn temp_root(tag: &str) -> std::path::PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("p16-{tag}-{nonce}"))
}

/// Write a synthetic 3-chapter manuscript (Markdown headings → chapters).
fn write_manuscript(path: &Path, chapters: usize, with_unicode: bool) {
    let mut content = String::new();
    for index in 1..=chapters {
        content.push_str(&format!("# Chapter {index}\n\n"));
        content.push_str(&format!(
            "Shirin walked into the garden of roses. The fountain murmured {}.\n\n",
            if with_unicode {
                "به باغ گل‌ها رفت — «سلام!» — دخترِ خندان پاسخ داد"
            } else {
                "She whispered a quiet greeting to the gardener."
            }
        ));
        content.push_str(&format!(
            "Farhad watched from the terrace, his hands trembling {}.\n\n",
            if with_unicode {
                "دست‌هایش می‌لرزید…"
            } else {
                "with quiet longing."
            }
        ));
        content.push_str("A nightingale sang from the cypress tree.\n\n");
    }
    std::fs::write(path, content).unwrap();
}

/// Build a fresh project and return the opened project plus its root.
fn fresh_project(tag: &str) -> (project_engine::application::Project, std::path::PathBuf) {
    let root = temp_root(tag);
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Test Book", None, &mut sink).unwrap();
    (project, root)
}

/// Import a manuscript into the project.
fn import_manuscript(project: &project_engine::application::Project, chapters: usize) {
    let service = ApplicationService;
    let source = project.layout.root.join(format!("input-{chapters}.md"));
    write_manuscript(&source, chapters, false);
    let mut sink = silent_sink();
    service.import_book(project, &source, &mut sink).unwrap();
}

fn run_analysis(project: &project_engine::application::Project) {
    let service = ApplicationService;
    let mut sink = silent_sink();
    service.analyze_book(project, &mut sink).unwrap();
}

fn run_advanced(project: &project_engine::application::Project) {
    let service = ApplicationService;
    let mut sink = silent_sink();
    let settings = AdvancedAnalysisSettings::default();
    service
        .run_advanced_analysis(project, &settings, &mut sink)
        .unwrap();
}

/// Approve every pending review item, returning the approved ids.
///
/// Phase 14 requires terminology approvals to carry an explicit preferred
/// translation (seeds never invent one), so those are supplied here.
fn approve_all_pending(project: &project_engine::application::Project) -> Vec<String> {
    use human_review_workflow::ReviewedTerminology;
    use project_engine::application::ReviewedValue;
    let service = ApplicationService;
    let pending = service
        .list_review_items(project, None, Some("pending"))
        .unwrap();
    let mut ids = Vec::new();
    for item in &pending {
        let mut sink = silent_sink();
        let (action, replacement) = if item.kind == "terminology" {
            // Phase 14: terminology approval must carry an explicit preferred
            // translation, and `Approve` re-validates the proposal value — so
            // supplying the translation is an `Edit` with the replacement.
            (
                DecisionAction::Edit,
                Some(ReviewedValue::Terminology(ReviewedTerminology {
                    source_term: item.subject.clone(),
                    preferred_translation: format!("{} (translated)", item.subject),
                    context: String::new(),
                })),
            )
        } else {
            (DecisionAction::Approve, None)
        };
        service
            .decide_review_item(
                project,
                &item.id,
                action,
                replacement,
                "tester",
                "approve",
                &mut sink,
            )
            .unwrap();
        ids.push(item.id.clone());
    }
    ids
}

/// Promote the approved items. Literary findings are review-only (they have
/// no canonical owner), so they are filtered out of the selection — matching
/// the Phase 15 rule that model findings never reach canon.
fn promote(project: &project_engine::application::Project, ids: &[String]) {
    let service = ApplicationService;
    let all = service.list_review_items(project, None, None).unwrap();
    let literary: std::collections::HashSet<String> = all
        .iter()
        .filter(|item| item.kind == "literary")
        .map(|item| item.id.clone())
        .collect();
    let promotable: Vec<String> = ids
        .iter()
        .filter(|id| !literary.contains(*id))
        .cloned()
        .collect();
    assert!(!promotable.is_empty(), "expected promotable approved items");
    let plan = service
        .preview_promotion(project, &promotable, &[])
        .unwrap();
    let mut sink = silent_sink();
    service
        .apply_promotion(project, &plan, "tester", "apply", &mut sink)
        .unwrap();
}

fn start_echo_translation(
    project: &project_engine::application::Project,
    max_chapters: Option<usize>,
) {
    let service = ApplicationService;
    let mut sink = silent_sink();
    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters,
        ..TranslationConfig::default()
    };
    service
        .start_translation(project, &config, &mut sink)
        .unwrap();
}

// ---------------------------------------------------------------------------
// Project lifecycle
// ---------------------------------------------------------------------------

#[test]
fn project_lifecycle_create_open_import_snapshot() {
    let service = ApplicationService;
    let (project, root) = fresh_project("lifecycle");
    let mut sink = silent_sink();

    // Empty project snapshot.
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Empty);
    assert_eq!(snap.next_action, NextAction::ImportBook);
    assert!(snap.source.is_none());
    assert_eq!(snap.review.pending, 0);

    // Directories exist.
    assert!(root.join("project.json").exists());
    assert!(root.join("source").is_dir());
    assert!(root.join("intelligence").is_dir());
    assert!(root.join("review").is_dir());
    assert!(root.join("canon").is_dir());
    assert!(root.join("translation").is_dir());
    assert!(root.join("history").is_dir());
    assert!(root.join("exports").is_dir());

    // Import.
    import_manuscript(&project, 3);
    let snap = service.snapshot(&project).unwrap();
    let source_summary = snap.source.as_ref().unwrap();
    assert_eq!(source_summary.chapters, 3);
    assert_eq!(source_summary.paragraphs, 9);
    assert_eq!(snap.status, ProjectStatus::Imported);
    assert_eq!(snap.next_action, NextAction::RunAnalysis);

    // Source was copied into the project (immutable copy).
    assert!(root.join("source").read_dir().unwrap().next().is_some());

    // Reopen from disk.
    let reopened = ApplicationService::open_project(&root).unwrap();
    let snap2 = service.snapshot(&reopened).unwrap();
    assert_eq!(snap2.project_id, snap.project_id);
    assert_eq!(snap2.source.as_ref().unwrap().chapters, 3);

    // create_project must refuse to silently overwrite an existing project.
    let err = ApplicationService::create_project(&root, "Clobber", None, &mut sink);
    assert!(err.is_err(), "overwriting an existing project must fail");

    // Opening a non-project must error.
    let bogus = temp_root("bogus");
    std::fs::create_dir_all(&bogus).unwrap();
    assert!(ApplicationService::open_project(&bogus).is_err());
}

// ---------------------------------------------------------------------------
// Full workflow — the Phase 16 exit test
// ---------------------------------------------------------------------------

#[test]
fn full_workflow_through_application_apis() {
    let service = ApplicationService;
    let (project, root) = fresh_project("full");
    let mut sink = silent_sink();
    import_manuscript(&project, 3);

    // ---- Deterministic analysis ----
    let record = service.analyze_book(&project, &mut sink).unwrap();
    assert!(record.character_seeds > 0);
    assert!(record.review_items_added > 0);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::NeedsReview);
    assert_eq!(snap.next_action, NextAction::ReviewIntelligence);
    assert!(snap.review.pending > 0);

    // ---- Advanced analysis (mock, offline) ----
    run_advanced(&project);
    let snap = service.snapshot(&project).unwrap();
    assert!(snap.advanced.is_some());
    let advanced = snap.advanced.as_ref().unwrap();
    assert_eq!(advanced.state, ArtifactState::Fresh);
    assert!(
        snap.review.literary > 0,
        "advanced findings enter the review queue"
    );

    // ---- Review: approve everything ----
    let approved = approve_all_pending(&project);
    assert!(!approved.is_empty());
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.review.pending, 0);
    assert_eq!(
        snap.review.total,
        snap.review.approved + snap.review.edited + snap.review.rejected + snap.review.deferred
    );

    // ---- Canon promotion ----
    promote(&project, &approved);
    let snap = service.snapshot(&project).unwrap();
    assert!(snap.canon.characters > 0);
    assert!(snap.canon.glossary_entries > 0);
    assert_eq!(snap.next_action, NextAction::StartTranslation);

    // ---- Translation (EchoProvider, offline) ----
    start_echo_translation(&project, None);
    let snap = service.snapshot(&project).unwrap();
    let translation = snap.translation.as_ref().unwrap();
    assert_eq!(translation.state, TranslationState::Completed);
    assert_eq!(translation.completed_chapters, 3);
    assert_eq!(translation.percent, 1.0);

    // ---- Read translated content ----
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(chapter.chapter_index, 0);
    assert!(!chapter.paragraphs.is_empty());
    assert!(!service.get_translated_text(&project, 0).unwrap().is_empty());

    // ---- Export ----
    let export = service.export_project(&project, &mut sink).unwrap();
    assert_eq!(export.format, "docx");
    assert!(root.join("exports").join(&export.relative_path).exists());

    // ---- Final snapshot ----
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Exported);
    assert_eq!(snap.next_action, NextAction::None);

    // ---- Reopen: everything still there ----
    let reopened = ApplicationService::open_project(&root).unwrap();
    let snap = service.snapshot(&reopened).unwrap();
    assert_eq!(snap.status, ProjectStatus::Exported);
    assert_eq!(snap.translation.as_ref().unwrap().completed_chapters, 3);
    assert!(snap.export.as_ref().unwrap().exists);

    // History tracks the workflow.
    let events = service.history(&reopened).unwrap();
    let names: Vec<&str> = events.iter().map(|event| event.event.as_str()).collect();
    for expected in [
        "project_created",
        "source_imported",
        "analysis_completed",
        "advanced_analysis_completed",
        "canon_promoted",
        "translation_completed",
        "export_completed",
    ] {
        assert!(
            names.contains(&expected),
            "history should contain {expected}; got {names:?}"
        );
    }

    // Source still verifies as fresh.
    assert_eq!(
        service.verify_source(&reopened).unwrap(),
        ArtifactState::Fresh
    );
}

#[test]
fn application_docx_export_reopens_mixed_script_text_without_loss() {
    let service = ApplicationService;
    let (project, root) = fresh_project("book-ir-docx-boundary");
    let source = project.layout.root.join("mixed.md");
    let paragraph =
        "Shirin گفت به https://OpenAI.com ایمیل test@example.com بزن؛ رفت\u{200c}وآمد ادامه داشت.";
    // Keep a second narrative paragraph so deterministic analysis produces a
    // promotable character item before the real review/translation/export path.
    std::fs::write(
        &source,
        format!(
            "# Chapter 1\n\n{paragraph}\n\nFarhad watched from the terrace. Farhad remembered the garden.\n"
        ),
    )
    .unwrap();

    let mut sink = silent_sink();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let export = service.export_project(&project, &mut sink).unwrap();
    let reopened =
        document_engine::load_docx_file(root.join("exports").join(&export.relative_path)).unwrap();
    assert!(reopened.text.contains(paragraph));
    assert!(reopened.text.contains("https://OpenAI.com"));
    assert!(reopened.text.contains("test@example.com"));
    assert!(reopened.text.contains("رفت\u{200c}وآمد"));
}

#[test]
fn application_word_subheading_edit_keeps_structure_in_preview_and_reimport() {
    use document_engine::{
        export_book_ir_persian_docx, BookBlock, BookIr, DocumentIngestor, HeadingBlock, InlineRun,
        ParagraphBlock, SceneBreakBlock,
    };

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("synthetic-layout.docx");
    let mut book = BookIr::new("source", "Garden");
    book.blocks = vec![
        BookBlock::ChapterHeading(HeadingBlock {
            id: "c1".into(),
            level: 1,
            runs: vec![InlineRun::persian("The First Chapter")],
        }),
        BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![InlineRun::persian("Mina walked through the garden.")],
        }),
        BookBlock::SceneBreak(SceneBreakBlock {
            id: "scene".into(),
            marker: Some("⁂".into()),
        }),
        BookBlock::ChapterHeading(HeadingBlock {
            id: "h2".into(),
            level: 2,
            runs: vec![InlineRun::persian("The Second Scene")],
        }),
        BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p2".into(),
            runs: vec![InlineRun::persian("Mina wrote to editor@example.org.")],
        }),
    ];
    export_book_ir_persian_docx(&source, &book).unwrap();

    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(dir.path().join("project"), "باغ روشن", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let heading = chapter
        .paragraphs
        .iter()
        .find(|p| p.source == "The Second Scene")
        .unwrap();
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &heading.paragraph_id,
            "صحنهٔ دوم",
            None,
            &mut sink,
        )
        .unwrap();
    let preview = service.render_book_preview_html(&project).unwrap();
    assert!(preview.contains(&format!("<h3 data-block-id=\"{}\"", heading.paragraph_id)));
    assert!(preview.contains("صحنهٔ دوم"));
    assert!(preview.contains("⁂"));
    let published = service.export_project(&project, &mut sink).unwrap();
    let reimported = DocumentIngestor::default()
        .ingest(project.layout.export_dir.join(published.relative_path))
        .unwrap();
    assert_eq!(reimported.chapters.len(), 1);
    let second = &reimported.chapters[0].scenes[1];
    assert_eq!(second.source.scene_break_marker.as_deref(), Some("⁂"));
    assert_eq!(second.paragraphs[0].original_text, "صحنهٔ دوم");
    assert_eq!(second.paragraphs[0].source.heading_level, Some(2));
    assert!(second.paragraphs[1]
        .original_text
        .contains("editor@example.org"));
}

#[test]
fn application_manual_edit_survives_docx_and_epub_round_trips() {
    const EDITED: &str = "شیرین به https://example.com می‌رود و برای editor@example.org می‌نویسد.";
    const ORIGINAL: &str = "Shirin watched from the garden. Shirin remembered the promise.";
    const UNTOUCHED: &str = "Farhad walked from the garden. Farhad remembered the scene.";

    let fixture_dir = tempfile::tempdir().unwrap();
    let source = fixture_dir.path().join("cycle14-edit-roundtrip.epub");
    std::fs::write(
        &source,
        include_bytes!("fixtures/cycle14-edit-roundtrip.epub"),
    )
    .unwrap();
    let root = fixture_dir.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Cycle 14 Edit", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = chapter
        .paragraphs
        .iter()
        .find(|p| p.source == ORIGINAL)
        .unwrap();
    let paragraph_id = paragraph.paragraph_id.clone();
    let previous = paragraph.translated.clone();
    service
        .apply_manual_translation_edit(&project, 0, &paragraph_id, EDITED, None, &mut sink)
        .unwrap();
    drop(project);

    let project = ApplicationService::open_project(&root).unwrap();
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = chapter
        .paragraphs
        .iter()
        .find(|p| p.paragraph_id == paragraph_id)
        .unwrap();
    assert_eq!(paragraph.source, ORIGINAL);
    assert_eq!(paragraph.translated, EDITED);
    assert_eq!(paragraph.revisions.len(), 1);
    assert_eq!(paragraph.revisions[0].previous, previous);

    let manifest_before = std::fs::read(root.join("project.json")).unwrap();
    let history_before = service.history(&project).unwrap().len();
    let html = service.render_book_preview_html(&project).unwrap();
    assert!(html.contains("<html lang=\"fa\" dir=\"rtl\">"));
    assert!(html.contains(&format!("data-block-id=\"{paragraph_id}\"")));
    assert!(html.contains("می‌رود"));
    assert!(html.contains("https://example.com"));
    assert!(html.contains("editor@example.org"));
    assert!(html.contains(UNTOUCHED));
    assert!(!html.contains(ORIGINAL));
    assert_eq!(
        std::fs::read(root.join("project.json")).unwrap(),
        manifest_before
    );
    assert_eq!(service.history(&project).unwrap().len(), history_before);
    assert!(!project.layout.export_dir.join("manuscript.html").exists());

    let docx = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let docx = document_engine::load_docx_file(project.layout.export_dir.join(docx.relative_path))
        .unwrap();
    assert!(docx.text.contains(EDITED), "DOCX omitted the manual edit");
    assert!(
        docx.text.contains(UNTOUCHED),
        "DOCX omitted the untouched paragraph"
    );
    assert!(
        !docx.text.contains(ORIGINAL),
        "DOCX kept the superseded text"
    );

    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let epub =
        document_engine::ingest_file(project.layout.export_dir.join(epub.relative_path)).unwrap();
    let paragraphs: Vec<_> = epub
        .translation_units()
        .map(|p| p.original_text.as_str())
        .collect();
    assert!(paragraphs.contains(&EDITED), "EPUB omitted the manual edit");
    assert!(
        paragraphs.contains(&UNTOUCHED),
        "EPUB omitted the untouched paragraph"
    );
    assert!(
        !paragraphs.contains(&ORIGINAL),
        "EPUB kept the superseded text"
    );
}

#[test]
fn application_keeps_reviewer_soft_breaks_in_preview_and_word_reimport() {
    const EDITED: &str = "می‌رود.\n\nگفت: «سلام»\thttps://example.com\nپایان.";
    let service = ApplicationService;
    let (project, root) = fresh_project("soft-break-roundtrip");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);
    let mut sink = silent_sink();

    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let target = &chapter.paragraphs[0];
    service
        .apply_manual_translation_edit(&project, 0, &target.paragraph_id, EDITED, None, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let saved = service.get_translated_chapter(&reopened, 0).unwrap();
    assert_eq!(saved.paragraphs[0].paragraph_id, target.paragraph_id);
    assert_eq!(saved.paragraphs[0].source, target.source);
    assert_eq!(saved.paragraphs[0].translated, EDITED);
    assert_eq!(
        saved.paragraphs[0].revisions.len(),
        target.revisions.len() + 1
    );
    assert_eq!(&saved.paragraphs[1..], &chapter.paragraphs[1..]);

    let html = service.render_book_preview_html(&reopened).unwrap();
    assert!(html.contains(&format!("data-block-id=\"{}\"", target.paragraph_id)));
    assert!(html.contains("می‌رود.\n\nگفت: «سلام»\t"));
    assert!(html.contains("https://example.com"));
    assert!(html.contains("\nپایان."));
    let docx = service
        .export_project_as(&reopened, "docx", &mut sink)
        .unwrap();
    let parsed =
        document_engine::ingest_file(reopened.layout.export_dir.join(docx.relative_path)).unwrap();
    let paragraphs: Vec<_> = parsed
        .translation_units()
        .map(|p| p.original_text.as_str())
        .collect();
    assert_eq!(paragraphs.iter().filter(|&&text| text == EDITED).count(), 1);
    assert_eq!(parsed.chapters.len(), 3);
}

#[test]
fn application_rejects_stale_manual_edit_without_writing() {
    use project_engine::application::{ApplicationError, CheckedManualEdit};

    let service = ApplicationService;
    let (project, root) = fresh_project("manual-edit-conflict");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let mut sink = silent_sink();
    let old = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = &old.paragraphs[0];
    let newer = "متنِ بازبین اول";
    service
        .apply_manual_translation_edit(&project, 0, &paragraph.paragraph_id, newer, None, &mut sink)
        .unwrap();
    let current = service.get_translated_chapter(&project, 0).unwrap();
    let history_count = service.history(&project).unwrap().len();

    let other_handle = ApplicationService::open_project(&root).unwrap();
    let rejected = service.apply_manual_translation_edit_checked(
        &other_handle,
        CheckedManualEdit {
            chapter_index: 0,
            paragraph_id: &paragraph.paragraph_id,
            expected_text: &paragraph.translated,
            expected_revision_count: paragraph.revisions.len(),
            new_text: "متنِ بازبین دوم",
            reviewer: None,
        },
        &mut sink,
    );
    let error = rejected.expect_err("an edit from a stale snapshot must be rejected");
    assert!(matches!(error, ApplicationError::EditConflict));
    assert_eq!(error.code(), "edit_conflict");
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        current
    );
    assert_eq!(service.history(&project).unwrap().len(), history_count);

    let accepted = service
        .apply_manual_translation_edit_checked(
            &other_handle,
            CheckedManualEdit {
                chapter_index: 0,
                paragraph_id: &paragraph.paragraph_id,
                expected_text: newer,
                expected_revision_count: current.paragraphs[0].revisions.len(),
                new_text: "متنِ نهایی",
                reviewer: Some("reviewer"),
            },
            &mut sink,
        )
        .unwrap();
    assert_eq!(accepted.previous, newer);
    assert_eq!(accepted.new, "متنِ نهایی");
    assert_eq!(service.history(&project).unwrap().len(), history_count + 1);

    // Another editor explicitly reverted to the same spelling the old editor
    // rendered. Matching text alone does not make that old snapshot current.
    service
        .apply_manual_translation_edit(&project, 0, &paragraph.paragraph_id, newer, None, &mut sink)
        .unwrap();
    let reverted = service.get_translated_chapter(&project, 0).unwrap();
    let history_count = service.history(&project).unwrap().len();
    assert_eq!(reverted.paragraphs[0].translated, newer);
    assert_eq!(reverted.paragraphs[0].revisions.len(), 3);
    let stale = service.apply_manual_translation_edit_checked(
        &other_handle,
        CheckedManualEdit {
            chapter_index: 0,
            paragraph_id: &paragraph.paragraph_id,
            expected_text: newer,
            expected_revision_count: current.paragraphs[0].revisions.len(),
            new_text: "ویرایشِ قدیمی",
            reviewer: None,
        },
        &mut sink,
    );
    assert!(matches!(stale, Err(ApplicationError::EditConflict)));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        reverted
    );
    assert_eq!(service.history(&project).unwrap().len(), history_count);
}

// ---------------------------------------------------------------------------
// Snapshot accuracy across stages
// ---------------------------------------------------------------------------

#[test]
fn snapshot_accuracy_across_stages() {
    let service = ApplicationService;
    let (project, _) = fresh_project("snapacc");

    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Empty);

    import_manuscript(&project, 3);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Imported);

    run_analysis(&project);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::NeedsReview);
    assert!(snap.review.pending >= snap.review.literary);

    run_advanced(&project);
    let snap = service.snapshot(&project).unwrap();
    assert!(snap.review.literary > 0);

    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::ReadyToTranslate);

    start_echo_translation(&project, Some(1));
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Paused);
    assert_eq!(snap.translation.as_ref().unwrap().completed_chapters, 1);

    // Resume to completion.
    let mut sink = silent_sink();
    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: None,
        ..TranslationConfig::default()
    };
    service
        .resume_translation(&project, &config, &mut sink)
        .unwrap();
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::ReadyToExport);

    service.export_project(&project, &mut sink).unwrap();
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Exported);
    assert_eq!(snap.next_action, NextAction::None);
}

// ---------------------------------------------------------------------------
// Review lifecycle integration (Phase 14 rules preserved)
// ---------------------------------------------------------------------------

#[test]
fn review_lifecycle_reject_defer_approve() {
    assert_review_lifecycle(false);
}

#[test]
fn review_lifecycle_reject_defer_approve_with_character_ids_first() {
    assert_review_lifecycle(true);
}

fn assert_review_lifecycle(characters_first: bool) {
    let service = ApplicationService;
    let (project, _) = fresh_project("review");
    import_manuscript(&project, 3);
    run_analysis(&project);

    let mut items = service.list_review_items(&project, None, None).unwrap();
    if characters_first {
        // This is a valid opaque-ID ordering, not a change to the review data.
        assert_eq!(
            items.iter().filter(|item| item.kind == "character").count(),
            2
        );
        items.sort_by_key(|item| item.kind != "character");
    }
    // Keep an explicit character and term in the approved subset. Opaque IDs
    // are not grouped by kind, so picking the first two may withhold every character.
    let character = items.iter().find(|item| item.kind == "character").unwrap();
    let term = items
        .iter()
        .find(|item| item.kind == "terminology")
        .unwrap();
    let mut lifecycle_items = items
        .iter()
        .filter(|item| item.id != character.id && item.id != term.id);
    let rejected_item = lifecycle_items.next().unwrap();
    let deferred_item = lifecycle_items.next().unwrap();
    let mut approved = Vec::new();
    for item in &items {
        let mut sink = silent_sink();
        match item.id.as_str() {
            id if id == rejected_item.id => {
                service
                    .decide_review_item(
                        &project,
                        &item.id,
                        DecisionAction::Reject,
                        None,
                        "tester",
                        "not needed",
                        &mut sink,
                    )
                    .unwrap();
            }
            id if id == deferred_item.id => {
                service
                    .decide_review_item(
                        &project,
                        &item.id,
                        DecisionAction::Defer,
                        None,
                        "tester",
                        "later",
                        &mut sink,
                    )
                    .unwrap();
            }
            _ => {
                // Phase 14: terminology approvals must carry an explicit
                // preferred translation (an `Edit`); approve everything else
                // as-is.
                let (action, replacement) = if item.kind == "terminology" {
                    use human_review_workflow::ReviewedTerminology;
                    use project_engine::application::ReviewedValue;
                    (
                        DecisionAction::Edit,
                        Some(ReviewedValue::Terminology(ReviewedTerminology {
                            source_term: item.subject.clone(),
                            preferred_translation: format!("{} (translated)", item.subject),
                            context: String::new(),
                        })),
                    )
                } else {
                    (DecisionAction::Approve, None)
                };
                service
                    .decide_review_item(
                        &project,
                        &item.id,
                        action,
                        replacement,
                        "tester",
                        "ok",
                        &mut sink,
                    )
                    .unwrap();
                approved.push(item.id.clone());
            }
        }
    }
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.review.pending, 0);
    assert_eq!(snap.review.rejected, 1);
    assert_eq!(snap.review.deferred, 1);
    assert_eq!(
        snap.review.total,
        snap.review.rejected + snap.review.deferred + snap.review.approved + snap.review.edited
    );

    // Promotion of the approved subset works; the deferred item stays out.
    let plan = service.preview_promotion(&project, &approved, &[]).unwrap();
    assert!(plan.promoted_item_ids.contains(&character.id));
    assert!(plan.promoted_item_ids.contains(&term.id));
    assert!(plan
        .promoted_item_ids
        .iter()
        .all(|id| approved.contains(id)));
    let mut sink = silent_sink();
    service
        .apply_promotion(&project, &plan, "tester", "apply", &mut sink)
        .unwrap();

    // Reopen the *rejected* item (Phase 14: Reopen is valid from Rejected,
    // while Deferred items are acted on directly).
    let mut sink = silent_sink();
    service
        .decide_review_item(
            &project,
            &rejected_item.id,
            DecisionAction::Reopen,
            None,
            "tester",
            "reopen",
            &mut sink,
        )
        .unwrap();
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.review.rejected, 0);
    assert_eq!(snap.review.pending, 1);

    // The deferred item can be approved directly (Deferred -> Approved);
    // terminology still needs an explicit preferred translation.
    let mut sink = silent_sink();
    let (action, replacement) = if deferred_item.kind == "terminology" {
        use human_review_workflow::ReviewedTerminology;
        use project_engine::application::ReviewedValue;
        (
            DecisionAction::Edit,
            Some(ReviewedValue::Terminology(ReviewedTerminology {
                source_term: deferred_item.subject.clone(),
                preferred_translation: format!("{} (translated)", deferred_item.subject),
                context: String::new(),
            })),
        )
    } else {
        (DecisionAction::Approve, None)
    };
    service
        .decide_review_item(
            &project,
            &deferred_item.id,
            action,
            replacement,
            "tester",
            "ok now",
            &mut sink,
        )
        .unwrap();
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.review.deferred, 0);

    // Canon is populated only from approved items.
    assert!(!service.list_characters(&project).unwrap().is_empty());
    assert!(!service.list_glossary_entries(&project).unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// Character Bible / Glossary APIs
// ---------------------------------------------------------------------------

#[test]
fn character_and_glossary_apis() {
    let service = ApplicationService;
    let (project, _) = fresh_project("canon");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);

    let characters = service.list_characters(&project).unwrap();
    assert!(!characters.is_empty());
    let fetched = service
        .get_character(&project, &characters[0].name)
        .unwrap();
    assert!(fetched.is_some());

    let glossary = service.list_glossary_entries(&project).unwrap();
    assert!(!glossary.is_empty());

    // Direct upsert is available for safe canonical edits.
    let profile = character_engine::CharacterProfile {
        name: "بهار".to_string(),
        voice_notes: "gentle, lyrical".to_string(),
        personality_notes: "warm".to_string(),
    };
    service.upsert_character(&project, profile, false).unwrap();
    assert!(service.get_character(&project, "بهار").unwrap().is_some());

    let entry = memory_engine::glossary::GlossaryEntry {
        source_term: "گل".to_string(),
        preferred_translation: "rose".to_string(),
        context: "poetry".to_string(),
    };
    service
        .upsert_glossary_entry(&project, entry, false)
        .unwrap();
    let fetched = service.get_glossary_entry(&project, "گل").unwrap();
    assert_eq!(fetched.unwrap().preferred_translation, "rose");
}

// ---------------------------------------------------------------------------
// Translation lifecycle: progress, pause, resume, manual edits
// ---------------------------------------------------------------------------

#[test]
fn translation_progress_pause_resume_and_manual_edit() {
    let service = ApplicationService;
    let (project, root) = fresh_project("translate");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);

    // Start with a 1-chapter bound → pauses with resumable state.
    start_echo_translation(&project, Some(1));
    let progress = service.get_progress(&project).unwrap();
    assert_eq!(progress.state, TranslationState::Paused);
    assert_eq!(progress.completed_chapters, 1);
    assert_eq!(progress.total_chapters, 3);
    assert!((progress.percent - 1.0 / 3.0).abs() < 0.001);
    assert!(progress.completed_paragraphs > 0);
    assert_eq!(progress.completed_paragraphs, progress.total_paragraphs / 3);
    assert!(!progress.run_id.is_empty());

    assert!(service.render_book_preview_html(&project).is_err());

    // Pause request while already paused is a no-op success.
    service.request_pause(&project).unwrap();

    // Resume → completes.
    let mut sink = silent_sink();
    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: None,
        ..TranslationConfig::default()
    };
    let progress = service
        .resume_translation(&project, &config, &mut sink)
        .unwrap();
    assert_eq!(progress.state, TranslationState::Completed);
    assert_eq!(progress.completed_chapters, 3);
    assert_eq!(progress.percent, 1.0);

    // Resuming rebuilds progress from checkpoints instead of double-counting
    // paragraphs that were already completed before the pause.
    assert_eq!(progress.completed_paragraphs, progress.total_paragraphs);

    // Manual edit with revision history.
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = &chapter.paragraphs[0];
    let original_text = paragraph.translated.clone();
    let mut sink = silent_sink();
    let revision = service
        .apply_manual_translation_edit(
            &project,
            0,
            &paragraph.paragraph_id,
            "ترجمهٔ بازبینی‌شده — ویرایش انسانی.",
            Some("editor"),
            &mut sink,
        )
        .unwrap();
    assert_eq!(revision.previous, original_text);
    assert_eq!(revision.new, "ترجمهٔ بازبینی‌شده — ویرایش انسانی.");
    assert_eq!(revision.origin, "manual");

    // Reload: edited text visible, original preserved in revision history.
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = chapter
        .paragraphs
        .iter()
        .find(|paragraph| paragraph.paragraph_id == revision.paragraph_id)
        .unwrap();
    assert_eq!(paragraph.translated, revision.new);
    assert_eq!(paragraph.origin, "manual");
    assert_eq!(paragraph.revisions.len(), 1);
    assert_eq!(paragraph.revisions[0].previous, original_text);
    assert!(paragraph.revisions[0].previous != revision.new);

    // Original source paragraph untouched.
    assert!(!paragraph.source.is_empty());

    // Reopen: everything survives.
    let reopened = ApplicationService::open_project(&root).unwrap();
    let chapter = service.get_translated_chapter(&reopened, 0).unwrap();
    let paragraph = chapter
        .paragraphs
        .iter()
        .find(|paragraph| paragraph.paragraph_id == revision.paragraph_id)
        .unwrap();
    assert_eq!(paragraph.translated, revision.new);
}

#[test]
fn bounded_resume_advances_past_reused_checkpoints() {
    let service = ApplicationService;
    let (project, _) = fresh_project("bounded-resume");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);

    start_echo_translation(&project, Some(1));
    let progress = service.get_progress(&project).unwrap();
    assert_eq!(progress.completed_chapters, 1);
    assert_eq!(progress.state, TranslationState::Paused);

    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: Some(1),
        ..TranslationConfig::default()
    };

    let mut sink = silent_sink();
    let progress = service
        .resume_translation(&project, &config, &mut sink)
        .unwrap();
    assert_eq!(progress.completed_chapters, 2);
    assert_eq!(progress.state, TranslationState::Paused);
    assert_eq!(
        progress.completed_paragraphs,
        progress.total_paragraphs * 2 / 3
    );

    let progress = service
        .resume_translation(&project, &config, &mut sink)
        .unwrap();
    assert_eq!(progress.completed_chapters, 3);
    assert_eq!(progress.state, TranslationState::Completed);
    assert_eq!(progress.completed_paragraphs, progress.total_paragraphs);
}

#[test]
fn legacy_checkpoint_without_plan_fingerprint_is_regenerated() {
    let service = ApplicationService;
    let (project, _) = fresh_project("legacy-plan");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);

    start_echo_translation(&project, Some(1));

    let legacy_plan = project
        .layout
        .chapters_dir
        .join("001-Chapter_1.plan-fingerprint");
    assert!(legacy_plan.is_file());
    std::fs::remove_file(&legacy_plan).unwrap();

    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: Some(1),
        ..TranslationConfig::default()
    };
    let mut sink = silent_sink();
    let progress = service
        .resume_translation(&project, &config, &mut sink)
        .unwrap();

    // The missing plan identity makes chapter 1 non-reusable. The one-chapter
    // budget must regenerate it rather than silently accepting the legacy
    // checkpoint and advancing to chapter 2.
    assert_eq!(progress.completed_chapters, 1);
    assert!(legacy_plan.is_file());
    let regenerated = service.get_translated_chapter(&project, 0).unwrap();
    assert!(!regenerated.translation_plan_fingerprint.is_empty());
    assert_eq!(
        regenerated.translation_plan_fingerprint,
        progress.translation_plan_fingerprint
    );
}

#[test]
fn bounded_resume_repairs_one_hole_and_counts_later_valid_checkpoints() {
    let service = ApplicationService;
    let (project, _) = fresh_project("resume-hole");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let missing_plan = project
        .layout
        .chapters_dir
        .join("002-Chapter_2.plan-fingerprint");
    assert!(missing_plan.is_file());
    std::fs::remove_file(&missing_plan).unwrap();

    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: Some(1),
        ..TranslationConfig::default()
    };
    let mut sink = silent_sink();
    let progress = service
        .resume_translation(&project, &config, &mut sink)
        .unwrap();

    // Chapter 2 consumes the one-new-translation budget. Chapter 3 was already
    // valid and must still be rediscovered/countable after that repair.
    assert_eq!(progress.state, TranslationState::Completed);
    assert_eq!(progress.completed_chapters, 3);
    assert_eq!(progress.completed_paragraphs, progress.total_paragraphs);
    assert!(missing_plan.is_file());
    assert!(service.export_project(&project, &mut sink).is_ok());
}

#[test]
fn changed_translation_plan_invalidates_stale_checkpoints() {
    let service = ApplicationService;
    let (project, _) = fresh_project("plan-change");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);

    start_echo_translation(&project, Some(1));
    let first = service.get_translated_chapter(&project, 0).unwrap();
    assert!(!first.translation_plan_fingerprint.is_empty());
    let first_plan = first.translation_plan_fingerprint.clone();

    let mut sink = silent_sink();
    let changed = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa-IR".to_string(),
        max_chapters: Some(1),
        ..TranslationConfig::default()
    };
    let progress = service
        .resume_translation(&project, &changed, &mut sink)
        .unwrap();

    // A changed semantic translation plan must not count the old chapter as a
    // reusable checkpoint and then advance to the next one in the same bounded run.
    assert_eq!(progress.completed_chapters, 1);
    assert_eq!(progress.target_language, "fa-IR");
    assert!(!progress.translation_plan_fingerprint.is_empty());
    assert_ne!(progress.translation_plan_fingerprint, first_plan);
    assert!(progress
        .warnings
        .iter()
        .any(|warning| warning.contains("translation plan changed")));

    // Old-plan artifacts for later chapters may still exist on disk, but a
    // partial current-plan run must never export a mixed book.
    assert!(service.export_project(&project, &mut sink).is_err());

    let regenerated = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(
        regenerated.translation_plan_fingerprint,
        progress.translation_plan_fingerprint
    );
    assert_ne!(regenerated.translation_plan_fingerprint, first_plan);
}

#[test]
fn export_rejects_mixed_plan_artifact_even_after_completed_progress() {
    let service = ApplicationService;
    let (project, _) = fresh_project("mixed-export");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let path = project
        .layout
        .chapters_dir
        .join("002-Chapter_2.chapter.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["translation_plan_fingerprint"] = serde_json::Value::String("stale-plan".to_string());
    std::fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();

    let mut sink = silent_sink();
    assert!(service.export_project(&project, &mut sink).is_err());
}

#[test]
fn phase27_pilot_readiness_repeated_resume_reaches_exact_completion_and_export() {
    let service = ApplicationService;
    let (project, root) = fresh_project("phase27-pilot");
    import_manuscript(&project, 12);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);

    start_echo_translation(&project, Some(2));
    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: Some(2),
        ..TranslationConfig::default()
    };
    let mut sink = silent_sink();

    for expected in [4usize, 6, 8, 10, 12] {
        let progress = service
            .resume_translation(&project, &config, &mut sink)
            .unwrap();
        assert_eq!(progress.completed_chapters, expected);
        assert_eq!(progress.completed_paragraphs, expected * 3);
        assert!(progress.completed_paragraphs <= progress.total_paragraphs);
    }

    let progress = service.get_progress(&project).unwrap();
    assert_eq!(progress.state, TranslationState::Completed);
    assert_eq!(progress.completed_chapters, progress.total_chapters);
    assert_eq!(progress.completed_paragraphs, progress.total_paragraphs);
    assert_eq!(progress.percent, 1.0);

    let export = service.export_project(&project, &mut sink).unwrap();
    assert_eq!(export.format, "docx");
    assert!(root.join("exports").join(&export.relative_path).is_file());

    let reopened = ApplicationService::open_project(&root).unwrap();
    let reopened_progress = service.get_progress(&reopened).unwrap();
    assert_eq!(reopened_progress.completed_chapters, 12);
    assert_eq!(
        reopened_progress.completed_paragraphs,
        reopened_progress.total_paragraphs
    );
}

#[test]
fn phase28_pilot_audit_is_text_free_position_aware_and_locally_reviewable() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase28-audit");
    import_manuscript(&project, 5);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let review = service
        .review_translation(&project, &LiteraryReviewSettings::default())
        .unwrap();
    assert_eq!(review.reviewed_chapters, 5);

    let audit = service.pilot_audit(&project, None).unwrap();
    assert_eq!(audit.total_chapters, 5);
    assert_eq!(audit.translated_chapters, 5);
    assert_eq!(
        audit.completed_source_paragraphs,
        audit.total_source_paragraphs
    );
    assert!(audit.translation_complete);
    assert!(audit.mechanically_export_ready);
    assert_eq!(audit.literary_review_coverage_chapters, 5);
    assert!(!audit.review_targets.is_empty());

    let reasons = audit
        .review_targets
        .iter()
        .flat_map(|target| target.reasons.iter())
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    assert!(reasons.contains(&PilotSampleReason::EarlyBook));
    assert!(reasons.contains(&PilotSampleReason::MiddleBook));
    assert!(reasons.contains(&PilotSampleReason::LateBook));
    assert!(reasons.contains(&PilotSampleReason::LongChapter));

    // Privacy contract: serialized audit metadata contains identifiers and
    // workflow state, never manuscript or translated prose.
    let json = serde_json::to_string(&audit).unwrap();
    assert!(!json.contains("Shirin walked into the garden of roses"));
    assert!(!json.contains("Farhad watched from the terrace"));
    assert!(!json.contains("A nightingale sang from the cypress tree"));

    let no_targets = service.pilot_audit(&project, Some(0)).unwrap();
    assert!(no_targets.review_targets.is_empty());
}

#[test]
fn phase28_pilot_audit_surfaces_manual_edit_and_stale_review_without_blocking_export() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase28-edit");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);
    service
        .review_translation(&project, &LiteraryReviewSettings::default())
        .unwrap();

    let chapter = service.get_translated_chapter(&project, 1).unwrap();
    let paragraph_id = chapter.paragraphs[0].paragraph_id.clone();
    let mut sink = silent_sink();
    service
        .apply_manual_translation_edit(
            &project,
            1,
            &paragraph_id,
            "ترجمهٔ ویرایش‌شدهٔ انسانی.",
            Some("pilot-reviewer"),
            &mut sink,
        )
        .unwrap();

    let audit = service.pilot_audit(&project, None).unwrap();
    assert!(audit.translation_complete);
    assert!(audit.mechanically_export_ready);
    assert!(!audit.human_review_clear);
    assert_eq!(audit.manual_revision_chapters, 1);
    assert_eq!(audit.literary_review_stale_chapters, 1);
    assert!(audit.issues.iter().any(|issue| {
        issue.code == PilotAuditIssueCode::ManualRevisionPresent
            && issue.chapter_index == Some(1)
            && !issue.blocking
    }));
    assert!(audit.issues.iter().any(|issue| {
        issue.code == PilotAuditIssueCode::LiteraryReviewStale
            && issue.chapter_index == Some(1)
            && !issue.blocking
    }));
    let target = audit
        .review_targets
        .iter()
        .find(|target| target.chapter_index == 1)
        .unwrap();
    assert_eq!(target.paragraph_id.as_deref(), Some(paragraph_id.as_str()));
    assert!(target.reasons.contains(&PilotSampleReason::ManualRevision));
    assert!(target
        .reasons
        .contains(&PilotSampleReason::LiteraryReviewStale));
}

#[test]
fn phase28_partial_run_never_samples_untranslated_chapters() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase28-partial");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, Some(1));

    let audit = service.pilot_audit(&project, None).unwrap();
    assert!(!audit.translation_complete);
    assert!(!audit.mechanically_export_ready);
    assert_eq!(audit.translated_chapters, 1);
    assert!(!audit.review_targets.is_empty());
    assert!(audit
        .review_targets
        .iter()
        .all(|target| target.chapter_index == 0));
}

#[test]
fn phase28_pilot_audit_detects_mixed_plan_artifacts_fail_closed() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase28-mixed");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let path = project
        .layout
        .chapters_dir
        .join("002-Chapter_2.chapter.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["translation_plan_fingerprint"] =
        serde_json::Value::String("not-the-current-plan".to_string());
    std::fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();

    let audit = service.pilot_audit(&project, None).unwrap();
    assert!(audit.translation_complete);
    assert!(!audit.mechanically_export_ready);
    assert!(!audit.human_review_clear);
    assert!(audit.issues.iter().any(|issue| {
        issue.code == PilotAuditIssueCode::ChapterPlanMismatch
            && issue.chapter_index == Some(1)
            && issue.blocking
    }));
}

#[test]
fn phase29_clear_records_complete_current_sample_without_copying_book_text() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase29-clear");
    import_manuscript(&project, 5);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let initial = service.pilot_review_summary(&project, None).unwrap();
    assert!(!initial.targets.is_empty());
    assert!(!initial.sample_review_complete);

    let mut sink = silent_sink();
    for target in &initial.targets {
        service
            .record_pilot_review(
                &project,
                None,
                &target.target_id,
                PilotReviewSubmission {
                    reviewer: "human-editor".into(),
                    outcome: PilotReviewOutcome::Clear,
                    findings: Vec::new(),
                    note: String::new(),
                },
                &mut sink,
            )
            .unwrap();
    }

    let summary = service.pilot_review_summary(&project, None).unwrap();
    assert_eq!(summary.reviewed_current, summary.targets.len());
    assert_eq!(summary.resolved_current, summary.targets.len());
    assert_eq!(summary.needs_revision_current, 0);
    assert_eq!(summary.missing_current, 0);
    assert!(summary.sample_review_complete);

    let ledger = std::fs::read_to_string(&project.layout.pilot_review_file).unwrap();
    assert!(!ledger.contains("Shirin walked into the garden of roses"));
    assert!(!ledger.contains("Farhad watched from the terrace"));
    assert!(!ledger.contains("A nightingale sang from the cypress tree"));
    assert!(sink
        .events
        .iter()
        .any(|event| { matches!(event, ProjectEvent::PilotReviewRecorded { .. }) }));
}

#[test]
fn explicit_target_split_keeps_provenance_exports_two_paragraphs_and_can_rejoin() {
    use project_engine::application::{
        ApplicationError, CheckedChapterParagraph, CheckedChapterRevision,
    };

    let service = ApplicationService;
    let (project, root) = fresh_project("target-publication-split");
    import_manuscript(&project, 1);
    run_analysis(&project);
    start_echo_translation(&project, None);
    let mut sink = silent_sink();
    let before = service.get_translated_chapter(&project, 0).unwrap();
    let id = before.paragraphs[0].paragraph_id.clone();
    const A: &str = "می‌رود به https://example.com.";
    const B: &str = "شیرین می‌رسد.";
    let text = format!("{A}\n\n{B}");
    service
        .apply_manual_translation_edit(&project, 0, &id, &text, None, &mut sink)
        .unwrap();
    let baseline = service.get_translated_chapter(&project, 0).unwrap();
    let project_id = service.snapshot(&project).unwrap().project_id;
    let request = |chapter: &project_engine::application::TranslatedChapter,
                   index: usize,
                   layout,
                   new: &str| {
        let p = &chapter.paragraphs[index];
        CheckedChapterRevision {
            project_id: project_id.clone(),
            chapter_index: 0,
            chapter_id: chapter.chapter_id.clone(),
            source_fingerprint: chapter.source_fingerprint.clone(),
            context_fingerprint: chapter.context_fingerprint.clone(),
            translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
            reviewer: Some("synthetic-editor".into()),
            edits: vec![CheckedChapterParagraph {
                paragraph_id: p.paragraph_id.clone(),
                expected_text: p.translated.clone(),
                expected_revision_count: p.revisions.len(),
                new_text: new.into(),
                publication_split: layout,
            }],
        }
    };
    let part_id = format!("{id}:publication-part-2");
    let single = service.render_book_preview_html(&project).unwrap();
    assert!(!single.contains(&part_id));
    let pilot = service.pilot_review_summary(&project, None).unwrap();
    let target = pilot.targets.first().unwrap().target_id.clone();
    service
        .record_pilot_review(
            &project,
            None,
            &target,
            PilotReviewSubmission {
                reviewer: "fixture-human".into(),
                outcome: PilotReviewOutcome::Clear,
                findings: vec![],
                note: String::new(),
            },
            &mut sink,
        )
        .unwrap();

    let mut mixed = request(&baseline, 0, Some(true), &text);
    mixed
        .edits
        .extend(request(&baseline, 1, Some(true), "بدون خط خالی").edits);
    let history = service.history(&project).unwrap().len();
    assert!(service
        .apply_checked_chapter_revision(&project, &mixed, &mut sink)
        .is_err());
    assert_eq!(service.history(&project).unwrap().len(), history);
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        baseline
    );

    let split = request(&baseline, 0, Some(true), &text);
    service
        .apply_checked_chapter_revision(&project, &split, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let saved = service.get_translated_chapter(&reopened, 0).unwrap();
    assert_eq!(saved.paragraphs.len(), baseline.paragraphs.len());
    assert_eq!(saved.paragraphs[0].source, before.paragraphs[0].source);
    assert_eq!(saved.paragraphs[0].paragraph_id, id);
    assert_eq!(saved.paragraphs[0].translated, text);
    assert_eq!(&saved.paragraphs[1..], &baseline.paragraphs[1..]);
    assert!(saved.paragraphs[0].publication_split && saved.quality_stale);
    assert!(matches!(
        service.apply_checked_chapter_revision(&reopened, &split, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    let html = service.render_book_preview_html(&reopened).unwrap();
    assert!(html.contains(&format!("data-block-id=\"{part_id}\"")));
    assert_eq!(
        html.matches("p data-block-id").count(),
        single.matches("p data-block-id").count() + 1
    );
    let word = service
        .export_project_as(&reopened, "docx", &mut sink)
        .unwrap();
    let word =
        document_engine::ingest_file(reopened.layout.export_dir.join(word.relative_path)).unwrap();
    assert!(word
        .translation_units()
        .map(|p| p.original_text.as_str())
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| pair == [A, B]));
    assert!(service
        .apply_manual_translation_edit(
            &reopened,
            0,
            &id,
            "نباید ساختار بی‌اجازه تغییر کند.",
            None,
            &mut sink
        )
        .is_err());
    assert_eq!(service.get_translated_chapter(&reopened, 0).unwrap(), saved);

    service
        .apply_checked_chapter_revision(
            &reopened,
            &request(&saved, 0, Some(false), &text),
            &mut sink,
        )
        .unwrap();
    assert!(!service
        .render_book_preview_html(&reopened)
        .unwrap()
        .contains(&part_id));
    assert_eq!(
        &service
            .get_translated_chapter(&reopened, 0)
            .unwrap()
            .paragraphs[0]
            .translated,
        &text
    );
    let refreshed = service.pilot_review_summary(&reopened, None).unwrap();
    let item = refreshed
        .targets
        .iter()
        .find(|item| item.target_id == target)
        .unwrap();
    assert!(item.current_record.is_none());
    assert_eq!(item.stale_record_count, 1);
}

#[test]
fn explicit_target_split_does_not_change_source_aware_epub_structure() {
    use project_engine::application::{CheckedChapterParagraph, CheckedChapterRevision};
    let scope = tempfile::tempdir().unwrap();
    let source = scope.path().join("split-unavailable.epub");
    std::fs::write(
        &source,
        include_bytes!("fixtures/cycle14-edit-roundtrip.epub"),
    )
    .unwrap();
    let root = scope.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "EPUB guard", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let p = &chapter.paragraphs[0];
    let history = service.history(&project).unwrap().len();
    let blocked = service
        .apply_checked_chapter_revision(
            &project,
            &CheckedChapterRevision {
                project_id: service.snapshot(&project).unwrap().project_id,
                chapter_index: 0,
                chapter_id: chapter.chapter_id.clone(),
                source_fingerprint: chapter.source_fingerprint.clone(),
                context_fingerprint: chapter.context_fingerprint.clone(),
                translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
                reviewer: None,
                edits: vec![CheckedChapterParagraph {
                    paragraph_id: p.paragraph_id.clone(),
                    expected_text: p.translated.clone(),
                    expected_revision_count: p.revisions.len(),
                    new_text: "بخش اول.\n\nبخش دوم.".into(),
                    publication_split: Some(true),
                }],
            },
            &mut sink,
        )
        .unwrap_err();
    assert!(blocked.to_string().contains("source-mapped prose"));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        chapter
    );
    assert_eq!(service.history(&project).unwrap().len(), history);
}

#[test]
fn phase29_manual_edit_makes_previous_human_record_stale_without_erasing_history() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase29-stale");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let initial = service.pilot_review_summary(&project, None).unwrap();
    let target = initial.targets.first().unwrap().clone();
    let paragraph_id = target.target.paragraph_id.clone().unwrap();

    let mut sink = silent_sink();
    service
        .record_pilot_review(
            &project,
            None,
            &target.target_id,
            PilotReviewSubmission {
                reviewer: "human-editor".into(),
                outcome: PilotReviewOutcome::Clear,
                findings: Vec::new(),
                note: String::new(),
            },
            &mut sink,
        )
        .unwrap();

    service
        .apply_manual_translation_edit(
            &project,
            target.target.chapter_index,
            &paragraph_id,
            "ترجمهٔ تازه پس از مرور انسانی.",
            Some("human-editor"),
            &mut sink,
        )
        .unwrap();

    let after = service.pilot_review_summary(&project, None).unwrap();
    let refreshed = after
        .targets
        .iter()
        .find(|candidate| candidate.target_id == target.target_id)
        .unwrap();
    assert!(refreshed.current_record.is_none());
    assert_eq!(refreshed.stale_record_count, 1);
    assert!(after.stale_records >= 1);
    assert!(!after.sample_review_complete);

    let ledger = std::fs::read_to_string(&project.layout.pilot_review_file).unwrap();
    assert!(ledger.contains(&target.target_id));
}

#[test]
fn phase29_span_validation_and_human_acceptance_are_fail_closed() {
    let service = ApplicationService;
    let (project, _) = fresh_project("phase29-spans");
    import_manuscript(&project, 1);
    run_analysis(&project);
    // Canon promotion is optional translation context, not a prerequisite for
    // Phase-29 span/outcome validation. A one-chapter fixture may legitimately
    // produce only literary review items, which are intentionally non-promotable.
    start_echo_translation(&project, None);

    let summary = service.pilot_review_summary(&project, None).unwrap();
    assert_eq!(summary.targets.len(), 1);
    let target = &summary.targets[0];
    let mut sink = silent_sink();

    let invalid = service.record_pilot_review(
        &project,
        None,
        &target.target_id,
        PilotReviewSubmission {
            reviewer: "human-editor".into(),
            outcome: PilotReviewOutcome::NeedsRevision,
            findings: vec![HumanPilotFinding {
                dimension: ReviewDimension::PersianNaturalness,
                severity: ReviewSeverity::Warning,
                source_span: Some(ReviewCharSpan {
                    start_char: 0,
                    end_char: usize::MAX,
                }),
                target_span: None,
                note: "span should be rejected".into(),
            }],
            note: String::new(),
        },
        &mut sink,
    );
    assert!(invalid.is_err());

    service
        .record_pilot_review(
            &project,
            None,
            &target.target_id,
            PilotReviewSubmission {
                reviewer: "human-editor".into(),
                outcome: PilotReviewOutcome::NeedsRevision,
                findings: vec![HumanPilotFinding {
                    dimension: ReviewDimension::PersianNaturalness,
                    severity: ReviewSeverity::Warning,
                    source_span: Some(ReviewCharSpan {
                        start_char: 0,
                        end_char: 1,
                    }),
                    target_span: Some(ReviewCharSpan {
                        start_char: 0,
                        end_char: 1,
                    }),
                    note: "wording needs revision".into(),
                }],
                note: "revise before sign-off".into(),
            },
            &mut sink,
        )
        .unwrap();

    let needs_revision = service.pilot_review_summary(&project, None).unwrap();
    assert_eq!(needs_revision.needs_revision_current, 1);
    assert!(!needs_revision.sample_review_complete);

    service
        .record_pilot_review(
            &project,
            None,
            &target.target_id,
            PilotReviewSubmission {
                reviewer: "human-editor".into(),
                outcome: PilotReviewOutcome::AcceptedAsIs,
                findings: vec![HumanPilotFinding {
                    dimension: ReviewDimension::PersianNaturalness,
                    severity: ReviewSeverity::Advisory,
                    source_span: None,
                    target_span: None,
                    note: "deliberate literary choice".into(),
                }],
                note: "accepted after contextual review".into(),
            },
            &mut sink,
        )
        .unwrap();

    let accepted = service.pilot_review_summary(&project, None).unwrap();
    assert_eq!(accepted.resolved_current, 1);
    assert_eq!(accepted.needs_revision_current, 0);
    assert!(accepted.sample_review_complete);

    let unknown = service.record_pilot_review(
        &project,
        None,
        "pilot-target-not-current",
        PilotReviewSubmission {
            reviewer: "human-editor".into(),
            outcome: PilotReviewOutcome::Clear,
            findings: Vec::new(),
            note: String::new(),
        },
        &mut sink,
    );
    assert!(unknown.is_err());
}

#[test]
fn translation_requires_analysis_before_start() {
    let service = ApplicationService;
    let (project, _) = fresh_project("gating");
    import_manuscript(&project, 3);

    // No analysis yet → cannot translate (deterministic intelligence is
    // required for chapter context).
    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: None,
        ..TranslationConfig::default()
    };
    let mut sink = silent_sink();
    assert!(service
        .start_translation(&project, &config, &mut sink)
        .is_err());

    // After analysis, translation may start even before canon promotion
    // (canon is optional context; analysis is the hard gate).
    run_analysis(&project);
    let progress = service
        .start_translation(&project, &config, &mut sink)
        .unwrap();
    assert_eq!(progress.state, TranslationState::Completed);
}

// ---------------------------------------------------------------------------
// Staleness: source mismatch and canon revision
// ---------------------------------------------------------------------------

#[test]
fn source_mismatch_is_detected() {
    let service = ApplicationService;
    let (project, root) = fresh_project("sourcestale");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    // Tamper with the project's immutable source copy (size change).
    let stored = root
        .join("source")
        .read_dir()
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut bytes = std::fs::read(&stored).unwrap();
    bytes.push(b'x');
    std::fs::write(&stored, bytes).unwrap();

    // Snapshot surfaces the warning + Error status with ReimportSource action.
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::Error);
    assert_eq!(snap.next_action, NextAction::ReimportSource);
    assert!(!snap.warnings.is_empty());
    assert_eq!(
        service.verify_source(&project).unwrap(),
        ArtifactState::Stale
    );

    // Restore size → fresh again.
    let mut bytes = std::fs::read(&stored).unwrap();
    bytes.pop();
    std::fs::write(&stored, bytes).unwrap();
    assert_eq!(
        service.verify_source(&project).unwrap(),
        ArtifactState::Fresh
    );
}

#[test]
fn canon_revision_surfaces_context_staleness() {
    let service = ApplicationService;
    let (project, _) = fresh_project("canonstale");
    import_manuscript(&project, 3);
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    // Canon unchanged → context fresh.
    let snap = service.snapshot(&project).unwrap();
    assert!(!snap.translation.as_ref().unwrap().context_stale);

    // Promote additional canon AFTER the run started → context stale.
    let profile = character_engine::CharacterProfile {
        name: "Newcomer".to_string(),
        voice_notes: "".to_string(),
        personality_notes: "".to_string(),
    };
    service.upsert_character(&project, profile, false).unwrap();
    let snap = service.snapshot(&project).unwrap();
    assert!(snap.translation.as_ref().unwrap().context_stale);
}

// ---------------------------------------------------------------------------
// Locking
// ---------------------------------------------------------------------------

#[test]
fn project_locking_blocks_second_writer() {
    let (project, _) = fresh_project("lock");
    import_manuscript(&project, 3);
    run_analysis(&project);

    let layout = project.layout.clone();
    let guard =
        project_engine::application::project::ProjectLock::acquire(&layout, "writer-a").unwrap();

    // Second writer must be blocked.
    let err = project_engine::application::project::ProjectLock::acquire(&layout, "writer-b");
    match err {
        Err(project_engine::application::ApplicationError::ProjectLocked) => {}
        Err(other) => panic!("expected ProjectLocked, got {other}"),
        Ok(_) => panic!("second writer unexpectedly acquired the lock"),
    }

    drop(guard);

    // After release, a new writer succeeds.
    let _guard2 =
        project_engine::application::project::ProjectLock::acquire(&layout, "writer-c").unwrap();
}

// ---------------------------------------------------------------------------
// Crash recovery: corrupt manifest and stale lock
// ---------------------------------------------------------------------------

#[test]
fn corrupt_manifest_is_detected_not_silently_accepted() {
    let (project, root) = fresh_project("corrupt");
    import_manuscript(&project, 3);

    // Simulate a torn/corrupt manifest write.
    std::fs::write(root.join("project.json"), b"{ not valid json !!").unwrap();

    let err = ApplicationService::open_project(&root);
    assert!(
        err.is_err(),
        "corrupt manifest must produce an error, not silent state"
    );

    // Opening must not panic and must produce a typed error payload.
    let payload = ApplicationService::error_payload(&err.unwrap_err());
    assert!(!payload.code.is_empty());
    assert_ne!(
        payload.recovery_hint,
        project_engine::application::RecoveryHint::None
    );
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[test]
fn events_are_emitted_through_the_application_boundary() {
    let service = ApplicationService;
    let (project, _) = fresh_project("events");
    let mut sink = silent_sink();
    let source = project.layout.root.join("events.md");
    write_manuscript(&source, 3, false);
    service.import_book(&project, &source, &mut sink).unwrap();
    service.analyze_book(&project, &mut sink).unwrap();

    let event_names: Vec<&str> = sink
        .events
        .iter()
        .map(|event: &ProjectEvent| match event {
            ProjectEvent::ImportCompleted { .. } => "import",
            ProjectEvent::AnalysisStarted { .. } => "analysis_started",
            ProjectEvent::AnalysisCompleted { .. } => "analysis_completed",
            _ => "other",
        })
        .collect();
    assert!(event_names.contains(&"import"));
    assert!(event_names.contains(&"analysis_started"));
    assert!(event_names.contains(&"analysis_completed"));
}

// ---------------------------------------------------------------------------
// Capabilities & provider configuration
// ---------------------------------------------------------------------------

#[test]
fn capabilities_and_provider_configuration() {
    let capabilities = ApplicationService::capabilities();
    assert!(capabilities.import_formats.contains(&"md".to_string()));
    assert!(capabilities.export_formats.contains(&"docx".to_string()));
    assert!(capabilities.advanced_analysis_available);
    assert!(capabilities.pause_supported);
    assert!(capabilities.manual_edit_supported);

    // echo/mock need no credentials; openai without key must fail cleanly.
    assert!(ApplicationService::test_provider_configuration("echo", "mock").is_ok());
    if std::env::var_os("OPENAI_API_KEY").is_none() {
        assert!(ApplicationService::test_provider_configuration("openai", "mock").is_err());
        assert!(ApplicationService::test_provider_configuration("echo", "openai").is_err());
    }
    assert!(ApplicationService::test_provider_configuration("bogus", "mock").is_err());
}

// ---------------------------------------------------------------------------
// Advanced analysis integration: cache reuse
// ---------------------------------------------------------------------------

#[test]
fn advanced_analysis_cache_reuses_completed_units() {
    let service = ApplicationService;
    let (project, _) = fresh_project("advcache");
    import_manuscript(&project, 3);
    run_advanced(&project);

    // Second run reuses the cache (mock provider is deterministic, so all
    // units are cached and zero new provider calls happen).
    let settings = AdvancedAnalysisSettings::default();
    let mut sink = silent_sink();
    service
        .run_advanced_analysis(&project, &settings, &mut sink)
        .unwrap();
    let snap = service.snapshot(&project).unwrap();
    let advanced = snap.advanced.as_ref().unwrap();
    assert!(
        advanced.detail.contains("cached"),
        "advanced detail should mention cache: {}",
        advanced.detail
    );
}

// ---------------------------------------------------------------------------
// JSON serialization of UI-facing models
// ---------------------------------------------------------------------------

#[test]
fn ui_facing_models_roundtrip_through_json() {
    let service = ApplicationService;
    let (project, _) = fresh_project("json");
    import_manuscript(&project, 3);
    run_analysis(&project);
    run_advanced(&project);

    let snap = service.snapshot(&project).unwrap();
    let json = serde_json::to_string(&snap).unwrap();
    let back: project_engine::application::models::ProjectSnapshot =
        serde_json::from_str(&json).unwrap();
    assert_eq!(back.project_id, snap.project_id);
    assert_eq!(back.status, snap.status);
    assert_eq!(back.review.total, snap.review.total);

    // Progress round-trips too.
    let progress = service.get_progress(&project);
    if let Ok(progress) = progress {
        let json = serde_json::to_string(&progress).unwrap();
        let back: project_engine::application::models::TranslationProgress =
            serde_json::from_str(&json).unwrap();
        assert_eq!(back.run_id, progress.run_id);
    }
}

// ---------------------------------------------------------------------------
// Unicode (Persian / Arabic script) through the whole pipeline
// ---------------------------------------------------------------------------

#[test]
fn unicode_survives_the_full_pipeline() {
    let service = ApplicationService;
    let (project, _) = fresh_project("unicode");
    let source = project.layout.root.join("unicode.md");
    write_manuscript(&source, 2, true);
    let mut sink = silent_sink();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    start_echo_translation(&project, None);

    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    assert!(chapter.paragraphs.iter().any(|p| p.source.contains("گل")));
}

// ---------------------------------------------------------------------------
// Large-book regression: 120 chapters, no provider calls, no panics
// ---------------------------------------------------------------------------

#[test]
fn large_book_regression_120_chapters() {
    let service = ApplicationService;
    let root = temp_root("large");
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Big Book", None, &mut sink).unwrap();

    let source = root.join("big.md");
    write_manuscript(&source, 120, false);
    service.import_book(&project, &source, &mut sink).unwrap();

    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.source.as_ref().unwrap().chapters, 120);

    run_analysis(&project);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.status, ProjectStatus::NeedsReview);
    assert!(snap.review.pending > 0);
    assert_eq!(snap.review.total, snap.review.pending);

    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    let snap = service.snapshot(&project).unwrap();
    assert!(snap.canon.characters > 0);
    assert_eq!(snap.next_action, NextAction::StartTranslation);

    // Snapshot stays cheap: it never re-reads the manuscript, so repeated
    // snapshots remain consistent and fast.
    for _ in 0..5 {
        let snap = service.snapshot(&project).unwrap();
        assert_eq!(snap.source.as_ref().unwrap().paragraphs, 120 * 3);
        assert!(snap.translation.is_none());
    }

    // A 120-chapter translation representation works without any model.
    let mut sink = silent_sink();
    let config = TranslationConfig {
        provider: "echo".to_string(),
        target_language: "fa".to_string(),
        max_chapters: Some(1),
        ..TranslationConfig::default()
    };
    service
        .start_translation(&project, &config, &mut sink)
        .unwrap();
    let progress = service.get_progress(&project).unwrap();
    assert_eq!(progress.total_chapters, 120);
    assert_eq!(progress.completed_chapters, 1);
    assert!(progress.percent > 0.0 && progress.percent < 0.01);

    // Reopen and confirm stable ordering/counts.
    let reopened = ApplicationService::open_project(&root).unwrap();
    let snap = service.snapshot(&reopened).unwrap();
    assert_eq!(snap.source.as_ref().unwrap().chapters, 120);
    let progress = service.get_progress(&reopened).unwrap();
    assert_eq!(progress.total_chapters, 120);
}

// ---------------------------------------------------------------------------
// Next-action determinism
// ---------------------------------------------------------------------------

#[test]
fn next_action_is_deterministic_per_state() {
    let service = ApplicationService;
    let (project, _) = fresh_project("nextaction");
    import_manuscript(&project, 3);

    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.next_action, NextAction::RunAnalysis);

    run_analysis(&project);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.next_action, NextAction::ReviewIntelligence);

    let approved = approve_all_pending(&project);
    promote(&project, &approved);
    let snap = service.snapshot(&project).unwrap();
    assert_eq!(snap.next_action, NextAction::StartTranslation);
}

#[test]
fn epub_manual_edit_keeps_original_links_and_emphasis_before_persisting() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("source.epub");
    std::fs::write(&epub, include_bytes!("fixtures/cycle14-inline-edit.epub")).unwrap();

    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        dir.path().join("project"),
        "Inline Edit",
        None,
        &mut sink,
    )
    .unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);

    let original = service.get_translated_chapter(&project, 0).unwrap();
    let paragraph = &original.paragraphs[0];
    assert!(paragraph.source.contains("<m1>old promise</m1>"));
    assert!(paragraph.source.contains("<m2>the note</m2>"));
    let history = service.history(&project).unwrap().len();

    for edited in [
        "شیرین قولش را نگه می‌دارد.",
        "شیرین به <m1>قول قدیمی و <m2>یادداشت</m2> فکر می‌کند.",
        "شیرین به <m2>یادداشت</m2> و <m1/> نگاه می‌کند.",
        "شیرین به <m2>یادداشت</m2> و <m1>قول قدیمی</m1> نگاه می‌کند. <m9/>",
        "شیرین به <m2>یادداشت <m1>قول قدیمی</m1></m2> نگاه می‌کند.",
    ] {
        let result = service.apply_manual_translation_edit(
            &project,
            0,
            &paragraph.paragraph_id,
            edited,
            None,
            &mut sink,
        );
        assert!(result.is_err(), "edit must not break EPUB structure");
        assert_eq!(
            service.get_translated_chapter(&project, 0).unwrap(),
            original
        );
        assert_eq!(service.history(&project).unwrap().len(), history);
    }

    let edited = "شیرین به <m2>یادداشت</m2> و <m1>قول قدیمی</m1> فکر می‌کند.";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &paragraph.paragraph_id,
            edited,
            None,
            &mut sink,
        )
        .unwrap();
    let output = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let imported =
        document_engine::ingest_file(project.layout.export_dir.join(output.relative_path)).unwrap();
    let paragraph = &imported.chapters[0].scenes[0].paragraphs[0];
    assert!(paragraph.original_text.contains("یادداشت"));
    assert!(paragraph.original_text.contains("قول قدیمی"));
    assert!(paragraph.original_text.contains("می‌کند"));
}

#[test]
fn offline_chapter_bundle_does_not_store_a_valid_edit_beside_broken_epub_structure() {
    use project_engine::application::{
        ApplicationError, OfflineBookEditBundle, OfflineParagraphEdit,
    };

    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("source.epub");
    std::fs::write(&epub, include_bytes!("fixtures/cycle14-inline-edit.epub")).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        dir.path().join("project"),
        "Inline Edit",
        None,
        &mut sink,
    )
    .unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);

    let original = service.get_translated_chapter(&project, 0).unwrap();
    let snapshot = service.offline_book_editor_chapter(&project, 0).unwrap();
    let first = &snapshot.paragraphs[0];
    let second = &snapshot.paragraphs[1];
    let mut bundle = OfflineBookEditBundle {
        version: 2,
        project_id: snapshot.project_id,
        chapter_index: 0,
        edits: vec![
            OfflineParagraphEdit {
                paragraph_id: second.paragraph_id.clone(),
                basis: second.basis.clone(),
                new_text: "هیچ چیز جا نماند.".into(),
            },
            OfflineParagraphEdit {
                paragraph_id: first.paragraph_id.clone(),
                basis: first.basis.clone(),
                new_text: "ویرایش ناقص، هر دو نشانه را حذف می‌کند.".into(),
            },
        ],
    };
    let history = service.history(&project).unwrap().len();
    assert!(matches!(
        service.apply_offline_book_edit_bundle(&project, &bundle, &mut sink),
        Err(ApplicationError::EditStructureConflict)
    ));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        original
    );
    assert_eq!(service.history(&project).unwrap().len(), history);
    bundle.edits[1].new_text = "شیرین به <m2>یادداشت</m2> و <m1>قول قدیمی</m1> فکر می‌کند.".into();
    let revisions = service
        .apply_offline_book_edit_bundle(&project, &bundle, &mut sink)
        .unwrap();
    assert_eq!(revisions.revisions.len(), 2);
    assert!(revisions.plain_text_refreshed);
    assert_eq!(service.history(&project).unwrap().len(), history + 2);
    let output = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let reopened =
        document_engine::ingest_file(project.layout.export_dir.join(output.relative_path)).unwrap();
    assert!(reopened.chapters[0].content.contains("هیچ چیز جا نماند."));
    assert!(reopened.chapters[0].content.contains("قول قدیمی"));

    // Both other publication surfaces consume the same saved prose, not
    // BookForge's internal marker representation.
    let prose = "شیرین به یادداشت و قول قدیمی فکر می‌کند.";
    let html = service.render_book_preview_html(&project).unwrap();
    assert!(
        html.contains("شیرین به یادداشت و <em>قول قدیمی</em> فکر می‌کند."),
        "missing marker-free preview prose with original emphasis"
    );
    assert!(html.contains("هیچ چیز جا نماند."));
    assert!(!html.contains("&lt;m2&gt;"));
    let word = service.export_project(&project, &mut sink).unwrap();
    let word =
        document_engine::ingest_file(project.layout.export_dir.join(word.relative_path)).unwrap();
    assert!(word.chapters[0].content.contains(prose));
    assert!(word.chapters[0].content.contains("هیچ چیز جا نماند."));
    assert!(!word.chapters[0].content.contains("<m2>"));
    let stored = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert!(stored.paragraphs[0].translated.contains("<m2>یادداشت</m2>"));
}

#[test]
fn desktop_chapter_save_rejects_stale_or_invalid_batches_before_publishing() {
    use project_engine::application::{
        ApplicationError, CheckedChapterParagraph, CheckedChapterRevision,
    };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("sample.md");
    write_manuscript(&source, 2, false);
    let mut sink = silent_sink();
    let service = ApplicationService;
    let project =
        ApplicationService::create_project(dir.path().join("project"), "Book", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, Some(1));
    assert!(
        service.get_translated_chapter(&project, 1).is_err(),
        "the second chapter must not have a checkpoint when the editor saves"
    );
    let before = service.get_translated_chapter(&project, 0).unwrap();
    let history = service.history(&project).unwrap().len();
    let mut draft = CheckedChapterRevision {
        project_id: service.snapshot(&project).unwrap().project_id,
        chapter_index: before.chapter_index,
        chapter_id: before.chapter_id.clone(),
        source_fingerprint: before.source_fingerprint.clone(),
        context_fingerprint: before.context_fingerprint.clone(),
        translation_plan_fingerprint: before.translation_plan_fingerprint.clone(),
        reviewer: Some("local editor".into()),
        edits: before
            .paragraphs
            .iter()
            .zip(["شیرین به خانه می‌رود.", "فرهاد دیروز برگشت."])
            .map(|(paragraph, edit)| CheckedChapterParagraph {
                publication_split: None,
                paragraph_id: paragraph.paragraph_id.clone(),
                expected_text: paragraph.translated.clone(),
                expected_revision_count: paragraph.revisions.len(),
                new_text: edit.into(),
            })
            .collect(),
    };
    assert_eq!(draft.edits.len(), 2);

    draft.context_fingerprint.push('x');
    assert!(matches!(
        service.apply_checked_chapter_revision(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    draft.context_fingerprint = before.context_fingerprint.clone();
    draft.edits[1].expected_revision_count += 1;
    assert!(matches!(
        service.apply_checked_chapter_revision(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    draft.edits[1].expected_revision_count -= 1;
    draft.edits[1].new_text.push('\0');
    assert!(matches!(
        service.apply_checked_chapter_revision(&project, &draft, &mut sink),
        Err(ApplicationError::InvalidProject(_))
    ));
    draft.edits[1].new_text.pop();
    let second_id = draft.edits[1].paragraph_id.clone();
    draft.edits[1].paragraph_id = draft.edits[0].paragraph_id.clone();
    assert!(matches!(
        service.apply_checked_chapter_revision(&project, &draft, &mut sink),
        Err(ApplicationError::InvalidProject(_))
    ));
    draft.edits[1].paragraph_id = second_id;
    assert_eq!(service.history(&project).unwrap().len(), history);
    assert_eq!(service.get_translated_chapter(&project, 0).unwrap(), before);

    let saved = service
        .apply_checked_chapter_revision(&project, &draft, &mut sink)
        .unwrap();
    assert_eq!(saved.revisions.len(), 2);
    assert!(saved.plain_text_refreshed);
    assert!(saved
        .revisions
        .iter()
        .all(|revision| revision.reviewer.as_deref() == Some("local editor")));
    assert_eq!(service.history(&project).unwrap().len(), history + 2);
    assert!(matches!(
        service.apply_checked_chapter_revision(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));

    service
        .resume_translation(
            &project,
            &TranslationConfig {
                provider: "echo".into(),
                ..TranslationConfig::default()
            },
            &mut sink,
        )
        .unwrap();
    assert!(service.get_translated_chapter(&project, 1).is_ok());
    let project = ApplicationService::open_project(project.layout.root).unwrap();
    let preview = service.render_book_preview_html(&project).unwrap();
    let word = service.export_project(&project, &mut sink).unwrap();
    let word =
        document_engine::ingest_file(project.layout.export_dir.join(word.relative_path)).unwrap();
    for edit in &draft.edits {
        assert!(preview.contains(&edit.new_text));
        assert!(word.chapters[0].content.contains(&edit.new_text));
    }
}

fn checked_title(
    service: &ApplicationService,
    project: &project_engine::application::Project,
    new_title: &str,
) -> project_engine::application::CheckedChapterTitle {
    let chapter = service.get_translated_chapter(project, 0).unwrap();
    project_engine::application::CheckedChapterTitle {
        project_id: service.snapshot(project).unwrap().project_id,
        chapter_index: chapter.chapter_index,
        chapter_id: chapter.chapter_id,
        source_fingerprint: chapter.source_fingerprint,
        context_fingerprint: chapter.context_fingerprint,
        translation_plan_fingerprint: chapter.translation_plan_fingerprint,
        expected_title: chapter.translated_title.unwrap_or(chapter.title),
        expected_revision_count: chapter.title_revisions.len(),
        new_title: new_title.into(),
        reviewer: Some("local editor".into()),
    }
}

#[test]
fn desktop_chapter_title_preserves_identity_and_regenerates_word_and_preview() {
    use project_engine::application::ApplicationError;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("sample.md");
    write_manuscript(&source, 2, false);
    let mut sink = silent_sink();
    let service = ApplicationService;
    let project =
        ApplicationService::create_project(dir.path().join("project"), "Book", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let before = service.get_translated_chapter(&project, 0).unwrap();
    let preview_before = service.render_book_preview_html(&project).unwrap();
    let history = service.history(&project).unwrap().len();
    let new_title = "ایوانِ خانه می‌درخشد";
    let stale = checked_title(&service, &project, new_title);
    let source_title = stale.expected_title.clone();

    let mut invalid = checked_title(&service, &project, "دو\nسطر");
    assert!(matches!(
        service.apply_checked_chapter_title(&project, &invalid, &mut sink),
        Err(ApplicationError::InvalidProject(_))
    ));
    invalid.new_title = new_title.into();
    invalid.chapter_id.push('x');
    assert!(matches!(
        service.apply_checked_chapter_title(&project, &invalid, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    assert_eq!(service.history(&project).unwrap().len(), history);
    assert_eq!(service.get_translated_chapter(&project, 0).unwrap(), before);

    assert_eq!(
        service
            .apply_checked_chapter_title(&project, &stale, &mut sink)
            .unwrap(),
        1
    );
    let project = ApplicationService::open_project(project.layout.root).unwrap();
    let saved = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(saved.chapter_id, before.chapter_id);
    assert_eq!(saved.title, before.title);
    assert_eq!(saved.paragraphs, before.paragraphs);
    assert!(saved.quality_stale);
    assert_eq!(
        saved.title_revisions[0].reviewer.as_deref(),
        Some("local editor")
    );
    let html = service.render_book_preview_html(&project).unwrap();
    assert!(html.contains(new_title));
    let fragments = |text: &str| {
        text.split("href=\"#book-chapter-")
            .skip(1)
            .map(|p| p.split('"').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(fragments(&html), fragments(&preview_before));
    let word = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let word =
        document_engine::ingest_file(project.layout.export_dir.join(word.relative_path)).unwrap();
    assert_eq!(word.chapters[0].title, new_title);

    let revert = checked_title(&service, &project, &source_title);
    assert_eq!(
        service
            .apply_checked_chapter_title(&project, &revert, &mut sink)
            .unwrap(),
        2
    );
    assert!(matches!(
        service.apply_checked_chapter_title(&project, &stale, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
}

#[test]
fn desktop_epub_title_requires_anchored_source_structure() {
    use project_engine::application::ApplicationError;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.epub");
    std::fs::write(&source, include_bytes!("fixtures/cycle14-inline-edit.epub")).unwrap();
    let mut sink = silent_sink();
    let service = ApplicationService;
    let project =
        ApplicationService::create_project(dir.path().join("project"), "Book", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let before = service.get_translated_chapter(&project, 0).unwrap();
    assert!(before.title_source_block_id.is_some());
    let mut draft = checked_title(&service, &project, "عنوان <m7>ساختگی</m7>");
    assert!(matches!(
        service.apply_checked_chapter_title(&project, &draft, &mut sink),
        Err(ApplicationError::EditStructureConflict)
    ));
    assert_eq!(service.get_translated_chapter(&project, 0).unwrap(), before);
    draft.new_title = "فصل یک: روشنایی".into();
    assert_eq!(
        service
            .apply_checked_chapter_title(&project, &draft, &mut sink)
            .unwrap(),
        1
    );
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let epub =
        document_engine::ingest_file(project.layout.export_dir.join(epub.relative_path)).unwrap();
    assert_eq!(epub.chapters[0].title, draft.new_title);
}

#[test]
fn epub_source_emphasis_follows_saved_persian_prose_without_inventing_formatting() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-strong-edit.epub");
    const EDITED: &str = "به <m4>یادداشت</m4>، <m1><m2>باغ</m2> و <m3>چراغِ روشن</m3> در https://example.com/rights-safe</m1> و <m5>متن ساده</m5> نگاه می‌کند.";
    const VISIBLE: &str =
        "به یادداشت، باغ و چراغِ روشن در https://example.com/rights-safe و متن ساده نگاه می‌کند.";
    const PARTIAL: &str = "به https://example.com/<m1>path</m1> می‌رود. لفظ <strong>نشان</strong>.";
    const VISIBLE_PARTIAL: &str = "به https://example.com/path می‌رود. لفظ <strong>نشان</strong>.";
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("strong.epub");
    let root = dir.path().join("project");
    std::fs::write(&epub, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Strong Edit", None, &mut sink).unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let marked = &chapter.paragraphs[0];
    let partial = &chapter.paragraphs[1];
    let first_id = marked.paragraph_id.clone();
    let second_id = partial.paragraph_id.clone();
    assert!(marked
        .source
        .contains("<m1>See <m2>the garden</m2> and <m3>a lantern</m3></m1>"));
    assert!(marked.source.contains("<m4>open the note</m4>"));
    assert!(partial.source.contains("https://example.com/<m1>path</m1>"));

    for (id, text) in [(&first_id, EDITED), (&second_id, PARTIAL)] {
        service
            .apply_manual_translation_edit(&project, 0, id, text, None, &mut sink)
            .unwrap();
    }
    drop(project);
    let project = ApplicationService::open_project(&root).unwrap();
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(chapter.paragraphs[0].paragraph_id, first_id);
    assert_eq!(chapter.paragraphs[0].translated, EDITED);
    assert_eq!(chapter.paragraphs[1].translated, PARTIAL);
    let history = service.history(&project).unwrap();
    let preview = service.render_book_preview_html(&project).unwrap();
    assert_eq!(service.history(&project).unwrap().len(), history.len());
    assert!(preview.contains("<strong><em>باغ</em></strong><strong> و چراغِ روشن در </strong>"));
    assert!(!preview.contains("<em>چراغِ روشن</em>"));
    assert!(preview.contains("<strong>https://example.com/rights-safe</strong>"));
    assert!(preview.contains("data-protected=\"url\">https://example.com/<strong>path</strong>"));
    assert!(preview.contains("&lt;strong&gt;"));
    assert!(!preview.contains("<strong>نشان</strong>"));
    assert!(!preview.contains("<strong>متن ساده</strong>"));
    assert!(!preview.contains("<strong>یادداشت</strong>"));
    assert!(!preview.contains("<m1>") && !preview.contains("<m2>"));
    assert_eq!(preview, service.render_book_preview_html(&project).unwrap());

    let word = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let word = document_engine::load_docx_file(project.layout.export_dir.join(word.relative_path))
        .unwrap();
    assert!(word.text.contains(VISIBLE), "{}", word.text);
    assert!(word.text.contains(VISIBLE_PARTIAL), "{}", word.text);

    let exported = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let rebuilt =
        document_engine::ingest_file(project.layout.export_dir.join(exported.relative_path))
            .unwrap();
    let paragraphs: Vec<_> = rebuilt.translation_units().collect();
    assert!(paragraphs[0].original_text.contains("چراغِ روشن"));
    assert!(paragraphs[1].original_text.contains("می‌رود"));
    assert_eq!(paragraphs[0].source.epub_strong_marker_ids.len(), 2);
    assert_eq!(paragraphs[1].source.epub_strong_marker_ids.len(), 1);
    assert_eq!(paragraphs[0].source.epub_em_marker_ids.len(), 1);
    assert!(paragraphs[1].source.epub_em_marker_ids.is_empty());
    assert_eq!(std::fs::read(epub).unwrap(), SOURCE);

    // A valid repack can keep the same extracted chapter text but no
    // longer be the exact source whose roles and anchors were translated.
    let stored = std::fs::read_dir(&project.layout.source_dir)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| entry.path().extension().is_some_and(|ext| ext == "epub"))
        .unwrap()
        .path();
    let mut repack = std::fs::read(&stored).unwrap();
    let n = repack.len();
    assert_eq!(&repack[n - 22..n - 18], b"PK\x05\x06");
    repack[n - 2..n].copy_from_slice(&2u16.to_le_bytes());
    repack.extend_from_slice(b"ok");
    std::fs::write(&stored, repack).unwrap();
    assert!(document_engine::ingest_file(&stored).is_ok());
    assert!(service
        .render_book_preview_html(&project)
        .unwrap_err()
        .to_string()
        .contains("stored EPUB no longer matches"));
}

#[test]
fn checked_chapter_save_rejects_each_half_then_regenerates_both_together() {
    use project_engine::application::{
        ApplicationError, CheckedChapterParagraph, CheckedChapterRevision, CheckedChapterSave,
    };
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-edit-roundtrip.epub");
    const ORIGINAL: &str = "Shirin watched from the garden. Shirin remembered the promise.";
    const EDITED: &str = "شیرین از باغ می‌رود و نامه‌ای می‌نویسد.";
    const TITLE: &str = "فصل نخست: باغِ روشن";
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.epub");
    std::fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let root = dir.path().join("project");
    let project =
        ApplicationService::create_project(&root, "Atomic Book", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let before = service.get_translated_chapter(&project, 0).unwrap();
    assert!(before.title_source_block_id.is_some());
    let paragraph = before
        .paragraphs
        .iter()
        .find(|paragraph| paragraph.source == ORIGINAL)
        .unwrap();
    let title = checked_title(&service, &project, TITLE);
    let edit = CheckedChapterParagraph {
        publication_split: None,
        paragraph_id: paragraph.paragraph_id.clone(),
        expected_text: paragraph.translated.clone(),
        expected_revision_count: paragraph.revisions.len(),
        new_text: EDITED.into(),
    };
    let mut draft = CheckedChapterSave {
        prose: CheckedChapterRevision {
            project_id: title.project_id.clone(),
            chapter_index: title.chapter_index,
            chapter_id: title.chapter_id.clone(),
            source_fingerprint: title.source_fingerprint.clone(),
            context_fingerprint: title.context_fingerprint.clone(),
            translation_plan_fingerprint: title.translation_plan_fingerprint.clone(),
            reviewer: title.reviewer.clone(),
            edits: vec![edit],
        },
        title,
    };
    let before_history = service.history(&project).unwrap().len();
    let before_html = service.render_book_preview_html(&project).unwrap();
    let assert_unchanged = || {
        assert_eq!(service.get_translated_chapter(&project, 0).unwrap(), before);
        assert_eq!(service.history(&project).unwrap().len(), before_history);
        assert_eq!(
            service.render_book_preview_html(&project).unwrap(),
            before_html
        );
    };
    draft.title.expected_revision_count += 1;
    assert!(matches!(
        service.apply_checked_chapter_save(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    assert_unchanged();
    draft.title.expected_revision_count -= 1;

    draft.prose.edits[0].expected_revision_count += 1;
    assert!(matches!(
        service.apply_checked_chapter_save(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    assert_unchanged();
    draft.prose.edits[0].expected_revision_count -= 1;

    draft.prose.edits[0].new_text = "پیوند <m7>ساختگی</m7>".into();
    assert!(matches!(
        service.apply_checked_chapter_save(&project, &draft, &mut sink),
        Err(ApplicationError::EditStructureConflict)
    ));
    assert_unchanged();
    draft.prose.edits[0].new_text = EDITED.into();

    draft.prose.chapter_id.push('x');
    assert!(matches!(
        service.apply_checked_chapter_save(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    assert_unchanged();
    draft.prose.chapter_id.pop();

    let receipt = service
        .apply_checked_chapter_save(&project, &draft, &mut sink)
        .unwrap();
    assert_eq!(receipt.title_revision_count, 1);
    assert_eq!(receipt.saved_paragraphs, 1);
    assert!(receipt.plain_text_refreshed);
    assert_eq!(service.history(&project).unwrap().len(), before_history + 2);
    assert!(matches!(
        service.apply_checked_chapter_save(&project, &draft, &mut sink),
        Err(ApplicationError::EditConflict)
    ));
    assert_eq!(service.history(&project).unwrap().len(), before_history + 2);

    let project = ApplicationService::open_project(&root).unwrap();
    let after = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(after.chapter_id, before.chapter_id);
    assert_eq!(after.title, before.title);
    assert_eq!(after.translated_title.as_deref(), Some(TITLE));
    assert!(after.quality_stale);
    let after_text = after
        .paragraphs
        .iter()
        .find(|p| p.paragraph_id == paragraph.paragraph_id)
        .unwrap();
    assert_eq!(after_text.translated, EDITED);
    assert_eq!(after_text.source, ORIGINAL);
    let html = service.render_book_preview_html(&project).unwrap();
    assert!(html.contains(TITLE) && html.contains(EDITED));
    for format in ["docx", "epub"] {
        let artifact = service
            .export_project_as(&project, format, &mut sink)
            .unwrap();
        let exported =
            document_engine::ingest_file(project.layout.export_dir.join(artifact.relative_path))
                .unwrap();
        assert_eq!(exported.chapters[0].title, TITLE, "{format}");
        assert!(
            exported
                .translation_units()
                .any(|paragraph| paragraph.original_text == EDITED),
            "{format}"
        );
    }
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn epub_source_breaks_survive_saved_prose_in_preview_word_and_epub() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-break-roundtrip.epub");
    const EDITED: &str = "<m1>می‌رود.<r2/><r3/>گفت: «سلام».<r4/> پایان.</m1>";
    const VISIBLE: &str = "می‌رود.\n\nگفت: «سلام». پایان.";
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("breaks.epub");
    let root = dir.path().join("project");
    std::fs::write(&epub, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Source EPUB breaks", None, &mut sink).unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let marked = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("First line."))
        .unwrap();
    assert!(
        marked
            .source
            .contains("<m1>First line.<r2/><r3/>Second line."),
        "{}",
        marked.source
    );
    assert!(marked.source.contains("<r4/>"));
    assert!(service
        .apply_manual_translation_edit(
            &project,
            0,
            &marked.paragraph_id,
            &EDITED.replace("<r3/>", ""),
            None,
            &mut sink
        )
        .is_err());
    service
        .apply_manual_translation_edit(&project, 0, &marked.paragraph_id, EDITED, None, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let saved = service.get_translated_chapter(&reopened, 0).unwrap();
    let edited = saved
        .paragraphs
        .iter()
        .find(|p| p.paragraph_id == marked.paragraph_id)
        .unwrap();
    assert_eq!(edited.translated, EDITED);
    assert_eq!(edited.source_block_id, marked.source_block_id);
    assert_eq!(edited.revisions.len(), marked.revisions.len() + 1);
    let html = service.render_book_preview_html(&reopened).unwrap();
    assert!(html.contains(&format!("<em>{VISIBLE}</em>")));
    assert!(!html.contains("<r2/>") && !html.contains("<r4/>"));

    let word = service
        .export_project_as(&reopened, "docx", &mut sink)
        .unwrap();
    let word =
        document_engine::ingest_file(reopened.layout.export_dir.join(word.relative_path)).unwrap();
    assert!(word.translation_units().any(|p| p.original_text == VISIBLE));

    let regenerated = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let restored =
        document_engine::ingest_file(reopened.layout.export_dir.join(regenerated.relative_path))
            .unwrap();
    let paragraph = restored
        .translation_units()
        .find(|p| p.original_text == EDITED)
        .unwrap();
    assert_eq!(paragraph.source.epub_break_marker_ids, ["r2", "r3"]);
    assert_eq!(paragraph.source.epub_em_marker_ids, ["m1"]);
    assert_eq!(std::fs::read(epub).unwrap(), SOURCE);
}

#[test]
fn authored_txt_epub_contains_saved_farsi_and_structural_breaks_in_chapter_order() {
    use project_engine::application::{CheckedChapterParagraph, CheckedChapterRevision};
    let scope = tempfile::tempdir().unwrap();
    let src = scope.path().join("synthetic-novel.txt");
    let source = b"Chapter 1\n\nThe wind came down the ravine.\n\n***\n\nThe lantern stood by the wall.\n\nChapter 2\n\nA clear morning waited beyond the hill.\n";
    std::fs::write(&src, source).unwrap();
    let root = scope.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "کتاب & نمونه", Some(&src), &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let first = &chapter.paragraphs[0];
    let last = &chapter.paragraphs[1];
    let project_id = service.snapshot(&project).unwrap().project_id;
    let updated = "از کوه می‌رود.\n\nنشانی https://example.com/rights-safe و مُحَمَّد.";
    let last_text = "چراغِ روشن\nکنار دیوار.";
    service
        .apply_checked_chapter_revision(
            &project,
            &CheckedChapterRevision {
                project_id,
                chapter_index: 0,
                chapter_id: chapter.chapter_id,
                source_fingerprint: chapter.source_fingerprint,
                context_fingerprint: chapter.context_fingerprint,
                translation_plan_fingerprint: chapter.translation_plan_fingerprint,
                reviewer: None,
                edits: vec![
                    CheckedChapterParagraph {
                        paragraph_id: first.paragraph_id.clone(),
                        expected_text: first.translated.clone(),
                        expected_revision_count: first.revisions.len(),
                        new_text: updated.into(),
                        publication_split: Some(true),
                    },
                    CheckedChapterParagraph {
                        paragraph_id: last.paragraph_id.clone(),
                        expected_text: last.translated.clone(),
                        expected_revision_count: last.revisions.len(),
                        new_text: last_text.into(),
                        publication_split: None,
                    },
                ],
            },
            &mut sink,
        )
        .unwrap();
    let artifact = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    assert_eq!(artifact.chapters, 2);
    let epub = project.layout.export_dir.join(&artifact.relative_path);
    let before = std::fs::read(&epub).unwrap();
    let recovered = document_engine::ingest_file(&epub).unwrap();
    assert_eq!(recovered.book.title, "کتاب & نمونه");
    assert_eq!(recovered.book.language.as_deref(), Some("fa"));
    assert_eq!(recovered.chapters.len(), 2);
    for (chapter, label) in recovered.chapters.iter().zip(["Chapter 1", "Chapter 2"]) {
        assert_eq!(
            document_engine::visible_epub_publication_text(&chapter.title, &chapter.title).unwrap(),
            label
        );
    }
    let visible = recovered.chapters[0]
        .scenes
        .iter()
        .flat_map(|scene| &scene.paragraphs)
        .map(|p| {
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
        })
        .collect::<Vec<_>>();
    assert_eq!(
        visible,
        [
            "از کوه می‌رود.",
            "نشانی https://example.com/rights-safe و مُحَمَّد.",
            last_text
        ]
    );
    assert_eq!(recovered.chapters[0].scenes.len(), 2);
    assert_eq!(std::fs::read(src).unwrap(), source);
    let reopened = ApplicationService::open_project(root).unwrap();
    service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    assert_eq!(std::fs::read(epub).unwrap(), before);
}

#[test]
fn authored_prose_markdown_epub_retains_exact_saved_text_and_chapter_scenes() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("synthetic.markdown");
    let source = b"---\ntitle: The Lantern\nauthor: A. Writer\n---\n\n# First chapter\n\nThe light fell.\n\n***\n\n\"The bell rang.\"\n\n# Second chapter\n\nThe wind returned.\n";
    std::fs::write(&src, source).unwrap();
    let root = dir.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "چراغِ روشن", Some(&src), &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(chapter.paragraphs.len(), 2);
    let revised = "چراغ روشن می‌مانْد. Ali گفت: «امشب.»";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &chapter.paragraphs[0].paragraph_id,
            revised,
            None,
            &mut sink,
        )
        .unwrap();
    let revised_title = "ایوانِ خانه و ISBN 978-0-306-40615-7";
    service
        .apply_checked_chapter_title(
            &project,
            &checked_title(&service, &project, revised_title),
            &mut sink,
        )
        .unwrap();
    let project = ApplicationService::open_project(&root).unwrap();
    for format in ["epub", "epub-vazirmatn"] {
        let record = service
            .export_project_as(&project, format, &mut sink)
            .unwrap();
        let exported = project.layout.export_dir.join(record.relative_path);
        let before = std::fs::read(&exported).unwrap();
        let restored = document_engine::ingest_file(&exported).unwrap();
        assert_eq!(restored.book.title, "چراغِ روشن");
        assert_eq!(restored.book.author.as_deref(), Some("A. Writer"));
        assert_eq!(restored.chapters.len(), 2);
        assert_eq!(
            document_engine::visible_epub_publication_text(
                &restored.chapters[0].title,
                &restored.chapters[0].title
            )
            .unwrap(),
            revised_title
        );
        assert_eq!(restored.chapters[0].scenes.len(), 2);
        assert_eq!(restored.chapters[1].scenes.len(), 1);
        assert!(restored.translation_units().any(|p| {
            document_engine::visible_epub_publication_text(&p.original_text, &p.original_text)
                .unwrap()
                == revised
        }));
        let repeated = service
            .export_project_as(&project, format, &mut sink)
            .unwrap();
        let repeated_path = project.layout.export_dir.join(repeated.relative_path);
        assert_ne!(repeated_path, exported);
        assert_eq!(std::fs::read(repeated_path).unwrap(), before);
        assert_eq!(std::fs::read(exported).unwrap(), before);
    }
    assert_eq!(std::fs::read(src).unwrap(), source);
}

#[test]
fn authored_epub_refuses_markdown_instead_of_silently_flattening_assets() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("synthetic.md");
    let source = b"---\ntitle: The Lantern\n---\n\n# First chapter\n\nThe light fell.\n\n![Fixture](synthetic-local.png)\n";
    std::fs::write(&src, source).unwrap();
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        dir.path().join("project"),
        "Synthetic book",
        Some(&src),
        &mut sink,
    )
    .unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let manifest = std::fs::read(project.layout.root.join("project.json")).unwrap();
    for format in ["epub", "epub-vazirmatn"] {
        let error = ApplicationService
            .export_project_as(&project, format, &mut sink)
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("Markdown prose line 9"), "{message}");
        assert!(message.contains("not flattened"), "{message}");
    }
    assert!(!project.layout.export_dir.join("manuscript.epub").exists());
    assert!(!project
        .layout
        .export_dir
        .join("manuscript-vazirmatn.epub")
        .exists());
    assert_eq!(
        std::fs::read(project.layout.root.join("project.json")).unwrap(),
        manifest
    );
    assert_eq!(std::fs::read(src).unwrap(), source);
    assert!(ApplicationService
        .snapshot(&project)
        .unwrap()
        .export
        .is_none());
}

#[test]
fn saved_publication_metadata_is_atomic_reversible_and_shared_by_offline_outputs() {
    use project_engine::application::{ApplicationError, CheckedPublicationMetadata};
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("sample.txt");
    let source = b"Chapter 1\n\nThe wind came down the ravine.\n\nChapter 2\n\nThe lamp stayed lit by the wall.\n";
    std::fs::write(&src, source).unwrap();
    let path = temp.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&path, "Workspace", Some(&src), &mut sink).unwrap();
    let initial = service
        .snapshot(&project)
        .unwrap()
        .publication_metadata
        .unwrap();
    assert_eq!(initial.basis.revision, 0);
    assert_eq!(initial.inherited_title, "Workspace");
    // Omitted persisted field is the backwards-compatible old-manifest shape.
    assert!(!std::fs::read_to_string(path.join("project.json"))
        .unwrap()
        .contains("\"publication_metadata\""));
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let old_epub = project.layout.export_dir.join("manuscript.epub");
    let previous_epub = std::fs::read(&old_epub).unwrap();
    let manifest = path.join("project.json");
    let before_invalid = std::fs::read(&manifest).unwrap();
    let invalid = service.save_publication_metadata(
        &project,
        CheckedPublicationMetadata {
            basis: initial.basis.clone(),
            title: Some("Valid paired title".into()),
            author: Some("Bad\u{ffff}credit".into()),
        },
    );
    assert!(matches!(
        invalid,
        Err(ApplicationError::PublicationMetadataUnavailable(_))
    ));
    assert_eq!(std::fs::read(&manifest).unwrap(), before_invalid);

    let title = "رمانِ تازه & <نمونه>";
    let author = "شیرین & سامان";
    let saved = service
        .save_publication_metadata(
            &project,
            CheckedPublicationMetadata {
                basis: initial.basis.clone(),
                title: Some(format!("  {title}  ")),
                author: Some(author.into()),
            },
        )
        .unwrap();
    assert_eq!(saved.basis.revision, 1);
    assert_eq!(saved.title.as_deref(), Some(title));
    let after_save = std::fs::read(&manifest).unwrap();
    let stale = service.save_publication_metadata(
        &project,
        CheckedPublicationMetadata {
            basis: initial.basis.clone(),
            title: Some("Other window".into()),
            author: None,
        },
    );
    assert!(matches!(
        stale,
        Err(ApplicationError::PublicationMetadataConflict)
    ));
    assert_eq!(std::fs::read(&manifest).unwrap(), after_save);
    assert_eq!(std::fs::read(&old_epub).unwrap(), previous_epub);
    let same = service
        .save_publication_metadata(
            &project,
            CheckedPublicationMetadata {
                basis: saved.basis.clone(),
                title: saved.title.clone(),
                author: saved.author.clone(),
            },
        )
        .unwrap();
    assert_eq!(same, saved);
    assert_eq!(std::fs::read(&manifest).unwrap(), after_save);
    let reopened = ApplicationService::open_project(&path).unwrap();
    let snapshot = service.snapshot(&reopened).unwrap();
    let previous = snapshot.export.unwrap();
    assert_eq!(previous.relative_path, "manuscript.epub");
    assert!(previous.exists && previous.stale);
    assert_eq!(
        snapshot.status,
        project_engine::application::ProjectStatus::ReadyToExport
    );
    assert_eq!(snapshot.name, "Workspace");
    assert_eq!(snapshot.publication_metadata, Some(saved.clone()));
    let chapter_after = service.get_translated_chapter(&reopened, 0).unwrap();
    assert_eq!(chapter.chapter_id, chapter_after.chapter_id);
    assert_eq!(
        chapter.paragraphs[0].paragraph_id,
        chapter_after.paragraphs[0].paragraph_id
    );
    assert_eq!(
        chapter.paragraphs[0].translated,
        chapter_after.paragraphs[0].translated
    );

    let preview = service
        .render_book_preview_html_with_options(&reopened, Default::default())
        .unwrap();
    assert!(preview.contains("<title>رمانِ تازه &amp; &lt;نمونه&gt;</title>"));
    assert!(preview.contains("شیرین &amp; سامان"));
    for format in ["docx", "epub"] {
        let artifact = service
            .export_project_as(&reopened, format, &mut sink)
            .unwrap();
        let current = service.snapshot(&reopened).unwrap().export.unwrap();
        assert!(current.exists && !current.stale);
        assert_eq!(current.relative_path, artifact.relative_path);
        let exported = reopened.layout.export_dir.join(artifact.relative_path);
        let book = document_engine::ingest_file(&exported).unwrap().book;
        assert_eq!(book.title, title);
        assert_eq!(book.author.as_deref(), Some(author));
    }
    let fresh = std::fs::read(&old_epub).unwrap();
    let latest_epub = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let latest_epub = reopened.layout.export_dir.join(latest_epub.relative_path);
    assert_ne!(latest_epub, old_epub);
    assert_eq!(std::fs::read(&old_epub).unwrap(), fresh);
    assert_eq!(fresh, previous_epub);
    // An imported EPUB must keep its own package metadata.
    let attached = ApplicationService::create_project(
        temp.path().join("from-epub"),
        "Existing package",
        Some(&old_epub),
        &mut sink,
    )
    .unwrap();
    assert!(service
        .snapshot(&attached)
        .unwrap()
        .publication_metadata
        .is_none());
    assert!(matches!(
        service.save_publication_metadata(
            &attached,
            CheckedPublicationMetadata {
                basis: saved.basis.clone(),
                title: None,
                author: None
            }
        ),
        Err(ApplicationError::PublicationMetadataUnavailable(_))
    ));

    let reset = service
        .save_publication_metadata(
            &reopened,
            CheckedPublicationMetadata {
                basis: saved.basis.clone(),
                title: None,
                author: None,
            },
        )
        .unwrap();
    assert_eq!(reset.basis.revision, 2);
    assert!(reset.title.is_none() && reset.author.is_none());
    assert!(matches!(
        service.save_publication_metadata(
            &reopened,
            CheckedPublicationMetadata {
                basis: initial.basis,
                title: None,
                author: None,
            }
        ),
        Err(ApplicationError::PublicationMetadataConflict)
    ));
    // Re-importing even the same bytes starts a fresh source basis.
    service.import_book(&reopened, &src, &mut sink).unwrap();
    assert!(matches!(
        service.save_publication_metadata(
            &reopened,
            CheckedPublicationMetadata {
                basis: reset.basis,
                title: Some(title.into()),
                author: None,
            }
        ),
        Err(ApplicationError::PublicationMetadataConflict)
    ));
    assert_eq!(std::fs::read(&src).unwrap(), source);
}

#[test]
fn epub_source_scripts_follow_edited_prose_in_word_and_html_without_changing_provenance() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-script-edit.epub");
    const EDITED: &str = "نشانِ <m2>یادداشت<m3>۳</m3></m2> را با H<m1>۲</m1>O می‌خواند.";
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("script.epub");
    let root = dir.path().join("project");
    std::fs::write(&epub, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Scripts", None, &mut sink).unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let source = document_engine::ingest_file(&epub).unwrap();
    let paragraph = source.translation_units().next().unwrap();
    assert_eq!(paragraph.source.epub_sub_marker_ids, ["m1"]);
    assert_eq!(paragraph.source.epub_sup_marker_ids, ["m3"]);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let id = chapter.paragraphs[0].paragraph_id.clone();
    service
        .apply_manual_translation_edit(&project, 0, &id, EDITED, None, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert!(preview.contains("<strong><sup>۳</sup></strong>"));
    assert!(preview.contains("H<sub>۲</sub>O می‌خواند."));
    assert!(!preview.contains("<m1>") && !preview.contains("<m3>"));
    let word = service
        .export_project_as(&reopened, "docx", &mut sink)
        .unwrap();
    let word_path = reopened.layout.export_dir.join(word.relative_path);
    assert!(document_engine::load_docx_file(word_path)
        .unwrap()
        .text
        .contains("نشانِ یادداشت۳ را با H۲O می‌خواند."));
    let edition = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let epub_path = reopened.layout.export_dir.join(edition.relative_path);
    let rebuilt = document_engine::ingest_file(epub_path).unwrap();
    let rebuilt_paragraph = rebuilt.translation_units().next().unwrap();
    assert!(rebuilt_paragraph.original_text.contains("یادداشت"));
    assert_eq!(rebuilt_paragraph.source.epub_sup_marker_ids.len(), 1);
    assert_eq!(rebuilt_paragraph.source.epub_sub_marker_ids.len(), 1);
    let (visible, roles) = document_engine::visible_epub_publication_with_scripts(
        &rebuilt_paragraph.original_text,
        &rebuilt_paragraph.original_text,
        &rebuilt_paragraph.source.epub_strong_marker_ids,
        &rebuilt_paragraph.source.epub_em_marker_ids,
        &rebuilt_paragraph.source.epub_break_marker_ids,
        &rebuilt_paragraph.source.epub_sup_marker_ids,
        &rebuilt_paragraph.source.epub_sub_marker_ids,
    )
    .unwrap();
    assert_eq!(&visible[roles.sup[0].start..roles.sup[0].end], "۳");
    assert_eq!(&visible[roles.sub[0].start..roles.sub[0].end], "۲");
    let saved = service.get_translated_chapter(&reopened, 0).unwrap();
    assert_eq!(saved.paragraphs[0].paragraph_id, id);
    assert_eq!(saved.paragraphs[0].translated, EDITED);
    assert_eq!(std::fs::read(epub).unwrap(), SOURCE);
}

#[test]
fn epub_explicit_quote_survives_saved_persian_prose_in_preview_and_word() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-quote-edit.epub");
    const EDITED: &str = "<m1><m2>باغِ پناه‌گرفته</m2> به یاد می‌آورد.</m1>";
    const VISIBLE: &str = "باغِ پناه‌گرفته به یاد می‌آورد.";
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("quote.epub");
    let root = dir.path().join("project");
    std::fs::write(&epub, SOURCE).unwrap();
    let imported = document_engine::ingest_file(&epub).unwrap();
    let quote = imported
        .translation_units()
        .find(|p| p.original_text.contains("sheltered"))
        .unwrap();
    assert!(quote.source.publication_quote, "{quote:?}");
    assert!(
        !imported
            .translation_units()
            .next()
            .unwrap()
            .source
            .publication_quote
    );
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Quote", None, &mut sink).unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let id = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("sheltered"))
        .unwrap()
        .paragraph_id
        .clone();
    service
        .apply_manual_translation_edit(&project, 0, &id, EDITED, None, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(preview.matches("<blockquote ").count(), 1);
    assert!(preview.contains(&format!("<blockquote data-block-id=\"{id}\"><p>")));
    assert!(preview.contains("<em>باغِ پناه‌گرفته</em>"));
    let word = service
        .export_project_as(&reopened, "docx", &mut sink)
        .unwrap();
    let word_path = reopened.layout.export_dir.join(word.relative_path);
    let reopened_word = document_engine::ingest_file(word_path).unwrap();
    let recovered = reopened_word
        .translation_units()
        .find(|p| p.original_text == VISIBLE)
        .unwrap();
    assert!(recovered.source.publication_quote);
    assert_eq!(
        reopened_word
            .translation_units()
            .filter(|p| p.source.publication_quote)
            .count(),
        1
    );
    let edition = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let rebuilt =
        document_engine::ingest_file(reopened.layout.export_dir.join(edition.relative_path))
            .unwrap();
    let recovered = rebuilt
        .translation_units()
        .find(|p| p.original_text.contains("پناه‌گرفته"))
        .unwrap();
    assert!(recovered.source.publication_quote);
    assert_eq!(std::fs::read(epub).unwrap(), SOURCE);
}

#[test]
fn epub_primary_chapter_heading_keeps_native_emphasis_and_scripts_after_checked_edit() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-chapter-title-edit.epub");
    const EDITED: &str = "H<m4>۲</m4>O، <m2>شبِ آرام</m2> و <m1>باغ</m1> الف<m3>۳</m3>";
    const VISIBLE: &str = "H۲O، شبِ آرام و باغ الف۳";
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("styled-title.epub");
    let root = dir.path().join("project");
    std::fs::write(&source, SOURCE).unwrap();
    let imported = document_engine::ingest_file(&source).unwrap();
    let title_source = &imported.chapters[0].source;
    assert_eq!(title_source.epub_strong_marker_ids, ["m1"]);
    assert_eq!(title_source.epub_em_marker_ids, ["m2"]);
    assert_eq!(title_source.epub_sup_marker_ids, ["m3"]);
    assert_eq!(title_source.epub_sub_marker_ids, ["m4"]);

    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Title", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let before = service.get_translated_chapter(&project, 0).unwrap();
    let mut draft = checked_title(&service, &project, VISIBLE);
    assert!(matches!(
        service.apply_checked_chapter_title(&project, &draft, &mut sink),
        Err(project_engine::application::ApplicationError::EditStructureConflict)
    ));
    assert_eq!(service.get_translated_chapter(&project, 0).unwrap(), before);
    draft.new_title = EDITED.to_string();
    service
        .apply_checked_chapter_title(&project, &draft, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert!(
        preview.contains("H<sub>۲</sub>O، <em>شبِ آرام</em> و <strong>باغ</strong> الف<sup>۳</sup>")
    );
    assert!(!preview.contains("<m1>") && !preview.contains("<m4>"));
    let word = service
        .export_project_as(&reopened, "docx", &mut sink)
        .unwrap();
    assert!(!word.epub_footnotes_as_text);
    let word_path = reopened.layout.export_dir.join(word.relative_path);
    assert_eq!(
        document_engine::ingest_file(&word_path).unwrap().chapters[0].title,
        VISIBLE
    );
    let edition = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let rebuilt =
        document_engine::ingest_file(reopened.layout.export_dir.join(edition.relative_path))
            .unwrap();
    let title = &rebuilt.chapters[0];
    let (visible, roles) = document_engine::visible_epub_publication_with_scripts(
        &title.title,
        &title.title,
        &title.source.epub_strong_marker_ids,
        &title.source.epub_em_marker_ids,
        &title.source.epub_break_marker_ids,
        &title.source.epub_sup_marker_ids,
        &title.source.epub_sub_marker_ids,
    )
    .unwrap();
    assert_eq!(visible, VISIBLE);
    for (spans, word) in [
        (roles.strong, "باغ"),
        (roles.em, "شبِ آرام"),
        (roles.sup, "۳"),
        (roles.sub, "۲"),
    ] {
        assert_eq!(spans.len(), 1);
        assert_eq!(&visible[spans[0].start..spans[0].end], word);
    }
    let saved = service.get_translated_chapter(&reopened, 0).unwrap();
    assert_eq!(saved.chapter_id, before.chapter_id);
    assert_eq!(saved.title_source_block_id, before.title_source_block_id);
    assert_eq!(saved.translated_title.as_deref(), Some(EDITED));
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn export_preserves_verified_native_word_notes_and_epub_navigation() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-footnote-roundtrip.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("notes.epub");
    let root = dir.path().join("project");
    std::fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Notes", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let imported = document_engine::ingest_file(&source).unwrap();
    let notes = imported
        .translation_units()
        .filter(|p| p.source.epub_footnote)
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].original_text.contains("clarification"));
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let (main, note) = (
        chapter
            .paragraphs
            .iter()
            .find(|p| p.source.contains("old pier"))
            .unwrap(),
        chapter
            .paragraphs
            .iter()
            .find(|p| p.source.contains("clarification"))
            .unwrap(),
    );
    let reference = imported
        .translation_units()
        .find(|p| p.original_text.contains("old pier"))
        .unwrap();
    let pair = reference.source.epub_note_references.as_slice();
    assert_eq!(pair.len(), 1);
    assert_eq!(pair[0].marker_id, "m2");
    assert_eq!(pair[0].label, "1");
    assert_eq!(
        Some(&pair[0].target_block_id),
        notes[0].source.block_id.as_ref()
    );
    let wrong = "ساحلِ قدیمی<m1><m2>2</m2></m1>، یک سطر معمولی.";
    assert!(matches!(
        service.apply_manual_translation_edit(
            &project,
            0,
            &main.paragraph_id,
            wrong,
            None,
            &mut sink
        ),
        Err(project_engine::application::ApplicationError::EditStructureConflict)
    ));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        chapter
    );
    let main_body = "ساحلِ قدیمی، یک سطر معمولی<m1><m2>1</m2></m1>.";
    let note_body = "توضیحِ ثبت‌شده. <m1>بازگشت</m1>";
    for (p, body) in [(main, main_body), (note, note_body)] {
        service
            .apply_manual_translation_edit(&project, 0, &p.paragraph_id, body, None, &mut sink)
            .unwrap();
    }
    let plain = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let toc = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    assert!(!plain.epub_footnotes_as_text && !toc.epub_footnotes_as_text);
    assert!(!epub.epub_footnotes_as_text);
    for out in [&plain, &toc] {
        let path = project.layout.export_dir.join(&out.relative_path);
        let word = document_engine::ingest_file(&path).unwrap();
        let reread = word.translation_units().collect::<Vec<_>>();
        let i = reread
            .iter()
            .position(|p| p.original_text == "ساحلِ قدیمی، یک سطر معمولی1.")
            .unwrap();
        assert_eq!(reread[i + 1].original_text, "توضیحِ ثبت‌شده. بازگشت");
        assert!(reread[i + 1].source.docx_footnote);
        assert_eq!(
            reread[i + 1].source.resource.as_deref(),
            Some("word/footnotes.xml")
        );
        assert!(reread.iter().all(|p| !p.original_text.contains("TOC")));
    }
    let edition =
        document_engine::ingest_file(project.layout.export_dir.join(&epub.relative_path)).unwrap();
    assert!(edition
        .translation_units()
        .any(|p| p.source.epub_footnote && p.original_text == note_body));
    assert!(edition
        .translation_units()
        .any(|p| p.original_text == main_body
            && p.source
                .epub_note_references
                .as_slice()
                .first()
                .is_some_and(|r| r.label == "1")));
    let reopened = ApplicationService::open_project(&root).unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(preview.matches("role=\"doc-noteref\"").count(), 1);
    assert_eq!(preview.matches("role=\"doc-footnote\"").count(), 1);
    assert_eq!(preview.matches("role=\"doc-backlink\"").count(), 1);
    assert!(preview.contains("ساحلِ قدیمی، یک سطر معمولی<sup><a "));
    assert!(preview.contains(">1</a></sup>."));
    assert!(preview.contains("توضیحِ ثبت‌شده. بازگشت"));
    assert!(!preview.contains("href=\"#note-one\""));
    assert!(!preview.contains("href=\"#ref-one\""));
    let print = service
        .render_book_preview_html_with_profile(
            &reopened,
            Some(document_engine::BookPrintProfile::CompactPaperback),
        )
        .unwrap();
    assert!(!print.contains("doc-noteref") && !print.contains("doc-backlink"));
    let snapshot = service.snapshot(&reopened).unwrap();
    assert!(snapshot.exports.iter().all(|p| !p.epub_footnotes_as_text));
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn export_keeps_unverified_footnote_as_plain_text_with_a_persistent_notice() {
    // Same owned source as cycle14-footnote-roundtrip.epub except its inline
    // hyperlink deliberately has no typed noteref role.
    const S: &[u8] = include_bytes!("fixtures/cycle14-unverified-footnote.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("unverified.epub");
    std::fs::write(&source, S).unwrap();
    let root = dir.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Notes", None, &mut sink).unwrap();
    let original = document_engine::ingest_file(&source).unwrap();
    assert!(original.translation_units().any(|u| u.source.epub_footnote));
    assert!(original
        .translation_units()
        .all(|u| u.source.epub_note_references.is_empty()));
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let docx = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    assert!(docx.epub_footnotes_as_text);
    let reparsed =
        document_engine::ingest_file(project.layout.export_dir.join(&docx.relative_path)).unwrap();
    assert!(reparsed
        .translation_units()
        .any(|u| u.original_text.contains("A recorded clarification.") && !u.source.docx_footnote));
    assert!(reparsed
        .translation_units()
        .all(|u| u.source.resource.as_deref() != Some("word/footnotes.xml")));
    let reopened = ApplicationService::open_project(&root).unwrap();
    assert!(service
        .snapshot(&reopened)
        .unwrap()
        .exports
        .iter()
        .any(|e| e.epub_footnotes_as_text));
    assert_eq!(std::fs::read(source).unwrap(), S);
}

#[test]
fn saved_book_preview_places_verified_local_figure_with_the_edited_caption() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-captioned-figure.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("figures.epub");
    std::fs::write(&source, SOURCE).unwrap();
    let root = dir.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Figures", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let caption = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("نمای مسیرِ باغ"))
        .unwrap();
    let translated = "<m1>نقشهٔ ویرایش‌شدهٔ باغ</m1>";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &caption.paragraph_id,
            translated,
            None,
            &mut sink,
        )
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();

    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(preview.matches("<figure class=\"book-figure\">").count(), 1);
    assert_eq!(preview.matches("src=\"data:image/png;base64,").count(), 1);
    assert!(preview.contains("img-src data:;"));
    assert!(preview.contains("alt=\"نقشهٔ «باغ» &amp; مسیر\" width=\"320\" height=\"180\""));
    assert!(preview.contains(&format!(
        "<figcaption data-block-id=\"{}\">",
        caption.paragraph_id
    )));
    assert!(preview.contains("<em>نقشهٔ ویرایش‌شدهٔ باغ</em></bdi></figcaption></figure>"));
    let before = preview.find("Before the map.").unwrap();
    let image = preview.find("<figure").unwrap();
    let after = preview.find("After the map.").unwrap();
    assert!(before < image && image < after);
    assert!(!preview.contains("pixel.png"));

    for (profile, limit) in [
        (document_engine::BookPrintProfile::CompactPaperback, 72),
        (document_engine::BookPrintProfile::LargeReading, 88),
    ] {
        let print = service
            .render_book_preview_html_with_profile(&reopened, Some(profile))
            .unwrap();
        assert_eq!(print.matches("<figure class=\"book-figure\">").count(), 1);
        assert!(print.contains("img-src data:;"));
        assert!(print.contains(&format!("max-height: {limit}mm")));
        assert!(print.contains(".book-figure { break-inside: avoid-page; }"));
        assert!(print.contains("alt=\"نقشهٔ «باغ» &amp; مسیر\" width=\"320\" height=\"180\""));
        assert!(print.contains(&format!(
            "<figcaption data-block-id=\"{}\">",
            caption.paragraph_id
        )));
        assert!(print.contains("<em>نقشهٔ ویرایش‌شدهٔ باغ</em></bdi></figcaption></figure>"));
        assert!(!print.contains("doc-noteref") && !print.contains("doc-backlink"));
    }
    let epub = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let edition =
        document_engine::ingest_file(project.layout.export_dir.join(epub.relative_path)).unwrap();
    assert!(edition
        .translation_units()
        .any(|u| u.original_text == translated));
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn product_word_figure_and_footnote_survive_generated_word_reimport() {
    roundtrip_product_word_figure(
        include_bytes!("fixtures/cycle14-captioned-figure.epub"),
        "image/png",
    );
}

#[test]
fn product_jpeg_figure_survives_reading_paper_word_and_epub() {
    roundtrip_product_word_figure(
        include_bytes!("fixtures/cycle14-captioned-jpeg.epub"),
        "image/jpeg",
    );
}

fn roundtrip_product_word_figure(source_bytes: &[u8], mime: &str) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("figures.epub");
    std::fs::write(&source, source_bytes).unwrap();
    let root = dir.path().join("book");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Figures", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let caption = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("نمای مسیرِ باغ"))
        .unwrap();
    let edited = "نقشهٔ ویرایش‌شدهٔ باغ";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &caption.paragraph_id,
            &format!("<m1>{edited}</m1>"),
            None,
            &mut sink,
        )
        .unwrap();
    let plain = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let toc = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let profile = document_engine::BookPrintProfile::CompactPaperback;
    for paper in [
        None,
        Some(profile),
        Some(document_engine::BookPrintProfile::LargeReading),
    ] {
        let local = service
            .render_book_preview_html_with_profile(&project, paper)
            .unwrap();
        assert!(local.contains(&format!("src=\"data:{mime};base64,")));
        assert!(local.contains(&format!("<em>{edited}</em>")));
    }
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let epub_path = project.layout.export_dir.join(&epub.relative_path);
    let ebook = document_engine::ingest_file(&epub_path).unwrap();
    let epub_caption = ebook
        .translation_units()
        .find(|u| !u.source.epub_caption_dom_path.is_empty())
        .unwrap();
    let rebound = document_engine::epub_figures::read_preview_figures(
        &std::fs::read(epub_path).unwrap(),
        &[document_engine::epub_figures::FigureCaption {
            id: "epub",
            resource: epub_caption.source.resource.as_deref().unwrap(),
            dom_path: &epub_caption.source.epub_caption_dom_path,
            marked_source: &epub_caption.original_text,
        }],
    );
    assert_eq!(epub_caption.original_text, format!("<m1>{edited}</m1>"));
    let source_doc = document_engine::ingest_file(&source).unwrap();
    let origin = source_doc
        .translation_units()
        .find(|u| !u.source.epub_caption_dom_path.is_empty())
        .unwrap();
    let original_figure = document_engine::epub_figures::read_preview_figures(
        source_bytes,
        &[document_engine::epub_figures::FigureCaption {
            id: "original",
            resource: origin.source.resource.as_deref().unwrap(),
            dom_path: &origin.source.epub_caption_dom_path,
            marked_source: &origin.original_text,
        }],
    );
    let original_figure = &original_figure["original"];
    assert_eq!(rebound["epub"].bytes(), original_figure.bytes());
    assert_eq!(rebound["epub"].alt(), original_figure.alt());
    for (n, record) in [&plain, &toc].into_iter().enumerate() {
        assert!(!record.epub_footnotes_as_text);
        let path = project.layout.export_dir.join(&record.relative_path);
        let imported = document_engine::ingest_file(&path).unwrap();
        assert_eq!(
            imported
                .translation_units()
                .filter(|u| u.source.docx_footnote)
                .count(),
            1
        );
        let paragraphs = imported.translation_units().collect::<Vec<_>>();
        let i = paragraphs
            .iter()
            .position(|u| u.source.docx_figure_caption)
            .unwrap();
        assert_eq!(paragraphs[i].original_text, edited);
        assert!(paragraphs[i - 1].original_text.contains("Before the map."));
        assert!(paragraphs[i + 1].original_text.contains("After the map."));
        let index = paragraphs[i].source.paragraph.unwrap();
        let package = std::fs::read(&path).unwrap();
        let figures = document_engine::docx::read_preview_figures(&package, &[(index, "reopened")]);
        assert_eq!(figures.len(), 1);
        assert_eq!(figures["reopened"].bytes(), original_figure.bytes());
        assert_eq!(figures["reopened"].dimensions(), (320, 180));
        assert_eq!(figures["reopened"].alt(), "نقشهٔ «باغ» & مسیر");
        assert!(document_engine::docx::read_preview_figures(
            &package,
            &[(index + 1, "not-caption")]
        )
        .is_empty());
        // User-facing project reopening path, not just package inspection.
        let word_root = dir.path().join(format!("word-book-{n}"));
        let word_project =
            ApplicationService::create_project(&word_root, "Word Figures", None, &mut sink)
                .unwrap();
        service
            .import_book(&word_project, &path, &mut sink)
            .unwrap();
        run_analysis(&word_project);
        start_echo_translation(&word_project, None);
        let out = service.render_book_preview_html(&word_project).unwrap();
        assert_eq!(out.matches("<figure class=\"book-figure\">").count(), 1);
        assert!(out.contains("alt=\"نقشهٔ «باغ» &amp; مسیر\" width=\"320\" height=\"180\""));
        assert!(out.contains(edited));
        assert!(out.contains(&format!("src=\"data:{mime};base64,")));
        let word_copy = service
            .export_project_as(&word_project, "docx", &mut sink)
            .unwrap();
        let copy_path = word_project.layout.export_dir.join(word_copy.relative_path);
        let copy_text = document_engine::ingest_file(&copy_path).unwrap();
        let copy_caption = copy_text
            .translation_units()
            .find(|u| u.source.docx_figure_caption)
            .unwrap();
        let reopened_copy = document_engine::docx::read_preview_figures(
            &std::fs::read(&copy_path).unwrap(),
            &[(copy_caption.source.paragraph.unwrap(), "copy")],
        );
        assert_eq!(reopened_copy["copy"].bytes(), original_figure.bytes());
        assert_eq!(copy_caption.original_text, edited);
    }
    assert_eq!(std::fs::read(source).unwrap(), source_bytes);
}

#[test]
fn export_preserves_consecutive_decimal_footnotes_across_the_digit_boundary() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-sequential-footnotes.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("notes.epub");
    let root = dir.path().join("project");
    std::fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Larger notes", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let cases = [
        (
            "Near the old pier",
            "A recorded clarification.",
            "کنارِ اسکله<m1><m2>98</m2></m1>، یک سطر معمولی.",
            "کنارِ اسکله98، یک سطر معمولی.",
            "پاورقیِ ثبت‌شدهٔ اول.",
        ),
        (
            "Under the wooden steps",
            "A second clarification.",
            "پایِ پله‌های چوبی<m1><m2>99</m2></m1>، سکوت برمی‌گردد.",
            "پایِ پله‌های چوبی99، سکوت برمی‌گردد.",
            "پاورقیِ ثبت‌شدهٔ دوم.",
        ),
        (
            "Through the garden gate",
            "A third clarification.",
            "از دروازهٔ باغ<m1><m2>100</m2></m1>، روز شروع می‌شود.",
            "از دروازهٔ باغ100، روز شروع می‌شود.",
            "پاورقیِ ثبت‌شدهٔ سوم.",
        ),
    ];
    for (prose, note, translated, _, explanation) in cases {
        let find = |name| {
            &chapter
                .paragraphs
                .iter()
                .find(|p| p.source.contains(name))
                .unwrap()
                .paragraph_id
        };
        service
            .apply_manual_translation_edit(&project, 0, find(prose), translated, None, &mut sink)
            .unwrap();
        service
            .apply_manual_translation_edit(
                &project,
                0,
                find(note),
                &format!("{explanation} <m1>بازگشت</m1>"),
                None,
                &mut sink,
            )
            .unwrap();
    }
    let project = ApplicationService::open_project(&root).unwrap();
    let plain = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let contents = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    for record in [plain, contents] {
        assert!(!record.epub_footnotes_as_text);
        let path = project.layout.export_dir.join(record.relative_path);
        let doc = document_engine::ingest_file(path).unwrap();
        let paragraphs = doc.translation_units().collect::<Vec<_>>();
        let mut last = 0;
        for (_, _, _, exact, body) in cases {
            let at = paragraphs
                .iter()
                .position(|u| u.original_text == exact)
                .unwrap();
            assert!(at >= last);
            last = at + 2;
            assert_eq!(paragraphs[at + 1].original_text, format!("{body} بازگشت"));
            assert!(paragraphs[at + 1].source.docx_footnote);
        }
    }
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let published =
        document_engine::ingest_file(project.layout.export_dir.join(epub.relative_path)).unwrap();
    for (_, _, translated, _, _) in cases {
        assert!(published
            .translation_units()
            .any(|u| u.original_text == translated));
    }
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn word_and_paper_preserve_a_bounded_progressive_jpeg_and_its_edited_caption() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-progressive-figure.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("figures.epub");
    let root = dir.path().join("book");
    std::fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Figure limits", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let caption = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("نمای مسیرِ باغ"))
        .unwrap();
    let text = "شرح فارسیِ ویرایش‌شده";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &caption.paragraph_id,
            &format!("<m1>{text}</m1>"),
            None,
            &mut sink,
        )
        .unwrap();
    let plain = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let toc = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    for profile in [
        None,
        Some(document_engine::BookPrintProfile::CompactPaperback),
        Some(document_engine::BookPrintProfile::LargeReading),
    ] {
        let preview = service
            .render_book_preview_html_with_profile(&project, profile)
            .unwrap();
        assert_eq!(preview.matches("data:image/jpeg;base64,").count(), 1);
        assert!(preview.contains(text));
    }
    for word in [&plain, &toc] {
        assert_eq!(word.epub_figures_omitted, 0);
        assert!(!word.epub_footnotes_as_text);
        let path = project.layout.export_dir.join(&word.relative_path);
        let output = document_engine::ingest_file(&path).unwrap();
        assert!(output.translation_units().any(|u| u.original_text == text));
        assert!(output
            .translation_units()
            .any(|u| u.source.docx_figure_caption && u.original_text == text));
    }
    assert_eq!(epub.epub_figures_omitted, 0);
    let output =
        document_engine::ingest_file(project.layout.export_dir.join(epub.relative_path)).unwrap();
    assert!(output
        .translation_units()
        .any(|u| u.original_text == format!("<m1>{text}</m1>")));
    let reopened = ApplicationService::open_project(&root).unwrap();
    let snapshot = service.snapshot(&reopened).unwrap();
    assert_eq!(
        snapshot
            .exports
            .iter()
            .filter(|e| e.format == "docx" && e.epub_figures_omitted == 0)
            .count(),
        2
    );
    assert!(snapshot
        .exports
        .iter()
        .any(|e| e.format == "epub" && e.epub_figures_omitted == 0));
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn word_retains_caption_and_reports_an_omitted_epub_image_in_reopened_status() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-oriented-progressive-figure.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("figures.epub");
    let root = dir.path().join("book");
    std::fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Figure limits", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let caption = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("نمای مسیرِ باغ"))
        .unwrap();
    let text = "شرح فارسیِ ویرایش‌شده";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &caption.paragraph_id,
            &format!("<m1>{text}</m1>"),
            None,
            &mut sink,
        )
        .unwrap();
    let plain = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let toc = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    for word in [&plain, &toc] {
        assert_eq!(word.epub_figures_omitted, 1);
        assert!(!word.epub_footnotes_as_text);
        let path = project.layout.export_dir.join(&word.relative_path);
        let output = document_engine::ingest_file(&path).unwrap();
        assert!(output.translation_units().any(|u| u.original_text == text));
        assert!(output
            .translation_units()
            .all(|u| !u.source.docx_figure_caption));
    }
    assert_eq!(epub.epub_figures_omitted, 0);
    let output =
        document_engine::ingest_file(project.layout.export_dir.join(epub.relative_path)).unwrap();
    assert!(output
        .translation_units()
        .any(|u| u.original_text == format!("<m1>{text}</m1>")));
    let reopened = ApplicationService::open_project(&root).unwrap();
    let snapshot = service.snapshot(&reopened).unwrap();
    assert_eq!(
        snapshot
            .exports
            .iter()
            .filter(|e| e.format == "docx" && e.epub_figures_omitted == 1)
            .count(),
        2
    );
    assert!(snapshot
        .exports
        .iter()
        .any(|e| e.format == "epub" && e.epub_figures_omitted == 0));
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn cross_document_epub_note_protects_the_marker_and_keeps_its_notes_section() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-cross-document-footnote.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("split-notes.epub");
    std::fs::write(&source, SOURCE).unwrap();
    let root = dir.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Separate notes", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let imported = document_engine::ingest_file(&source).unwrap();
    let original = imported
        .translation_units()
        .find(|p| p.original_text.contains("old pier"))
        .unwrap();
    let note = imported
        .translation_units()
        .find(|p| p.source.epub_footnote)
        .unwrap();
    assert_eq!(
        note.source.resource.as_deref(),
        Some("EPUB/Supplement/notes.xhtml")
    );
    assert_eq!(original.source.epub_note_references.len(), 1);
    let binding = &original.source.epub_note_references[0];
    assert_eq!(binding.marker_id, "m2");
    assert_eq!(
        binding.target_resource.as_deref(),
        note.source.resource.as_deref()
    );
    assert_eq!(binding.label, "1");
    assert_eq!(binding.return_marker_id.as_deref(), Some("m1"));
    assert_eq!(
        Some(&binding.target_block_id),
        note.source.block_id.as_ref()
    );
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let p = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("old pier"))
        .unwrap();
    let captioned = "کنارِ بندر<m1><m2>1</m2></m1>، آن روز آرام بود.";
    assert!(matches!(
        service.apply_manual_translation_edit(
            &project,
            0,
            &p.paragraph_id,
            &captioned.replace(">1<", ">2<"),
            None,
            &mut sink
        ),
        Err(project_engine::application::ApplicationError::EditStructureConflict)
    ));
    service
        .apply_manual_translation_edit(&project, 0, &p.paragraph_id, captioned, None, &mut sink)
        .unwrap();
    let (notes_index, notes_id) = (1..imported.chapters.len())
        .find_map(|index| {
            let chapter = service.get_translated_chapter(&project, index).unwrap();
            chapter
                .paragraphs
                .into_iter()
                .find(|p| p.source.contains("clarification"))
                .map(|p| (index, p.paragraph_id))
        })
        .unwrap();
    let saved_note = "توضیحِ ثبت‌شده در بخش یادداشت‌ها. <m1>بازگشت</m1>";
    service
        .apply_manual_translation_edit(
            &project,
            notes_index,
            &notes_id,
            saved_note,
            None,
            &mut sink,
        )
        .unwrap();

    let reopened = ApplicationService::open_project(&root).unwrap();
    let html = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(html.matches("role=\"doc-noteref\"").count(), 1);
    assert_eq!(html.matches("role=\"doc-footnote\"").count(), 1);
    assert_eq!(html.matches("role=\"doc-backlink\"").count(), 1);
    assert!(html.contains("توضیحِ ثبت‌شده در بخش یادداشت‌ها."));
    assert!(!html.contains("Supplement/notes.xhtml#") && !html.contains("../chapter.xhtml#"));
    let word = service
        .export_project_with_word_contents(&reopened, &mut sink)
        .unwrap();
    assert!(word.epub_footnotes_as_text);
    let word_doc =
        document_engine::ingest_file(reopened.layout.export_dir.join(word.relative_path)).unwrap();
    let paragraphs = word_doc.translation_units().collect::<Vec<_>>();
    let prose_at = paragraphs
        .iter()
        .position(|u| {
            document_engine::project_docx_local_note_markers(
                &u.original_text,
                &u.source.docx_local_note_anchors,
            )
            .is_some_and(|(visible, _)| visible.contains("کنارِ بندر1،"))
        })
        .unwrap();
    let note_at = paragraphs
        .iter()
        .position(|u| u.original_text.contains("توضیحِ ثبت‌شده"))
        .unwrap();
    assert!(note_at > prose_at + 1);
    assert!(!paragraphs[note_at].source.docx_footnote);

    let epub = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let edition =
        document_engine::ingest_file(reopened.layout.export_dir.join(epub.relative_path)).unwrap();
    assert!(edition
        .translation_units()
        .any(|u| u.original_text == saved_note && u.source.epub_footnote));
    assert!(edition
        .translation_units()
        .any(|u| u.original_text == captioned && u.source.epub_note_references.len() == 1));
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn mixed_epub_preserves_native_local_and_separate_in_flow_footnotes() {
    let dir = tempfile::tempdir().unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    for (name, fixture, native) in [
        (
            "mixed",
            include_bytes!("fixtures/cycle14-mixed-separate-footnotes.epub").as_slice(),
            true,
        ),
        (
            "unverified",
            include_bytes!("fixtures/cycle14-mixed-unverified-footnotes.epub").as_slice(),
            false,
        ),
    ] {
        let source = dir.path().join(format!("{name}.epub"));
        let root = dir.path().join(name);
        std::fs::write(&source, fixture).unwrap();
        let project =
            ApplicationService::create_project(&root, "Mixed EPUB notes", None, &mut sink).unwrap();
        service.import_book(&project, &source, &mut sink).unwrap();
        run_analysis(&project);
        start_echo_translation(&project, None);
        let reopened = ApplicationService::open_project(&root).unwrap();

        let plain = service
            .export_project_as(&reopened, "docx", &mut sink)
            .unwrap();
        let contents = service
            .export_project_with_word_contents(&reopened, &mut sink)
            .unwrap();
        for word in [plain, contents] {
            assert!(word.epub_footnotes_as_text);
            let d =
                document_engine::ingest_file(reopened.layout.export_dir.join(word.relative_path))
                    .unwrap();
            let paragraphs = d.translation_units().collect::<Vec<_>>();
            let local = paragraphs
                .iter()
                .find(|p| p.original_text.contains("A local recorded note."))
                .unwrap();
            let cross = paragraphs
                .iter()
                .find(|p| p.original_text.contains("A mapped clarification."))
                .unwrap();
            assert_eq!(local.source.docx_footnote, native);
            assert!(!cross.source.docx_footnote && !cross.source.docx_endnote);
            assert_eq!(
                paragraphs.iter().filter(|p| p.source.docx_footnote).count(),
                usize::from(native)
            );
            assert!(paragraphs
                .iter()
                .any(|p| p.original_text.contains("Under the wooden steps98")));
            assert!(paragraphs
                .iter()
                .any(|p| document_engine::project_docx_local_note_markers(
                    &p.original_text,
                    &p.source.docx_local_note_anchors
                )
                .is_some_and(|(visible, _)| visible.contains("Near the old pier1"))));
        }
        let status = service.snapshot(&reopened).unwrap();
        assert_eq!(
            status
                .exports
                .iter()
                .filter(|r| r.format == "docx" && r.epub_footnotes_as_text)
                .count(),
            2
        );

        let edition = service
            .export_project_as(&reopened, "epub", &mut sink)
            .unwrap();
        let rebuilt =
            document_engine::ingest_file(reopened.layout.export_dir.join(edition.relative_path))
                .unwrap();
        assert_eq!(
            rebuilt
                .translation_units()
                .filter(|p| p.source.epub_footnote)
                .count(),
            2
        );
        assert!(rebuilt.translation_units().any(|p| p
            .source
            .epub_note_references
            .iter()
            .any(|r| r.target_resource.as_deref() == Some("EPUB/Supplement/notes.xhtml"))));
        assert_eq!(std::fs::read(&source).unwrap(), fixture);
    }
}

#[test]
fn ordered_cross_document_epub_endnote_protects_the_label_without_relocating_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("endnotes.epub");
    let root = dir.path().join("project");
    let fixture = include_bytes!("fixtures/cycle14-ordered-epub-endnote.epub");
    std::fs::write(&source, fixture).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(&root, "Endnotes", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let source_paragraph = chapter
        .paragraphs
        .iter()
        .find(|p| p.source.contains("old pier"))
        .unwrap();
    let imported = document_engine::ingest_file(&source).unwrap();
    let citation = imported
        .translation_units()
        .find(|p| p.original_text.contains("old pier"))
        .unwrap();
    let [reference] = citation.source.epub_note_references.as_slice() else {
        panic!("one source-verified ordered endnote reference expected");
    };
    assert!(reference.endnote);
    assert_eq!(reference.return_marker_id.as_deref(), Some("m1"));
    assert_eq!(reference.label, "1");
    assert_eq!(
        reference.target_resource.as_deref(),
        Some("EPUB/Supplement/notes.xhtml")
    );
    assert!(matches!(
        service.apply_manual_translation_edit(
            &project,
            0,
            &source_paragraph.paragraph_id,
            "کنارِ بندر<m1><m2>2</m2></m1>، هوا آرام بود.",
            None,
            &mut sink
        ),
        Err(project_engine::application::ApplicationError::EditStructureConflict),
    ));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        chapter
    );
    let adjusted = "کنارِ بندر<m1><m2>1</m2></m1>، هوا آرام بود.";
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &source_paragraph.paragraph_id,
            adjusted,
            None,
            &mut sink,
        )
        .unwrap();
    let (index, id) = (0..5)
        .find_map(|index| {
            service
                .get_translated_chapter(&project, index)
                .ok()?
                .paragraphs
                .into_iter()
                .find(|p| p.source.contains("Recorded note."))
                .map(|p| (index, p.paragraph_id))
        })
        .unwrap();
    let edited_note = "این متن آزمایشیِ یادداشت پایان کتاب است. <m1>بازگشت</m1>";
    service
        .apply_manual_translation_edit(&project, index, &id, edited_note, None, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    for (paper, html) in [
        (false, preview),
        (
            true,
            service
                .render_book_preview_html_with_profile(
                    &reopened,
                    Some(document_engine::BookPrintProfile::CompactPaperback),
                )
                .unwrap(),
        ),
    ] {
        assert!(!html.contains(r#"role="doc-footnote""#));
        assert!(html.contains("این متن آزمایشیِ یادداشت پایان کتاب است."));
        assert_eq!(
            html.matches(r#"role="doc-noteref""#).count(),
            usize::from(!paper)
        );
        assert_eq!(
            html.matches(r#"role="doc-backlink""#).count(),
            usize::from(!paper)
        );
        assert_eq!(
            html.matches(r#"role="group" aria-label="یادداشت پایانی 1""#)
                .count(),
            usize::from(!paper)
        );
        if !paper {
            assert!(html.contains(r#"class="book-endnote-ordinal" aria-hidden="true">1.</bdi>"#));
            assert!(html.contains(r##"href="#book-note-body-"##));
            assert!(html.contains(r##"href="#book-note-ref-"##));
        }
    }
    let epub = service
        .export_project_as(&reopened, "epub", &mut sink)
        .unwrap();
    let epub_path = reopened.layout.export_dir.join(epub.relative_path);
    let manuscript = document_engine::ingest_file(&epub_path).unwrap();
    assert!(manuscript
        .translation_units()
        .any(|u| u.original_text == adjusted
            && u.source.epub_note_references.len() == 1
            && u.source.epub_note_references[0].endnote));
    assert!(manuscript
        .translation_units()
        .any(|u| u.original_text == edited_note && !u.source.epub_footnote));
    let word = service
        .export_project_with_word_contents(&reopened, &mut sink)
        .unwrap();
    assert!(!word.epub_footnotes_as_text);
    let word_path = reopened.layout.export_dir.join(word.relative_path);
    let word_docx = document_engine::ingest_file(&word_path).unwrap();
    assert!(word_docx.translation_units().any(|u| u
        .original_text
        .contains("این متن آزمایشیِ یادداشت پایان کتاب است.")
        && !u.source.docx_footnote));
    for toc in [false, true] {
        let input = if toc {
            word_path.clone()
        } else {
            let item = service
                .export_project_as(&reopened, "docx", &mut sink)
                .unwrap();
            reopened.layout.export_dir.join(item.relative_path)
        };
        let original = std::fs::read(&input).unwrap();
        let second_root = dir
            .path()
            .join(if toc { "return-toc" } else { "return-plain" });
        let second =
            ApplicationService::create_project(&second_root, "Returned Word", None, &mut sink)
                .unwrap();
        service.import_book(&second, &input, &mut sink).unwrap();
        run_analysis(&second);
        start_echo_translation(&second, None);
        let source = document_engine::ingest_file(&input).unwrap();
        assert_eq!(
            source
                .translation_units()
                .flat_map(|u| &u.source.docx_local_note_anchors)
                .count(),
            2
        );
        let find_unit = |sample: &str| {
            (0..source.chapter_count())
                .find_map(|index| {
                    let found = service
                        .get_translated_chapter(&second, index)
                        .ok()?
                        .paragraphs
                        .into_iter()
                        .find(|p| p.source.contains(sample))?;
                    Some((index, found.paragraph_id, found.translated))
                })
                .unwrap()
        };
        let (from_index, from_id, from_saved) = find_unit("کنارِ بندر");
        let (to_index, to_id, to_saved) = find_unit("این متن آزمایشیِ");
        assert!(from_saved.contains("<m1>1</m1>"));
        assert!(to_saved.contains("<m1>بازگشت</m1>"));
        assert!(service
            .get_editor_chapter_snapshot(&second, from_index)
            .unwrap()
            .protected_word_note_paragraph_ids
            .contains(&from_id));
        assert!(service
            .get_editor_chapter_snapshot(&second, to_index)
            .unwrap()
            .protected_word_note_paragraph_ids
            .contains(&to_id));
        let history_path = second_root.join("history/history.json");
        let history_before = std::fs::read(&history_path).unwrap();
        for bad in [
            "کنارِ بندر <m1>2</m1>، هوا آرام شد.",
            "کنارِ بندر 1، هوا آرام شد.",
        ] {
            let error = service
                .apply_manual_translation_edit(&second, from_index, &from_id, bad, None, &mut sink)
                .unwrap_err();
            assert!(matches!(
                error,
                project_engine::application::ApplicationError::WordNoteStructureConflict
            ));
            assert_eq!(error.code(), "edit_structure_conflict");
            assert!(error.to_string().contains("protected Word note"));
            assert_eq!(std::fs::read(&history_path).unwrap(), history_before);
        }
        let cite_edit = "در مقدمه 1 آمده بود. کنارِ بندر <m1>1</m1> را دیدم و دوباره 1 آمد.";
        let note_edit = "این متنِ تازه و دقیقِ یادداشت پایان کتاب است. <m1>بازگشت به بخش اول</m1>";
        service
            .apply_manual_translation_edit(
                &second, from_index, &from_id, cite_edit, None, &mut sink,
            )
            .unwrap();
        service
            .apply_manual_translation_edit(&second, to_index, &to_id, note_edit, None, &mut sink)
            .unwrap();
        let second = ApplicationService::open_project(&second_root).unwrap();
        let preview = service.render_book_preview_html(&second).unwrap();
        assert_eq!(preview.matches(r#"role="doc-noteref""#).count(), 1);
        assert_eq!(preview.matches(r#"role="doc-backlink""#).count(), 1);
        assert!(preview.contains("این متنِ تازه و دقیقِ یادداشت پایان کتاب است."));
        assert!(!preview.contains("&lt;m1&gt;"));
        let regenerated = if toc {
            service.export_project_with_word_contents(&second, &mut sink)
        } else {
            service.export_project_as(&second, "docx", &mut sink)
        }
        .unwrap();
        let final_book =
            document_engine::ingest_file(second.layout.export_dir.join(regenerated.relative_path))
                .unwrap();
        assert!(final_book
            .translation_units()
            .any(|u| u.original_text == cite_edit
                && u.source.docx_local_note_anchors[0]
                    .citation_label
                    .as_deref()
                    == Some("1")));
        assert!(final_book
            .translation_units()
            .any(|u| u.original_text == note_edit
                && u.source.docx_local_note_anchors[0].citation_label.is_none()));
        assert_eq!(std::fs::read(&input).unwrap(), original);
    }
    assert_eq!(std::fs::read(source).unwrap(), fixture);
}

#[test]
fn matching_epub_head_title_does_not_create_a_phantom_print_or_word_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("endnotes.epub");
    let fixture = include_bytes!("fixtures/cycle14-ordered-epub-endnote.epub");
    std::fs::write(&source, fixture).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let root = dir.path().join("project");
    let project =
        ApplicationService::create_project(&root, "Head and body", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let ebook = document_engine::ingest_file(&source).unwrap();
    assert_eq!(ebook.chapters.len(), 3); // Existing editor IDs/indices are intentionally retained.
    let [metadata_title] = ebook.chapters[1].scenes[0].paragraphs.as_slice() else {
        panic!("one existing head-only editor entry expected");
    };
    assert_eq!(
        metadata_title.source.epub_head_title_duplicates,
        ebook.chapters[2].source.block_id
    );
    let baseline = service.get_translated_chapter(&project, 1).unwrap();
    let real = service.get_translated_chapter(&project, 2).unwrap();
    let assert_previews = |project: &project_engine::application::Project, total: usize| {
        let local = service.render_book_preview_html(project).unwrap();
        let paper = service
            .render_book_preview_html_with_profile(
                project,
                Some(document_engine::BookPrintProfile::CompactPaperback),
            )
            .unwrap();
        for html in [&local, &paper] {
            assert_eq!(
                html.matches("><bdi dir=\"auto\" lang=\"fa-IR\">Notes</bdi></h2>")
                    .count(),
                total
            );
        }
        assert_eq!(local.matches(r#"role="doc-noteref""#).count(), 1);
    };
    assert_previews(&project, 1);
    let output = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let regenerated =
        document_engine::ingest_file(project.layout.export_dir.join(output.relative_path)).unwrap();
    assert_eq!(
        regenerated
            .chapters
            .iter()
            .filter(|c| c.title == "Notes")
            .count(),
        1
    );

    // Explicit editor intent wins, even on a later change back to the original text.
    for text in ["این عنوان مرورگر را عمداً ویرایش کردم.", "Notes"] {
        service
            .apply_manual_translation_edit(
                &project,
                1,
                &baseline.paragraphs[0].paragraph_id,
                text,
                None,
                &mut sink,
            )
            .unwrap();
        let reopened = ApplicationService::open_project(&root).unwrap();
        assert_previews(&reopened, 2);
        let saved = service.get_translated_chapter(&reopened, 1).unwrap();
        assert_eq!(saved.chapter_id, baseline.chapter_id);
        assert_eq!(saved.paragraphs[0].translated, text);
        assert_eq!(service.get_translated_chapter(&reopened, 2).unwrap(), real);
        let revised_ed = service
            .export_project_as(&reopened, "epub", &mut sink)
            .unwrap();
        let reloaded_epub =
            document_engine::ingest_file(reopened.layout.export_dir.join(revised_ed.relative_path))
                .unwrap();
        assert!(reloaded_epub
            .translation_units()
            .any(|u| u.original_text == text));
    }
    assert_eq!(std::fs::read(&source).unwrap(), fixture);
}

#[test]
fn generated_writer_resave_retains_explicit_footnote_placement_and_both_native_stories() {
    use document_engine::models::DocxFootnotePlacement;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("writer-reopened.docx");
    // Sanitized rights-safe fixture from an actual LibreOffice Writer resave.
    let fixture = include_bytes!("fixtures/cycle14-writer-resaved-footnote-placement.docx");
    std::fs::write(&source, fixture).unwrap();
    let verify = |path: &std::path::Path| {
        let word = document_engine::ingest_file(path).unwrap();
        let marks = word
            .translation_units()
            .flat_map(|p| &p.source.docx_native_footnote_marks)
            .collect::<Vec<_>>();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].label, "7");
        assert_eq!(
            marks[0].footnote_placement,
            Some(DocxFootnotePlacement::SectionEnd)
        );
        assert!(word
            .translation_units()
            .any(|u| u.source.docx_footnote && u.original_text.contains("توضیحِ ثبت‌شده")));
        assert!(word.translation_units().any(|u| u.source.docx_endnote
            && u.original_text
                == "98. نخستین ویرایش با نیم‌فاصله\n\nبعد از دو سطرِ نرم\n\nبندِ تازهٔ یادداشت"));
    };
    verify(&source);
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        dir.path().join("project"),
        "Writer placement QA",
        None,
        &mut sink,
    )
    .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    for output in [
        service.export_project(&project, &mut sink).unwrap(),
        service
            .export_project_with_word_contents(&project, &mut sink)
            .unwrap(),
    ] {
        assert!(!output.docx_endnotes_as_text && !output.docx_footnotes_as_text);
        verify(&project.layout.export_dir.join(output.relative_path));
    }
    assert_eq!(std::fs::read(&source).unwrap(), fixture);
}

#[test]
fn resupplied_generated_word_keeps_mixed_notes_after_edit_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("mixed.docx");
    let fixture = include_bytes!("fixtures/cycle14-mixed-word-stories.docx");
    std::fs::write(&source, fixture).unwrap();
    let parsed = document_engine::ingest_file(&source).unwrap();
    let last = parsed.chapters.last().unwrap();
    assert_eq!(last.title, "یادداشت‌های پایانی");
    let [endnote] = last.scenes[0].paragraphs.as_slice() else {
        panic!("one checked endnote expected");
    };
    assert_eq!(endnote.original_text, "98. متنِ ثبت‌شدهٔ یادداشتِ پایان کتاب.");
    assert!(endnote.source.docx_endnote && !endnote.source.docx_footnote);
    assert_eq!(
        endnote.source.resource.as_deref(),
        Some("word/endnotes.xml")
    );
    let prose = parsed
        .translation_units()
        .find(|p| p.original_text.contains("در همان سطر"))
        .unwrap();
    assert!(prose.original_text.contains("1 در همان سطر 98"));
    let [end_mark] = prose.source.docx_native_endnote_marks.as_slice() else {
        panic!("one checked native endnote citation expected");
    };
    assert_eq!(
        prose.original_text.get(end_mark.start..end_mark.end),
        Some("98")
    );
    let [mark] = prose.source.docx_native_footnote_marks.as_slice() else {
        panic!("one checked native citation expected");
    };
    assert_eq!(prose.original_text.get(mark.start..mark.end), Some("1"));
    assert!(prose.original_text[mark.end..]
        .trim_start()
        .starts_with("در همان سطر"));
    assert_eq!(
        parsed
            .translation_units()
            .filter(|p| p.source.docx_footnote)
            .count(),
        1
    );
    let root = dir.path().join("project");
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(&root, "Mixed Word notes", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let index = last.index;
    let chapter = service.get_translated_chapter(&project, index).unwrap();
    let edited = "98. متن یادداشتِ پایان کتاب را ویرایش کردم.";
    service
        .apply_manual_translation_edit(
            &project,
            index,
            &chapter.paragraphs[0].paragraph_id,
            edited,
            None,
            &mut sink,
        )
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    assert_eq!(
        service
            .get_translated_chapter(&reopened, index)
            .unwrap()
            .paragraphs[0]
            .translated,
        edited
    );
    let first = service.get_translated_chapter(&reopened, 0).unwrap();
    let footnote = first
        .paragraphs
        .iter()
        .find(|p| p.translated.contains("توضیحِ ثبت‌شده"))
        .unwrap();
    let edited_footnote = "پاورقیِ ویرایش‌شده، «نیم‌فاصله» و یادداشت.";
    service
        .apply_manual_translation_edit(
            &reopened,
            0,
            &footnote.paragraph_id,
            edited_footnote,
            None,
            &mut sink,
        )
        .unwrap();
    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(preview.matches(r#"role="doc-noteref""#).count(), 2);
    assert_eq!(preview.matches(r#"role="doc-backlink""#).count(), 2);
    assert!(preview.contains(r#"aria-label="یادداشت پایانی 98""#));
    assert!(preview.contains("متن یادداشتِ پایان کتاب را ویرایش کردم."));
    assert!(!preview.contains(r#"class="book-endnote-ordinal""#));
    let paper = service
        .render_book_preview_html_with_profile(
            &reopened,
            Some(document_engine::BookPrintProfile::CompactPaperback),
        )
        .unwrap();
    assert!(paper.contains("متن یادداشتِ پایان کتاب را ویرایش کردم."));
    assert!(!paper.contains(r#"role="doc-noteref""#));
    assert!(!paper.contains(r#"role="doc-backlink""#));
    let copy = service
        .export_project_with_word_contents(&reopened, &mut sink)
        .unwrap();
    assert!(!copy.docx_endnotes_as_text);
    assert!(!copy.docx_footnotes_as_text);
    let plain = service.export_project(&reopened, &mut sink).unwrap();
    assert!(!plain.docx_endnotes_as_text && !plain.docx_footnotes_as_text);
    let plain_docx =
        document_engine::ingest_file(reopened.layout.export_dir.join(&plain.relative_path))
            .unwrap();
    assert!(plain_docx
        .translation_units()
        .any(|p| p.original_text == edited_footnote && p.source.docx_footnote));
    assert!(plain_docx
        .translation_units()
        .any(|p| p.original_text == edited && p.source.docx_endnote));
    let waited = ApplicationService::open_project(&root).unwrap();
    let snapshot = service.snapshot(&waited).unwrap();
    assert!(snapshot
        .exports
        .iter()
        .any(|e| e.format == "docx" && !e.docx_endnotes_as_text && !e.docx_footnotes_as_text));
    let export =
        document_engine::ingest_file(reopened.layout.export_dir.join(&copy.relative_path)).unwrap();
    let after = export
        .translation_units()
        .find(|p| p.original_text == edited)
        .unwrap();
    assert!(after.source.docx_endnote);
    let rendered_citation = export
        .translation_units()
        .find(|p| p.original_text.contains("در همان سطر"))
        .unwrap();
    assert_eq!(rendered_citation.source.docx_native_footnote_marks.len(), 1);
    assert_eq!(rendered_citation.source.docx_native_endnote_marks.len(), 1);
    assert_eq!(
        rendered_citation.source.docx_native_footnote_marks[0].label,
        "1"
    );
    assert_eq!(
        rendered_citation.source.docx_native_endnote_marks[0].label,
        "98"
    );
    let footnote = export
        .translation_units()
        .find(|p| p.original_text == edited_footnote)
        .unwrap();
    assert!(footnote.source.docx_footnote);
    let native_path = reopened.layout.export_dir.join(&copy.relative_path);
    let native_bytes = std::fs::read(&native_path).unwrap();

    // A changed endnote ordinal cannot justify a second native story.
    // Its visible text remains and the independent valid footnote stays native.
    let mismatch = "99. متن یادداشتِ پایان کتاب را ویرایش کردم.";
    service
        .apply_manual_translation_edit(
            &reopened,
            index,
            &chapter.paragraphs[0].paragraph_id,
            mismatch,
            None,
            &mut sink,
        )
        .unwrap();
    let visible = service
        .export_project_with_word_contents(&reopened, &mut sink)
        .unwrap();
    assert!(visible.docx_endnotes_as_text && !visible.docx_footnotes_as_text);
    let fallback_word =
        document_engine::ingest_file(reopened.layout.export_dir.join(&visible.relative_path))
            .unwrap();
    assert!(fallback_word
        .translation_units()
        .any(|p| p.original_text == mismatch && !p.source.docx_endnote));
    assert!(fallback_word
        .translation_units()
        .any(|p| p.original_text == edited_footnote && p.source.docx_footnote));
    service
        .apply_manual_translation_edit(
            &reopened,
            index,
            &chapter.paragraphs[0].paragraph_id,
            edited,
            None,
            &mut sink,
        )
        .unwrap();

    // A plausible repeated number after editing is not source authority.
    let citation = first
        .paragraphs
        .iter()
        .find(|p| p.translated.contains("در همان سطر"))
        .unwrap();
    let revised_citation = format!("1 {} و دوباره 1", citation.translated);
    service
        .apply_manual_translation_edit(
            &reopened,
            0,
            &citation.paragraph_id,
            &revised_citation,
            None,
            &mut sink,
        )
        .unwrap();
    let fallback = service
        .export_project_with_word_contents(&reopened, &mut sink)
        .unwrap();
    assert!(fallback.docx_endnotes_as_text && fallback.docx_footnotes_as_text);
    let next =
        document_engine::ingest_file(reopened.layout.export_dir.join(fallback.relative_path))
            .unwrap();
    assert!(next
        .translation_units()
        .any(|u| u.original_text == revised_citation));
    assert!(next
        .translation_units()
        .any(|u| u.original_text == edited_footnote && !u.source.docx_footnote));
    let after_citation_edit = service.render_book_preview_html(&reopened).unwrap();
    assert!(!after_citation_edit.contains(r#"role="doc-noteref""#));
    assert!(after_citation_edit.contains(edited.replace("98. ", "").as_str()));
    service
        .apply_manual_translation_edit(
            &reopened,
            0,
            &citation.paragraph_id,
            &citation.source,
            None,
            &mut sink,
        )
        .unwrap();
    let renumbered = "۹۹. کاربر عنوان این یادداشت را تغییر داده است.";
    service
        .apply_manual_translation_edit(
            &reopened,
            index,
            &chapter.paragraphs[0].paragraph_id,
            renumbered,
            None,
            &mut sink,
        )
        .unwrap();
    let after_body_change = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(
        after_body_change.matches(r#"role="doc-noteref""#).count(),
        1
    );
    assert!(!after_body_change.contains(r#"aria-label="یادداشت پایانی 98""#));
    assert!(after_body_change.contains("کاربر عنوان این یادداشت را تغییر داده است."));
    assert_eq!(std::fs::read(&native_path).unwrap(), native_bytes);
    assert_eq!(std::fs::read(&source).unwrap(), fixture);
}

#[test]
fn recovered_multiline_word_endnotes_keep_their_own_editor_records_and_visible_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("multiline-word.docx");
    let fixture = include_bytes!("fixtures/cycle14-multiline-native-word-endnotes.docx");
    std::fs::write(&source, fixture).unwrap();
    let mut sink = silent_sink();
    let service = ApplicationService;
    let root = dir.path().join("project");
    let project =
        ApplicationService::create_project(&root, "Multiline Word notes", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let note_chapter = service.get_translated_chapter(&project, 1).unwrap();
    let [first, second, third] = note_chapter.paragraphs.as_slice() else {
        panic!("one editor record per native endnote");
    };
    assert!(first.translated.starts_with("iv. AH-CITRUS-END"));
    assert!(second.translated.starts_with("۱۲. BI-GARDEN-END"));
    assert!(third.translated.starts_with("v. CJ-LANTERN-END"));
    assert!(second.translated.contains("\n\nCONT-BETA"));
    assert!(second.translated.contains("\nSOFT-BETA"));
    assert!(second.translated.contains("\n\nTHIRD-BETA"));
    let revised = second.translated.replace(
        "THIRD-BETA بخش سومِ یادداشت.",
        "THIRD-EDIT این بند ویرایش شد؛ نیم‌فاصله باقی ماند.",
    );
    service
        .apply_manual_translation_edit(&project, 1, &second.paragraph_id, &revised, None, &mut sink)
        .unwrap();
    let reopened = ApplicationService::open_project(&root).unwrap();
    let saved = service.get_translated_chapter(&reopened, 1).unwrap();
    assert_eq!(saved.paragraphs[0], *first);
    assert_eq!(saved.paragraphs[1].paragraph_id, second.paragraph_id);
    assert_eq!(saved.paragraphs[1].translated, revised);
    assert_eq!(saved.paragraphs[2], *third);
    let preview = service.render_book_preview_html(&reopened).unwrap();
    assert_eq!(preview.matches(r#"role="doc-noteref""#).count(), 4);
    assert_eq!(preview.matches(r#"role="doc-backlink""#).count(), 4);
    assert!(preview.contains(r#"aria-label="یادداشت پایانی ۱۲""#));
    assert!(preview.contains("THIRD-EDIT"));
    assert!(!preview.contains("THIRD-BETA"));
    let copy = service
        .export_project_with_word_contents(&reopened, &mut sink)
        .unwrap();
    assert!(copy.docx_endnotes_as_text);
    assert!(!copy.docx_footnotes_as_text);
    let reread =
        document_engine::ingest_file(reopened.layout.export_dir.join(copy.relative_path)).unwrap();
    assert!(reread
        .translation_units()
        .any(|u| u.original_text == revised && !u.source.docx_endnote));
    assert_eq!(std::fs::read(&source).unwrap(), fixture);
}

#[test]
fn literal_https_runs_do_not_disable_adjacent_reciprocal_word_endnotes() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("notes-and-urls.epub");
    let fixture = include_bytes!("fixtures/cycle14-endnote-with-adjacent-urls.epub");
    std::fs::write(&source, fixture).unwrap();
    let mut sink = silent_sink();
    let service = ApplicationService;
    let project = ApplicationService::create_project(
        dir.path().join("epub"),
        "Notes and URLs",
        None,
        &mut sink,
    )
    .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    for contents in [false, true] {
        let export = if contents {
            service.export_project_with_word_contents(&project, &mut sink)
        } else {
            service.export_project_as(&project, "docx", &mut sink)
        }
        .unwrap();
        let path = project.layout.export_dir.join(export.relative_path);
        let reopened = document_engine::ingest_file(&path).unwrap();
        let anchors: Vec<_> = reopened
            .translation_units()
            .filter(|p| !p.source.docx_local_note_anchors.is_empty())
            .collect();
        assert_eq!(anchors.len(), 2);
        assert!(anchors.iter().any(|p| p
            .original_text
            .contains("https://example.invalid/source-proof")
            && p.original_text.contains("ORDINARY-LABEL 1.")));
        assert!(anchors.iter().any(|p| p
            .original_text
            .contains("https://example.invalid/note-proof")
            && p.original_text.contains("TARGET-ANCHOR")));

        let word = ApplicationService::create_project(
            dir.path().join(format!("word-{contents}")),
            "Word and URLs",
            None,
            &mut sink,
        )
        .unwrap();
        service.import_book(&word, &path, &mut sink).unwrap();
        run_analysis(&word);
        start_echo_translation(&word, None);
        let preview = service.render_book_preview_html(&word).unwrap();
        assert_eq!(preview.matches(r#"role="doc-noteref""#).count(), 1);
        assert_eq!(preview.matches(r#"role="doc-backlink""#).count(), 1);
        assert!(preview.contains("https://example.invalid/source-proof"));
        assert!(preview.contains("https://example.invalid/note-proof"));
        let regenerated = service
            .export_project_with_word_contents(&word, &mut sink)
            .unwrap();
        let again =
            document_engine::ingest_file(word.layout.export_dir.join(regenerated.relative_path))
                .unwrap();
        assert_eq!(
            again
                .translation_units()
                .flat_map(|u| &u.source.docx_local_note_anchors)
                .count(),
            2
        );
    }
    assert_eq!(std::fs::read(&source).unwrap(), fixture);
}

#[test]
fn word_export_reopens_complete_automatic_decimal_endnotes_as_native() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.docx");
    std::fs::write(
        &source,
        include_bytes!("fixtures/cycle14-decimal-multiline-native-word-endnotes.docx"),
    )
    .unwrap();
    let parsed = document_engine::ingest_file(&source).unwrap();
    let last = parsed.chapters.last().unwrap();
    assert_eq!(last.title, "یادداشت‌های پایانی");
    let pair = |book: &document_engine::Manuscript| {
        book.translation_units()
            .flat_map(|p| &p.source.docx_native_endnote_marks)
            .map(|r| (r.automatic_endnote, r.label.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pair(&parsed),
        [
            (true, "98".into()),
            (true, "99".into()),
            (true, "100".into())
        ]
    );
    let service = ApplicationService;
    let mut sink = silent_sink();
    let root = dir.path().join("project");
    let project =
        ApplicationService::create_project(&root, "Persian Native Endnotes", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let chapter = service
        .get_translated_chapter(&project, last.index)
        .unwrap();
    let note = &chapter.paragraphs[1];
    let edited = note.translated.replace(
        "THIRD-BETA بخش سومِ یادداشت.",
        "این بند را ویرایش کردم؛ نیم‌فاصله باقی ماند.",
    );
    assert_ne!(edited, note.translated);
    service
        .apply_manual_translation_edit(
            &project,
            last.index,
            &note.paragraph_id,
            &edited,
            None,
            &mut sink,
        )
        .unwrap();
    for contents in [false, true] {
        let copy = if contents {
            service
                .export_project_with_word_contents(&project, &mut sink)
                .unwrap()
        } else {
            service.export_project(&project, &mut sink).unwrap()
        };
        assert!(!copy.docx_endnotes_as_text);
        let path = project.layout.export_dir.join(&copy.relative_path);
        let reopened = document_engine::ingest_file(&path).unwrap();
        assert_eq!(pair(&reopened), pair(&parsed));
        assert_eq!(reopened.chapters.len(), parsed.chapters.len());
        let shown = reopened
            .translation_units()
            .filter(|p| p.source.docx_endnote)
            .map(|p| p.original_text.as_str())
            .collect::<Vec<_>>();
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[1], edited);
        assert!(shown[1].contains("\n\n") && shown[1].contains("\nSOFT-BETA"));
        let citation = reopened
            .translation_units()
            .find(|p| p.original_text.contains("ALPHA-CITE"))
            .unwrap();
        let mark = &citation.source.docx_native_endnote_marks[0];
        assert!(citation.original_text[..mark.start].contains("98 یک شماره"));
        assert_eq!(&citation.original_text[mark.start..mark.end], "98");
    }
    let old = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let path = project.layout.export_dir.join(old.relative_path);
    let old_bytes = std::fs::read(&path).unwrap();
    let body = service.get_translated_chapter(&project, 0).unwrap();
    let citation = body
        .paragraphs
        .iter()
        .find(|p| p.translated.contains("ALPHA-CITE"))
        .unwrap();
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &citation.paragraph_id,
            &format!("متن ویرایش شد. {}", citation.translated),
            None,
            &mut sink,
        )
        .unwrap();
    let fallback = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    assert!(fallback.docx_endnotes_as_text);
    assert_eq!(std::fs::read(path).unwrap(), old_bytes);
    let reopened =
        document_engine::ingest_file(project.layout.export_dir.join(fallback.relative_path))
            .unwrap();
    assert!(pair(&reopened).is_empty());
    assert!(reopened
        .translation_units()
        .any(|p| p.original_text == edited));
}

#[test]
fn a_custom_ordinal_that_matches_decimal_sequence_is_not_silently_renumbered() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.docx");
    std::fs::write(
        &source,
        include_bytes!("fixtures/cycle14-custom-decimal-word-endnote.docx"),
    )
    .unwrap();
    let input = document_engine::ingest_file(&source).unwrap();
    assert!(input
        .translation_units()
        .flat_map(|p| &p.source.docx_native_endnote_marks)
        .any(|mark| mark.label == "100" && !mark.automatic_endnote));
    let service = ApplicationService;
    let mut sink = silent_sink();
    let root = dir.path().join("project");
    let project =
        ApplicationService::create_project(&root, "Custom Endnote Proof", None, &mut sink).unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let word = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    assert!(word.docx_endnotes_as_text);
    let result =
        document_engine::ingest_file(project.layout.export_dir.join(word.relative_path)).unwrap();
    assert!(result.translation_units().all(|p| !p.source.docx_endnote));
    assert!(result
        .translation_units()
        .any(|p| p.original_text.starts_with("100. CJ-LANTERN-END ")));
}

#[test]
fn word_regeneration_keeps_case_and_start_for_verified_native_roman_endnotes() {
    for (bytes, labels) in [
        (
            include_bytes!("fixtures/cycle14-native-lower-roman-endnotes.docx").as_slice(),
            ["iv", "v", "vi"],
        ),
        (
            include_bytes!("fixtures/cycle14-native-upper-roman-endnotes.docx").as_slice(),
            ["IV", "V", "VI"],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.docx");
        std::fs::write(&source, bytes).unwrap();
        let service = ApplicationService;
        let mut sink = silent_sink();
        let root = dir.path().join("project");
        let project =
            ApplicationService::create_project(&root, "Roman Endnotes", None, &mut sink).unwrap();
        service.import_book(&project, &source, &mut sink).unwrap();
        run_analysis(&project);
        start_echo_translation(&project, None);
        for contents in [false, true] {
            let copy = if contents {
                service
                    .export_project_with_word_contents(&project, &mut sink)
                    .unwrap()
            } else {
                service.export_project(&project, &mut sink).unwrap()
            };
            assert!(!copy.docx_endnotes_as_text);
            let result =
                document_engine::ingest_file(project.layout.export_dir.join(copy.relative_path))
                    .unwrap();
            let marks = result
                .translation_units()
                .flat_map(|p| &p.source.docx_native_endnote_marks)
                .inspect(|m| assert!(m.automatic_endnote))
                .map(|m| m.label.as_str())
                .collect::<Vec<_>>();
            assert_eq!(marks, labels);
            let bodies = result
                .translation_units()
                .filter(|p| p.source.docx_endnote)
                .map(|p| p.original_text.as_str())
                .collect::<Vec<_>>();
            assert_eq!(bodies.len(), 3);
            assert!(bodies[0].starts_with(&format!("{}. AH-CITRUS-END ", labels[0])));
            assert!(bodies[1].starts_with(&format!("{}. BI-GARDEN-END ", labels[1])));
            assert!(bodies[1].contains("\n\nTHIRD-BETA بخش سومِ یادداشت."));
            assert!(bodies[2].starts_with(&format!("{}. CJ-LANTERN-END ", labels[2])));
        }
    }
}

#[test]
fn offline_layout_packet_saves_atomically_without_changing_source_addresses() {
    use serde_json::{json, Value};

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.txt");
    let source_text = "The fictional garden opened.\n\nThe imagined birds sang.\n";
    std::fs::write(&source, source_text).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(dir.path().join("project"), "Layout", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let initial = service.get_translated_chapter(&project, 0).unwrap();
    let snapshot = service.offline_book_editor_chapter(&project, 0).unwrap();
    let history = service.history(&project).unwrap().len();
    assert_eq!(snapshot.paragraphs.len(), 2);
    assert!(snapshot
        .paragraphs
        .iter()
        .all(|p| p.can_change_publication_split && !p.publication_split));
    let first = &snapshot.paragraphs[0];
    let second = &snapshot.paragraphs[1];
    let translation = "شیرین می‌رود.\n\nکنار باغ می‌ماند.";
    let packet_path = dir.path().join("layout.json");
    let apply = |packet: &Value, sink: &mut project_engine::application::VecEventSink| {
        std::fs::write(&packet_path, serde_json::to_vec(packet).unwrap()).unwrap();
        service.apply_offline_book_edit_file(&project, &packet_path, sink)
    };
    let packet = json!({
        "version":3,"project_id":snapshot.project_id,"chapter_index":0,"edits":[
            {"paragraph_id":second.paragraph_id,"basis":second.basis,"new_text":"پرنده خیالی."},
            {"paragraph_id":first.paragraph_id,"basis":first.basis,"new_text":translation,
                "publication_split":true},
        ],
    });
    let bad = [
        ("new_text", json!("بند بدون سطر خالی")),
        ("new_text", json!("یک\n\n\nدو")),
        ("publication_split", json!(false)),
        ("publication_split", json!("true")),
        ("basis", json!("0".repeat(64))),
    ];
    for (field, value) in bad {
        let mut candidate = packet.clone();
        candidate["edits"][1][field] = value;
        assert!(apply(&candidate, &mut sink).is_err());
        assert_eq!(
            service.get_translated_chapter(&project, 0).unwrap(),
            initial
        );
        assert_eq!(service.history(&project).unwrap().len(), history);
    }
    let mut misleading_schema = packet.clone();
    misleading_schema["version"] = json!(2);
    assert!(apply(&misleading_schema, &mut sink).is_err());
    let mut no_layout = packet.clone();
    no_layout["edits"][1]
        .as_object_mut()
        .unwrap()
        .remove("publication_split");
    assert!(apply(&no_layout, &mut sink).is_err());
    assert_eq!(service.history(&project).unwrap().len(), history);

    let receipt = apply(&packet, &mut sink).unwrap();
    assert_eq!(receipt.saved_paragraphs, 2);
    assert!(receipt.plain_text_refreshed);
    let split = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert!(split.paragraphs[0].publication_split);
    assert_eq!(split.paragraphs[0].paragraph_id, first.paragraph_id);
    assert_eq!(split.paragraphs[0].translated, translation);
    assert_eq!(split.paragraphs[1].translated, "پرنده خیالی.");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), source_text);
    let html = service.render_book_preview_html(&project).unwrap();
    assert!(html.contains(&format!(
        "data-block-id=\"{}:publication-part-2\"",
        first.paragraph_id
    )));
    assert_eq!(html.matches("p data-block-id").count(), 3);
    assert!(html.contains("شیرین می‌رود."));
    assert!(html.contains("کنار باغ می‌ماند."));
    let word = service.export_project(&project, &mut sink).unwrap();
    let reopened =
        document_engine::ingest_file(project.layout.export_dir.join(word.relative_path)).unwrap();
    let expected = ["شیرین می‌رود.", "کنار باغ می‌ماند.", "پرنده خیالی."];
    let prose = reopened
        .translation_units()
        .map(|unit| unit.original_text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(prose, expected);

    let join = json!({
        "version":3,"project_id":snapshot.project_id,"chapter_index":0,
        "edits":[{"paragraph_id":first.paragraph_id,"basis":split.paragraphs[0].basis,
            "new_text":translation,"publication_split":false}],
    });
    assert_eq!(apply(&join, &mut sink).unwrap().saved_paragraphs, 1);
    let joined = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert!(!joined.paragraphs[0].publication_split);
    assert_eq!(joined.paragraphs[0].translated, translation);
    assert_eq!(joined.paragraphs[0].paragraph_id, first.paragraph_id);
    assert_ne!(joined.paragraphs[0].basis, split.paragraphs[0].basis);
    let before_rejected = service.history(&project).unwrap().len();
    assert!(apply(&join, &mut sink).is_err());
    assert!(apply(&packet, &mut sink).is_err());
    assert_eq!(service.history(&project).unwrap().len(), before_rejected);
}

#[test]
fn offline_layout_packets_cannot_split_source_aware_epub_prose() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("source.epub");
    std::fs::write(&epub, include_bytes!("fixtures/cycle14-inline-edit.epub")).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(dir.path().join("project"), "EPUB", None, &mut sink)
            .unwrap();
    service.import_book(&project, &epub, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let original = service.get_translated_chapter(&project, 0).unwrap();
    let snapshot = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert!(snapshot
        .paragraphs
        .iter()
        .all(|p| !p.can_change_publication_split));
    let protected = &snapshot.paragraphs[0];
    let history = service.history(&project).unwrap().len();
    let path = dir.path().join("layout.json");
    let payload = serde_json::json!({
        "version":3,"project_id":snapshot.project_id,"chapter_index":0,"edits":[{
            "paragraph_id":protected.paragraph_id,"basis":protected.basis,
            "new_text": format!("{}\n\nفصل خیالی",protected.translated),"publication_split":true,
        }],
    });
    std::fs::write(&path, serde_json::to_vec(&payload).unwrap()).unwrap();
    assert!(matches!(
        service.apply_offline_book_edit_file(&project, &path, &mut sink),
        Err(project_engine::application::ApplicationError::EditStructureConflict)
    ));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        original
    );
    assert_eq!(service.history(&project).unwrap().len(), history);
}

#[test]
fn offline_file_review_keeps_the_exact_selected_bytes_and_rechecks_after_user_wait() {
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.txt");
    std::fs::write(
        &source,
        "The fictional garden opened.\n\nThe imagined birds sang.\n",
    )
    .unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(dir.path().join("project"), "Layout", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let initial = service.get_translated_chapter(&project, 0).unwrap();
    let snapshot = service.offline_book_editor_chapter(&project, 0).unwrap();
    let history = service.history(&project).unwrap().len();
    let selected = dir.path().join("selected.json");
    let draft = "گفت می‌روم.\n\nاو را دید.";
    let original_packet = json!({
        "version":3,"project_id":snapshot.project_id,"chapter_index":0,"edits":[
            {"paragraph_id":snapshot.paragraphs[0].paragraph_id,"basis":snapshot.paragraphs[0].basis,
                "new_text":draft,"publication_split":true},
            {"paragraph_id":snapshot.paragraphs[1].paragraph_id,"basis":snapshot.paragraphs[1].basis,
                "new_text":"پرندهٔ خیالی."},
        ],
    });
    let write = |packet: &serde_json::Value| {
        std::fs::write(&selected, serde_json::to_vec(packet).unwrap()).unwrap();
    };
    write(&original_packet);
    let canceled = service
        .prepare_offline_book_edit_file(&project, &selected)
        .unwrap();
    assert_eq!(
        (
            canceled.chapter_index(),
            canceled.paragraphs(),
            canceled.layout_changes()
        ),
        (0, 2, 1)
    );
    drop(canceled);
    assert_eq!(service.history(&project).unwrap().len(), history);
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        initial
    );

    let reviewed = service
        .prepare_offline_book_edit_file(&project, &selected)
        .unwrap();
    let mut substituted = original_packet.clone();
    substituted["edits"][0]["new_text"] = json!("نسخهٔ دیگری است.\n\nنباید ذخیره شود.");
    substituted["edits"][1]["new_text"] = json!("نباید جایگزین شود.");
    write(&substituted);
    let receipt = service
        .apply_prepared_offline_book_edit(&project, reviewed, &mut sink)
        .unwrap();
    assert_eq!(receipt.saved_paragraphs, 2);
    let saved = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(saved.paragraphs[0].translated, draft);
    assert!(saved.paragraphs[0].publication_split);
    assert_eq!(saved.paragraphs[1].translated, "پرندهٔ خیالی.");
    assert!(matches!(
        service.prepare_offline_book_edit_file(&project, &selected),
        Err(project_engine::application::ApplicationError::EditConflict)
    ));

    let fresh = service.offline_book_editor_chapter(&project, 0).unwrap();
    let selected_packet = json!({
        "version":2,"project_id":fresh.project_id,"chapter_index":0,"edits":[
            {"paragraph_id":fresh.paragraphs[0].paragraph_id,"basis":fresh.paragraphs[0].basis,
                "new_text":"تغییر تأییدشدهٔ اول.\n\nتغییر تأییدشدهٔ دوم."},
            {"paragraph_id":fresh.paragraphs[1].paragraph_id,"basis":fresh.paragraphs[1].basis,
                "new_text":"ویرایش بعدی"},
        ],
    });
    write(&selected_packet);
    let reviewed = service
        .prepare_offline_book_edit_file(&project, &selected)
        .unwrap();
    assert_eq!((reviewed.paragraphs(), reviewed.layout_changes()), (2, 0));
    // Both writes succeed while the reviewed packet exists: no project lock is
    // held across the editor's decision. A change-and-revert still conflicts.
    let second = &fresh.paragraphs[1];
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &second.paragraph_id,
            "در جای دیگر",
            None,
            &mut sink,
        )
        .unwrap();
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &second.paragraph_id,
            &second.translated,
            None,
            &mut sink,
        )
        .unwrap();
    let current = service.get_translated_chapter(&project, 0).unwrap();
    let before = service.history(&project).unwrap().len();
    assert!(matches!(
        service.apply_prepared_offline_book_edit(&project, reviewed, &mut sink),
        Err(project_engine::application::ApplicationError::EditConflict)
    ));
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        current
    );
    assert_eq!(service.history(&project).unwrap().len(), before);
}

#[test]
fn offline_v4_title_and_paragraphs_use_one_checked_revision_without_touching_source() {
    use serde_json::{json, Value};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edition.md");
    let source_text =
        "# Fictional chapter\n\nThe fictional garden opened.\n\nThe imagined birds sang.\n";
    std::fs::write(&path, source_text).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let root = dir.path().join("project");
    let project = ApplicationService::create_project(&root, "Local", None, &mut sink).unwrap();
    service.import_book(&project, &path, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let before = service.get_translated_chapter(&project, 0).unwrap();
    let snap = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert!(snap.title_edit_basis.is_some() && snap.paragraphs.len() == 2);
    let initial_record = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let before_export = project.layout.export_dir.join(initial_record.relative_path);
    let before_bytes = std::fs::read(&before_export).unwrap();
    let packet = dir.path().join("mixed-edits.json");
    let apply = |value: &Value, sink: &mut project_engine::application::VecEventSink| {
        std::fs::write(&packet, serde_json::to_vec(&value).unwrap()).unwrap();
        service.apply_offline_book_edit_file(&project, &packet, sink)
    };
    let title = "باغِ خیالی";
    let title_only = json!({"version":4,"project_id":snap.project_id,"chapter_index":0,
        "title":{"basis":snap.title_edit_basis,"new_title":title},"edits":[]});
    let mirror_path = std::fs::read_dir(&project.layout.chapters_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "txt"))
        .unwrap();
    let mirror_before = std::fs::read(&mirror_path).unwrap();
    let history_before = service.history(&project).unwrap().len();
    let review = {
        std::fs::write(&packet, serde_json::to_vec(&title_only).unwrap()).unwrap();
        service
            .prepare_offline_book_edit_file(&project, &packet)
            .unwrap()
    };
    assert!(review.changes_title());
    assert_eq!(review.paragraphs(), 0);
    assert_eq!(review.layout_changes(), 0);
    assert_eq!(service.history(&project).unwrap().len(), history_before);
    let result = service
        .apply_prepared_offline_book_edit(&project, review, &mut sink)
        .unwrap();
    assert!(result.saved_title && result.plain_text_refreshed);
    assert_eq!(result.saved_paragraphs, 0);
    assert_eq!(std::fs::read(&mirror_path).unwrap(), mirror_before);
    let after_title = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(after_title.translated_title.as_deref(), Some(title));
    assert_eq!(after_title.paragraphs, before.paragraphs);
    let after_snap = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert_eq!(after_snap.paragraphs[0].basis, snap.paragraphs[0].basis);
    assert_ne!(after_snap.title_edit_basis, snap.title_edit_basis);

    let both = json!({"version":4,"project_id":snap.project_id,"chapter_index":0,
        "title":{"basis":after_snap.title_edit_basis,"new_title":"فصلِ بعد"},
        "edits":[{"basis":after_snap.paragraphs[0].basis,"paragraph_id":after_snap.paragraphs[0].paragraph_id,
            "new_text":"شیرین می‌رود.\n\nاو می‌ماند.","publication_split":true}]});
    let n = service.history(&project).unwrap().len();
    let mut invalid = both.clone();
    invalid["edits"][0]["new_text"] = json!("بدون سطر خالی");
    std::fs::write(&packet, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(service
        .prepare_offline_book_edit_file(&project, &packet)
        .is_err());
    assert!(apply(&invalid, &mut sink).is_err());
    assert_eq!(
        service.get_translated_chapter(&project, 0).unwrap(),
        after_title
    );
    assert_eq!(service.history(&project).unwrap().len(), n);
    let success = apply(&both, &mut sink).unwrap();
    assert!(success.saved_title && success.plain_text_refreshed);
    assert_eq!(success.saved_paragraphs, 1);
    assert_eq!(service.history(&project).unwrap().len(), n + 2);
    let preview = service.render_book_preview_html(&project).unwrap();
    assert!(
        preview.contains("فصلِ بعد")
            && preview.contains("شیرین می‌رود.")
            && preview.contains("او می‌ماند.")
    );
    let target = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    let native =
        document_engine::ingest_file(project.layout.export_dir.join(target.relative_path)).unwrap();
    assert_eq!(native.chapters[0].title, "فصلِ بعد");
    assert_eq!(std::fs::read(path).unwrap(), source_text.as_bytes());
    assert_eq!(std::fs::read(before_export).unwrap(), before_bytes);

    let fresh = service.offline_book_editor_chapter(&project, 0).unwrap();
    let pending = json!({"version":4,"project_id":snap.project_id,"chapter_index":0,
        "title":{"basis":fresh.title_edit_basis,"new_title":"پیش‌نویس قدیمی"},"edits":[]});
    for changed in ["فصل موقت", "فصلِ بعد"] {
        let current = service.offline_book_editor_chapter(&project, 0).unwrap();
        let edit = json!({"version":4,"project_id":snap.project_id,"chapter_index":0,
            "title":{"basis":current.title_edit_basis,"new_title":changed},"edits":[]});
        apply(&edit, &mut sink).unwrap();
    }
    let count = service.history(&project).unwrap().len();
    assert!(matches!(
        apply(&pending, &mut sink),
        Err(project_engine::application::ApplicationError::EditConflict)
    ));
    assert_eq!(service.history(&project).unwrap().len(), count);
}

#[test]
fn offline_v4_epub_titles_preserve_existing_heading_marker_roles() {
    const SOURCE: &[u8] = include_bytes!("fixtures/cycle14-chapter-title-edit.epub");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.epub");
    std::fs::write(&source, SOURCE).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(dir.path().join("project"), "Local", None, &mut sink)
            .unwrap();
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let snap = service.offline_book_editor_chapter(&project, 0).unwrap();
    assert!(snap.title_edit_basis.is_some());
    let n = service.history(&project).unwrap().len();
    let path = dir.path().join("epub-title.json");
    let mut packet = serde_json::json!({"version":4,"project_id":snap.project_id,"chapter_index":0,
        "title":{"basis":snap.title_edit_basis,"new_title":"نشانه‌های لازم حذف شدند."},"edits":[]});
    std::fs::write(&path, serde_json::to_vec(&packet).unwrap()).unwrap();
    assert!(matches!(
        service.prepare_offline_book_edit_file(&project, &path),
        Err(project_engine::application::ApplicationError::EditStructureConflict)
    ));
    assert!(service
        .apply_offline_book_edit_file(&project, &path, &mut sink)
        .is_err());
    assert_eq!(service.history(&project).unwrap().len(), n);
    let new_title = "H<m4>۲</m4>O، <m2>شبِ آرام</m2> و <m1>باغ</m1> الف<m3>۳</m3>";
    packet["title"]["new_title"] = serde_json::json!(new_title);
    std::fs::write(&path, serde_json::to_vec(&packet).unwrap()).unwrap();
    let review = service
        .prepare_offline_book_edit_file(&project, &path)
        .unwrap();
    assert!(
        service
            .apply_prepared_offline_book_edit(&project, review, &mut sink)
            .unwrap()
            .saved_title
    );
    let preview = service.render_book_preview_html(&project).unwrap();
    assert!(
        preview.contains("H<sub>۲</sub>O، <em>شبِ آرام</em> و <strong>باغ</strong> الف<sup>۳</sup>")
    );
    assert!(!preview.contains("<m1>"));
    let edition = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let rebuilt =
        document_engine::ingest_file(project.layout.export_dir.join(edition.relative_path))
            .unwrap();
    assert_eq!(rebuilt.chapters[0].source.epub_sup_marker_ids.len(), 1);
    assert_eq!(rebuilt.chapters[0].source.epub_sub_marker_ids.len(), 1);
    assert_eq!(std::fs::read(source).unwrap(), SOURCE);
}

#[test]
fn recovered_endnotes_distinguish_native_paragraph_breaks_from_adjacent_soft_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("layout.docx");
    let bytes = include_bytes!("fixtures/cycle14-word-endnote-break-topology.docx");
    std::fs::write(&source, bytes).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let root = dir.path().join("project");
    let project =
        ApplicationService::create_project(&root, "Note layout", None, &mut sink).unwrap();
    let source_layout = |book: &document_engine::Manuscript| {
        book.translation_units()
            .filter(|p| p.source.docx_endnote)
            .map(|p| {
                p.source
                    .docx_native_endnote_paragraph_breaks
                    .clone()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let original = document_engine::ingest_file(&source).unwrap();
    let expected = [vec![2], vec![], vec![0, 2]];
    assert_eq!(source_layout(&original), expected);
    let original_text = original
        .translation_units()
        .filter(|p| p.source.docx_endnote)
        .map(|p| p.original_text.split_once(". ").unwrap().1)
        .collect::<Vec<_>>();
    assert!(original_text.iter().all(|p| *p == original_text[0]));
    service.import_book(&project, &source, &mut sink).unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let section = original.chapters.last().unwrap().index;
    let chapter = service.get_translated_chapter(&project, section).unwrap();
    let updated = "98. متن ویرایش شد.\n\nسطرِ دوم با نیم‌فاصله.\n\nنوشته‌ی پایانی در کتاب.";
    service
        .apply_manual_translation_edit(
            &project,
            section,
            &chapter.paragraphs[0].paragraph_id,
            updated,
            None,
            &mut sink,
        )
        .unwrap();
    for contents in [false, true] {
        let exported = if contents {
            service
                .export_project_with_word_contents(&project, &mut sink)
                .unwrap()
        } else {
            service.export_project(&project, &mut sink).unwrap()
        };
        assert!(!exported.docx_endnotes_as_text);
        let recovered =
            document_engine::ingest_file(project.layout.export_dir.join(exported.relative_path))
                .unwrap();
        assert_eq!(source_layout(&recovered), expected);
        assert!(recovered
            .translation_units()
            .any(|p| p.original_text == updated && p.source.docx_endnote));
    }
    let ambiguous = "98. متن ویرایش شد.\n\n\nسطرِ دوم با نیم‌فاصله.\n\nنوشته‌ی پایانی در کتاب.";
    service
        .apply_manual_translation_edit(
            &project,
            section,
            &chapter.paragraphs[0].paragraph_id,
            ambiguous,
            None,
            &mut sink,
        )
        .unwrap();
    let visible = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    assert!(visible.docx_endnotes_as_text);
    let recovered =
        document_engine::ingest_file(project.layout.export_dir.join(visible.relative_path))
            .unwrap();
    assert!(recovered
        .translation_units()
        .any(|p| p.original_text == ambiguous && !p.source.docx_endnote));
    assert_eq!(std::fs::read(source).unwrap(), bytes);
}

#[test]
fn full_source_verification_detects_same_size_edit_and_recovery() {
    let service = ApplicationService;
    let (project, root) = fresh_project("same_size_source_check");
    import_manuscript(&project, 1);
    let stored = root
        .join("source")
        .read_dir()
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let original = std::fs::read(&stored).unwrap();
    let mut altered = original.clone();
    let last = altered.last_mut().unwrap();
    *last = if *last == b'A' { b'B' } else { b'A' };
    std::fs::write(&stored, &altered).unwrap();

    // Fast status only compares length; explicit verification checks content.
    assert_eq!(
        service.snapshot(&project).unwrap().source.unwrap().state,
        ArtifactState::Fresh
    );
    assert_eq!(
        service.verify_source(&project).unwrap(),
        ArtifactState::Stale
    );
    assert_eq!(std::fs::read(&stored).unwrap(), altered);

    std::fs::write(&stored, &original).unwrap();
    assert_eq!(
        service.verify_source(&project).unwrap(),
        ArtifactState::Fresh
    );
}

#[test]
fn overlong_markdown_epub_chapter_offers_typed_recovery_without_replacing_editions() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("synthetic.md");
    let source = b"---\ntitle: The Lantern\n---\n\n# First chapter\n\nThe wind returned.\n\nThe light fell.\n\nThe bell rang.\n";
    std::fs::write(&src, source).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project = ApplicationService::create_project(
        dir.path().join("project"),
        "Book",
        Some(&src),
        &mut sink,
    )
    .unwrap();
    run_analysis(&project);
    start_echo_translation(&project, None);
    let earlier = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let earlier = project.layout.export_dir.join(earlier.relative_path);
    let earlier_bytes = std::fs::read(&earlier).unwrap();
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    assert_eq!(chapter.paragraphs.len(), 3);
    for paragraph in chapter.paragraphs {
        // Each draft is valid; their combined rendered chapter is over 512 KiB.
        service
            .apply_manual_translation_edit(
                &project,
                0,
                &paragraph.paragraph_id,
                &"چراغ ".repeat(20_000),
                None,
                &mut sink,
            )
            .unwrap();
    }
    let manifest = project.layout.root.join("project.json");
    let before = std::fs::read(&manifest).unwrap();
    for format in ["epub", "epub-vazirmatn"] {
        let error = service
            .export_project_as(&project, format, &mut sink)
            .unwrap_err();
        assert_eq!(
            ApplicationService::error_payload(&error).code,
            "markdown_epub_chapter_too_long"
        );
        assert_eq!(std::fs::read(&manifest).unwrap(), before);
        assert_eq!(std::fs::read(&earlier).unwrap(), earlier_bytes);
        assert_eq!(
            std::fs::read_dir(&project.layout.export_dir)
                .unwrap()
                .count(),
            1
        );
    }
    let docx = service
        .export_project_as(&project, "docx", &mut sink)
        .unwrap();
    assert!(project.layout.export_dir.join(docx.relative_path).is_file());
    assert_eq!(std::fs::read(&src).unwrap(), source);
    assert_eq!(std::fs::read(&earlier).unwrap(), earlier_bytes);
}
#[test]
fn desktop_create_refuses_nonempty_folder_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let note = folder.join("notes.txt");
    std::fs::write(&note, "Keep this unrelated text.").unwrap();
    let mut sink = silent_sink();
    let err =
        ApplicationService::create_project_in_selected_folder(folder, "New book", None, &mut sink)
            .expect_err("desktop creation must refuse a nonempty destination");
    let payload = ApplicationService::error_payload(&err);
    assert_eq!(payload.code, "project_create_folder_not_empty");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "Keep this unrelated text."
    );
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    // CLI/internal callers use the general API, retaining their current contract.
    let compatible =
        ApplicationService::create_project(folder, "CLI book", None, &mut sink).unwrap();
    assert_eq!(
        ApplicationService.snapshot(&compatible).unwrap().name,
        "CLI book"
    );
}

#[test]
fn desktop_create_uses_an_empty_selected_folder_and_never_replaces_books() {
    let dir = tempfile::tempdir().unwrap();
    let mut sink = silent_sink();
    let folder = dir.path();
    let project = ApplicationService::create_project_in_selected_folder(
        folder,
        "First book",
        None,
        &mut sink,
    )
    .unwrap();
    let manifest = std::fs::read(folder.join("project.json")).unwrap();
    let err = ApplicationService::create_project_in_selected_folder(
        folder,
        "Another book",
        None,
        &mut sink,
    )
    .expect_err("do not replace an already saved book");
    assert_eq!(
        ApplicationService::error_payload(&err).code,
        "project_create_folder_not_empty"
    );
    assert_eq!(
        std::fs::read(folder.join("project.json")).unwrap(),
        manifest
    );
    assert_eq!(
        ApplicationService.snapshot(&project).unwrap().name,
        "First book"
    );
}
