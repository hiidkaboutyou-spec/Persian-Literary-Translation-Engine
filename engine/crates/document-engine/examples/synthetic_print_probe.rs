//! Rights-safe synthetic fixture for experimental print QA; no files are read.
use document_engine::{
    render_persian_book_html_with_options, BookBlock, BookFontProfile, BookHtmlOptions, BookIr,
    BookPrintProfile, HeadingBlock, InlineRun, ParagraphBlock, ProtectedKind, SceneBreakBlock,
};
fn main() -> Result<(), String> {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let font_profile = if args.last().is_some_and(|flag| flag == "--vazirmatn") {
        args.pop();
        BookFontProfile::Vazirmatn
    } else {
        BookFontProfile::System
    };
    let print_profile = match args.as_slice() {
        [] => None,
        [name] if name == "compact-paperback" => Some(BookPrintProfile::CompactPaperback),
        [name] if name == "large-reading" => Some(BookPrintProfile::LargeReading),
        _ => return Err("expected [compact-paperback|large-reading] [--vazirmatn]".into()),
    };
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
                quote: false,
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
        quote: false,
        id: "last-sentinel".into(),
        runs: vec![InlineRun::persian("پایانِ باغ روشن")],
    }));
    let html = render_persian_book_html_with_options(
        &book,
        BookHtmlOptions {
            print_profile,
            font_profile,
            ..BookHtmlOptions::default()
        },
    )
    .map_err(|error| format!("invalid synthetic book: {error:?}"))?;
    print!("{html}");
    Ok(())
}
