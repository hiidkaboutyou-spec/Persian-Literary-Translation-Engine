//! Rights-safe synthetic Word pagination fixture; no manuscript files are read.
use document_engine::{
    export_book_ir_persian_docx, BookBlock, BookIr, HeadingBlock, InlineRun, ParagraphBlock,
    ProtectedKind, SceneBreakBlock,
};

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        return Err("expected one output DOCX path".into());
    };
    let mut book = BookIr::new("print-proof", "باغ روشن");
    for (id, level, title) in [
        ("chapter-a", 1, "فصل نخست"),
        ("section-a", 2, "بخش نخست"),
        ("chapter-b", 1, "فصل دوم"),
    ] {
        book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
            id: id.into(),
            level,
            runs: vec![InlineRun::persian(title)],
        }));
        if level == 2 {
            book.blocks.push(BookBlock::SceneBreak(SceneBreakBlock {
                id: "scene-marker".into(),
                marker: Some("⁂".into()),
            }));
        }
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            id: format!("{id}-text"),
            runs: vec![
                InlineRun::persian("مینا به باغ می‌رود. نشانی "),
                InlineRun::protected_ltr("https://example.com/book", ProtectedKind::Url),
                InlineRun::persian(" و رایانامهٔ "),
                InlineRun::protected_ltr("editor@example.org", ProtectedKind::Email),
                InlineRun::persian(" را به‌یاد می‌سپارد."),
            ],
        }));
    }
    export_book_ir_persian_docx(path, &book).map_err(|error| error.to_string())
}
