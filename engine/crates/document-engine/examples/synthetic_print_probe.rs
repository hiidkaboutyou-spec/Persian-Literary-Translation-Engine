//! Rights-safe synthetic fixture for experimental print QA; no inputs are read.
use document_engine::{
    render_persian_book_html, BookBlock, BookIr, BookIrError, HeadingBlock, InlineRun,
    ParagraphBlock, ProtectedKind, SceneBreakBlock,
};
fn main() -> Result<(), BookIrError> {
    let mut book = BookIr::new("probe-1", "باغ روشن");
    book.author = Some("نمونهٔ ساختگی".into());
    for chapter in 1..=3 {
        book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
            id: format!("ch-{chapter}"),
            level: 2,
            runs: vec![InlineRun::persian(
                ["فصل نخست", "فصل دوم", "فصل سوم"][chapter - 1],
            )],
        }));
        for n in 1..=20 {
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                id: format!("p-{chapter}-{n}"),
                runs: vec![
                    InlineRun::persian("می‌روم به باغ روشن؛ نشانی "),
                    InlineRun::protected_ltr("https://example.com/a?x=1&y=2", ProtectedKind::Url),
                    InlineRun::persian(" و رایانامهٔ "),
                    InlineRun::protected_ltr("user@example.org", ProtectedKind::Email),
                    InlineRun::persian(
                        " را به‌یاد می‌سپارم. زمستان تازه شروع شده بود و برف نرمی می‌بارید.",
                    ),
                ],
            }));
            if n == 10 {
                book.blocks.push(BookBlock::SceneBreak(SceneBreakBlock {
                    id: format!("s-{chapter}"),
                    marker: Some("⁂".into()),
                }));
            }
        }
    }
    book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
        id: "last-sentinel".into(),
        runs: vec![InlineRun::persian("پایانِ باغ روشن")],
    }));
    print!("{}", render_persian_book_html(&book)?);
    Ok(())
}
