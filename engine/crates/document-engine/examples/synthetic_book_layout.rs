//! Compact, rights-safe print-book fixture with a nested heading and two chapters.
use document_engine::{
    render_persian_book_html_with_options, BookBlock, BookChapterLayout, BookFontProfile,
    BookHtmlOptions, BookIr, BookPrintProfile, HeadingBlock, InlineRun, ParagraphBlock,
    ProtectedKind, SceneBreakBlock,
};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let arg = args
        .next()
        .ok_or("select compact-paperback or large-reading")?;
    let paper = match arg.as_str() {
        "compact-paperback" => BookPrintProfile::CompactPaperback,
        "large-reading" => BookPrintProfile::LargeReading,
        _ => return Err("select compact-paperback or large-reading".into()),
    };
    let font_profile = match args.next().as_deref() {
        None | Some("system") => BookFontProfile::System,
        Some("vazirmatn") => BookFontProfile::Vazirmatn,
        _ => return Err("select system or vazirmatn".into()),
    };
    if args.next().is_some() {
        return Err("expected paper profile and optional font profile".into());
    }
    let heading = |id: &str, level, text| {
        BookBlock::ChapterHeading(HeadingBlock {
            id: id.into(),
            level,
            runs: vec![InlineRun::persian(text)],
        })
    };
    let paragraph = |id: &str, runs| {
        BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: id.into(),
            runs,
        })
    };
    let mut book = BookIr::new("print-book-synthetic", "آزمون ساختگی کتاب");
    book.author = Some("نویسندهٔ نمونه".into());
    book.blocks = vec![
        heading("first", 1, "فصل نخست"),
        paragraph(
            "one",
            vec![InlineRun::persian("پیش از جداکننده به باغ می‌رود.")],
        ),
        BookBlock::SceneBreak(SceneBreakBlock {
            id: "scene".into(),
            marker: Some("⁂".into()),
        }),
        paragraph(
            "two",
            vec![
                InlineRun::persian("پس از جداکننده؛ نشانی "),
                InlineRun::protected_ltr("https://example.com/a?x=1&y=2", ProtectedKind::Url),
            ],
        ),
        heading("sub", 2, "زیربخش نخست"),
        paragraph("three", vec![InlineRun::persian("این متن آزمایشی است.")]),
        heading("second", 1, "فصل دوم"),
        paragraph("four", vec![InlineRun::persian("پایانِ باغ روشن.")]),
    ];
    let html = render_persian_book_html_with_options(
        &book,
        BookHtmlOptions {
            print_profile: Some(paper),
            font_profile,
            chapter_layout: BookChapterLayout::PrintBook,
            ..BookHtmlOptions::default()
        },
    )
    .map_err(|error| format!("could not prepare synthetic print layout: {error:?}"))?;
    print!("{html}");
    Ok(())
}
