use document_engine::{
    export_book_ir_persian_docx, load_docx_file, BookBlock, BookIr, HeadingBlock, InlineRun,
    ParagraphBlock, ProtectedKind,
};
use std::io::Read;
use zip::ZipArchive;

fn part(path: &std::path::Path, name: &str) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = ZipArchive::new(file).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut xml = String::new();
    file.read_to_string(&mut xml).unwrap();
    xml
}

#[test]
fn canonical_word_links_and_bookmarks_are_bounded_stable_and_round_trip_as_text() {
    let dir = tempfile::tempdir().unwrap();
    let docx = dir.path().join("book.docx");
    let second = dir.path().join("second.docx");
    let link = "https://example.com/a?x=1&y=2";
    let mut book = BookIr::new("novel", "آزمون");
    book.blocks = vec![
        BookBlock::ChapterHeading(HeadingBlock {
            id: "chapter-1".into(),
            level: 1,
            runs: vec![InlineRun::persian("فصل نخست")],
        }),
        BookBlock::ChapterHeading(HeadingBlock {
            id: "heading-2".into(),
            level: 2,
            runs: vec![InlineRun::persian("زیربخش")],
        }),
        BookBlock::Paragraph(ParagraphBlock {
            id: "p-1".into(),
            runs: vec![
                InlineRun::persian("نشانی "),
                InlineRun::protected_ltr(link, ProtectedKind::Url),
                InlineRun::persian(" و دوباره "),
                InlineRun::protected_ltr(link, ProtectedKind::Url),
                InlineRun::persian(" و "),
                InlineRun::protected_ltr("file:///example.invalid/local", ProtectedKind::Url),
                InlineRun::persian(" و "),
                InlineRun::protected_ltr(
                    "https://reader@example.invalid/escaped",
                    ProtectedKind::Url,
                ),
                InlineRun::persian(" و "),
                InlineRun::protected_ltr("editor@example.org", ProtectedKind::Email),
            ],
        }),
    ];
    export_book_ir_persian_docx(&docx, &book).unwrap();
    let xml = part(&docx, "word/document.xml");
    let rels = part(&docx, "word/_rels/document.xml.rels");
    assert_eq!(xml.matches("<w:bookmarkStart ").count(), 2);
    assert_eq!(xml.matches("<w:bookmarkEnd ").count(), 2);
    assert_eq!(xml.matches("<w:hyperlink ").count(), 2);
    assert_eq!(rels.matches("TargetMode=\"External\"").count(), 1);
    assert!(rels.contains("https://example.com/a?x=1&amp;y=2"));
    assert!(!rels.contains("file:") && !rels.contains("reader@") && !rels.contains("mailto:"));
    assert!(rels.contains("footer1.xml"));
    let names = |xml: &str| {
        xml.split("<w:bookmarkStart ")
            .skip(1)
            .map(|x| {
                x.split("w:name=\"")
                    .nth(1)
                    .unwrap()
                    .split('"')
                    .next()
                    .unwrap()
                    .to_string()
            })
            .collect::<Vec<_>>()
    };
    let original = names(&xml);
    assert!(original
        .iter()
        .all(|id| id.len() <= 40 && id.starts_with("Book_")));
    assert_ne!(original[0], original[1]);
    let reopened = load_docx_file(&docx).unwrap();
    assert_eq!(reopened.text.matches(link).count(), 2);
    assert!(reopened.text.contains("فصل نخست") && reopened.text.contains("editor@example.org"));
    if let BookBlock::ChapterHeading(heading) = &mut book.blocks[0] {
        heading.runs = vec![InlineRun::persian("فصل نخست ویرایش‌شده")];
    }
    export_book_ir_persian_docx(&second, &book).unwrap();
    assert_eq!(names(&part(&second, "word/document.xml")), original);
}

#[test]
fn legacy_flat_word_keeps_urls_as_text_and_has_no_chapter_bookmarks() {
    use document_engine::{export_persian_docx, Chapter, DocumentFormat, SourceLocation};
    let dir = tempfile::tempdir().unwrap();
    let docx = dir.path().join("legacy.docx");
    let site = "https://example.com/";
    let chapter = Chapter {
        id: "ch1".into(),
        title: "نمونه".into(),
        order: 1,
        index: 0,
        content: site.into(),
        scenes: Vec::new(),
        source: SourceLocation::new("source.md", DocumentFormat::Markdown),
    };
    export_persian_docx(&docx, "legacy", &[chapter]).unwrap();
    let body = part(&docx, "word/document.xml");
    let rels = part(&docx, "word/_rels/document.xml.rels");
    assert!(body.contains(site));
    assert!(!body.contains("w:bookmarkStart") && !body.contains("w:hyperlink"));
    assert!(!rels.contains("TargetMode=\"External\""));
}
