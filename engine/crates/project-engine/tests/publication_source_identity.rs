//! Exercise the private publication boundary with unchanged prose and changed source metadata.

use project_engine::application::{
    silent_sink, ApplicationError, ApplicationService, TranslationConfig,
};
use std::fs;

fn translated_fixture(
    dir: &std::path::Path,
    filename: &str,
    source: &str,
) -> (project_engine::application::Project, std::path::PathBuf) {
    let input = dir.join(filename);
    fs::write(&input, source).unwrap();
    let service = ApplicationService;
    let mut sink = silent_sink();
    let project =
        ApplicationService::create_project(dir.join("book"), "The House", Some(&input), &mut sink)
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
    (project, input)
}

#[test]
fn rejects_same_size_source_credit_changes_before_regenerating_existing_publications() {
    const ORIGINAL: &str = "---\ntitle: The House\nauthor: A. Writer\n---\n\n# Chapter 1\n\nThe wind came down the ravine.\n\n# Chapter 2\n\nThe lamp stayed lit by the wall.\n";
    const CHANGED: &str = "---\ntitle: The House\nauthor: B. Writer\n---\n\n# Chapter 1\n\nThe wind came down the ravine.\n\n# Chapter 2\n\nThe lamp stayed lit by the wall.\n";
    assert_eq!(ORIGINAL.len(), CHANGED.len());
    let dir = tempfile::tempdir().unwrap();
    let (project, input) = translated_fixture(dir.path(), "source.md", ORIGINAL);
    let service = ApplicationService;
    let mut sink = silent_sink();

    let preview = service.render_book_preview_html(&project).unwrap();
    assert!(preview.contains("A. Writer"));
    let word = service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    let word_path = project.layout.export_dir.join(word.relative_path);
    let original_word = fs::read(&word_path).unwrap();
    let manifest = fs::read(&project.layout.manifest).unwrap();
    let prior_history = service.history(&project).unwrap().len();

    let stored = project.layout.source_dir.join("source.md");
    fs::write(&stored, CHANGED).unwrap();
    let parsed = document_engine::ingest_file(&stored).unwrap();
    assert_eq!(parsed.book.author.as_deref(), Some("B. Writer"));
    for result in [
        service.render_book_preview_html(&project).map(|_| ()),
        service
            .export_project_with_word_contents(&project, &mut sink)
            .map(|_| ()),
    ] {
        let Err(ApplicationError::ExportUnavailable(message)) = result else {
            panic!("publication did not reject the changed immutable source: {result:?}");
        };
        assert!(message.contains("restore its original copy or reimport"));
    }
    assert_eq!(fs::read(&word_path).unwrap(), original_word);
    assert_eq!(fs::read(&project.layout.manifest).unwrap(), manifest);
    assert_eq!(service.history(&project).unwrap().len(), prior_history);
    assert_eq!(fs::read_to_string(&input).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(&stored).unwrap(), CHANGED);

    fs::write(&stored, ORIGINAL).unwrap();
    assert_eq!(service.render_book_preview_html(&project).unwrap(), preview);
    service
        .export_project_with_word_contents(&project, &mut sink)
        .unwrap();
    assert_eq!(fs::read(word_path).unwrap(), original_word);
}

#[test]
fn rejects_same_size_plain_text_changes_even_when_epub_prose_is_identical() {
    const ORIGINAL: &str = "Chapter 1\n\nThe wind came down the ravine.\n \n";
    const CHANGED: &str = "Chapter 1\n\nThe wind came down the ravine.\n\t\n";
    assert_eq!(ORIGINAL.len(), CHANGED.len());
    let dir = tempfile::tempdir().unwrap();
    let (project, _) = translated_fixture(dir.path(), "source.txt", ORIGINAL);
    let service = ApplicationService;
    let mut sink = silent_sink();
    let epub = service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    let epub_path = project.layout.export_dir.join(epub.relative_path);
    let original_epub = fs::read(&epub_path).unwrap();

    let stored = project.layout.source_dir.join("source.txt");
    let before = document_engine::ingest_file(&stored).unwrap();
    fs::write(&stored, CHANGED).unwrap();
    let after = document_engine::ingest_file(&stored).unwrap();
    assert_eq!(before.chapters[0].content, after.chapters[0].content);
    let Err(ApplicationError::ExportUnavailable(message)) =
        service.export_project_as(&project, "epub", &mut sink)
    else {
        panic!("EPUB publishing did not reject the changed immutable source");
    };
    assert!(message.contains("restore its original copy or reimport"));
    assert_eq!(fs::read(&epub_path).unwrap(), original_epub);

    fs::write(&stored, ORIGINAL).unwrap();
    service
        .export_project_as(&project, "epub", &mut sink)
        .unwrap();
    assert_eq!(fs::read(epub_path).unwrap(), original_epub);
}
