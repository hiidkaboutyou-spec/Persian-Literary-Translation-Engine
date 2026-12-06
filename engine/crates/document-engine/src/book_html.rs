//! Offline semantic HTML for the Persian publishing pipeline.
//!
//! The renderer consumes Book IR without mutating it. Manuscript text is never
//! interpreted as markup. There are no external fonts, assets, or scripts.

use crate::{
    BookBlock, BookIr, BookIrError, HeadingBlock, InlineRun, ProtectedKind, RunProtection,
    TextDirection,
};

use crate::BookNoteReference;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::BTreeMap;

pub(crate) const VAZIRMATN_REGULAR: &[u8] =
    include_bytes!("../assets/vazirmatn-nl/Vazirmatn-NL-Regular.woff2");
pub(crate) const VAZIRMATN_BOLD: &[u8] =
    include_bytes!("../assets/vazirmatn-nl/Vazirmatn-NL-Bold.woff2");
pub(crate) const VAZIRMATN_LICENSE: &str = include_str!("../assets/vazirmatn-nl/OFL.txt");

const STYLE: &str = r#"
html { color: #202020; background: #fff; }
body { margin: 0; font-family: serif; line-height: 1.8; }
main { margin-inline: auto; max-inline-size: 42rem; padding: 1.25rem; }
h1, h2, h3, h4, h5, h6, p { white-space: pre-wrap; overflow-wrap: anywhere; }
h2, h3, h4, h5, h6 { break-after: avoid; }
.scene-break { margin-block: 1.5em; text-align: center; break-inside: avoid; }
@media print {
  main { max-inline-size: none; padding: 0; }
  .scene-break { break-before: avoid-page; break-after: avoid-page; }
  bdi[data-protected="isbn"] { display: inline-block; max-inline-size: 100%; overflow-wrap: anywhere; }
}
"#;

// These controls never take up space or add links to the printed preview.
const CHAPTERS_STYLE: &str = r#"
@media screen {
  .book-chapters { margin-block: 1.25rem 1.75rem; border-block: 1px solid #bbb; }
  .book-chapters details { padding-block: .5rem; }
  .book-chapters summary { cursor: pointer; font-weight: bold; }
  .book-chapters ol { margin-block: .5rem; padding-inline-start: 1.5rem; list-style-type: persian; }
  .book-chapters li { padding-block: .2rem; overflow-wrap: anywhere; }
  h2[id]:target { outline: 1px solid currentColor; outline-offset: .25rem; }
}
@media print { .book-chapters { display: none !important; } }
"#;

const PRINT_BOOK_STYLE: &str = r#"
@page {
  @bottom-center { content: counter(page, persian); font-size: 9pt; font-family: serif; color: #333; }
}
@page:first {
  @bottom-center { content: none; }
}
@media print {
  .print-book-cover { text-align: center; padding-block-start: 22mm; break-inside: avoid; }
  h2[data-print-chapter] { break-before: page; margin-block-start: 0; }
}
"#;

// A boundary-only break hint can still strand a scene marker or split its
// short opening paragraph. Keep the small pair unbroken only on paper.
const SCENE_PRINT_PAIR_STYLE: &str = r#"
.scene-print-pair { display: contents; }
@media print {
  .scene-print-pair { display: block; break-inside: avoid-page; }
}
"#;

const OUTER_FOLIO_STYLE: &str = r#"
@page { @bottom-center { content: none; } }
@page :left {
  @bottom-left { content: counter(page, persian); text-align: left; font-size: 9pt; font-family: serif; color: #333; }
}
@page :right {
  @bottom-right { content: counter(page, persian); text-align: right; font-size: 9pt; font-family: serif; color: #333; }
}
@page :first {
  @bottom-left { content: none; }
  @bottom-right { content: none; }
}
"#;

const FIRST_LINE_STYLE: &str = r#"
@media print {
  main > p[data-block-id] { margin-block: 0; text-indent: 1.25em; }
  .scene-print-pair > p[data-block-id] { margin-block: 0; text-indent: 0; }
  main > :is(header, nav.book-chapters, h2, h3, h4, h5, h6, .scene-break) + p[data-block-id] { text-indent: 0; }
}
"#;

const PRINT_FIGURE_STYLE: &str = r#"
@media print {
  .book-figure { break-inside: avoid-page; }
  .book-figure img { width: auto; height: auto; }
  .book-figure figcaption { white-space: pre-wrap; widows: 2; orphans: 2; }
}
"#;

/// Built-in paper layout for a local browser preview. These profiles do not
/// select or bundle fonts and are not a PDF export or publishing approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookPrintProfile {
    /// A5 trim with denser continuous prose.
    CompactPaperback,
    /// ISO B5 trim with a larger type size and more leading.
    LargeReading,
}

impl BookPrintProfile {
    fn figure_css(self) -> &'static str {
        // Cap tall artwork below half the printable height, leaving room
        // for its caption. Intrinsic ratio, not a crop or fixed height.
        match self {
            Self::CompactPaperback => "\n@media print { .book-figure img { max-height: 72mm; } }\n",
            Self::LargeReading => "\n@media print { .book-figure img { max-height: 88mm; } }\n",
        }
    }

    fn css(self) -> &'static str {
        match self {
            Self::CompactPaperback => {
                r#"
@page { size: 148mm 210mm; margin: 18mm 17mm 19mm; }
@media print {
  body { font-size: 11pt; line-height: 1.7; }
  p { widows: 3; orphans: 3; }
}
"#
            }
            Self::LargeReading => {
                r#"
@page { size: 176mm 250mm; margin: 20mm 20mm 21mm; }
@media print {
  body { font-size: 14pt; line-height: 1.8; }
  p { widows: 3; orphans: 3; }
}
"#
            }
        }
    }
}

/// Chapter flow of the local print view; the screen document is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookChapterLayout {
    #[default]
    Continuous,
    PrintBook,
}

/// Typeface choice for an offline preview; the original system fallback is default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookFontProfile {
    /// Keep the renderer's existing system serif/fallback behavior.
    #[default]
    System,
    /// Embed the pinned non-Latin Vazirmatn regular and bold WOFF2 faces.
    Vazirmatn,
}

/// Paragraph treatment for the local print view only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookParagraphStyle {
    /// Preserve the existing browser paragraph spacing.
    #[default]
    Spaced,
    /// Indent successive paragraphs without extra space between them.
    FirstLine,
}

/// Body readability for the physical print preview, not the screen view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookPrintText {
    #[default]
    ProfileDefault,
    Larger,
    TighterB5,
}

impl BookPrintText {
    fn css(self, profile: BookPrintProfile) -> &'static str {
        match (self, profile) {
            (Self::ProfileDefault, _) | (Self::TighterB5, BookPrintProfile::CompactPaperback) => "",
            (Self::TighterB5, BookPrintProfile::LargeReading) => {
                "\n@media print { body { line-height: 1.76; } }\n"
            }
            (Self::Larger, BookPrintProfile::CompactPaperback) => {
                "\n@media print { main > p[data-block-id], .scene-print-pair > p[data-block-id] { font-size: 13pt; line-height: 1.85; } }\n"
            }
            (Self::Larger, BookPrintProfile::LargeReading) => {
                "\n@media print { main > p[data-block-id], .scene-print-pair > p[data-block-id] { font-size: 16pt; line-height: 1.9; } }\n"
            }
        }
    }
}

/// Extra decoration for scene separators in print, never a text substitution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookPrintSceneBreak {
    #[default]
    AsAuthored,
    ShortRule,
}

const PRINT_SCENE_RULE_STYLE: &str = r#"
@media print {
  hr.scene-break, div.scene-break::after {
    border: 0;
    border-block-start: .65pt solid currentColor;
    inline-size: 15mm;
    margin-inline: auto;
  }
  div.scene-break::after { content: ""; display: block; margin-block-start: .3em; }
}
"#;

/// Adjust the physical inner and outer margins on facing print pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookPrintMargins {
    #[default]
    Balanced,
    Binding,
}

impl BookPrintMargins {
    fn css(self, profile: BookPrintProfile) -> &'static str {
        // Keep the text area width unchanged. On the physical left page the
        // spine is on the right, and vice versa, including RTL books.
        match (self, profile) {
            (Self::Balanced, _) => "",
            (Self::Binding, BookPrintProfile::CompactPaperback) => {
                r#"
@page :left { margin-left: 14mm; margin-right: 20mm; }
@page :right { margin-left: 20mm; margin-right: 14mm; }
"#
            }
            (Self::Binding, BookPrintProfile::LargeReading) => {
                r#"
@page :left { margin-left: 17mm; margin-right: 23mm; }
@page :right { margin-left: 23mm; margin-right: 17mm; }
"#
            }
        }
    }
}

/// Position Persian page numbers on the physical printed sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookPrintFolios {
    #[default]
    Centered,
    Outer,
}

/// Bounded layout choices for the same read-only HTML manuscript.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BookHtmlOptions {
    /// Paper sizing and leading for print only; none keeps the browser default.
    pub print_profile: Option<BookPrintProfile>,
    /// Typeface for the preview; does not change any export format.
    pub font_profile: BookFontProfile,
    /// Whether print preserves continuous flow or opens chapters on new pages.
    pub chapter_layout: BookChapterLayout,
    pub paragraph_style: BookParagraphStyle,
    /// Optional larger prose and extra leading without changing the trim.
    pub print_text: BookPrintText,
    pub print_scene_break: BookPrintSceneBreak,
    pub print_margins: BookPrintMargins,
    pub print_folios: BookPrintFolios,
}

/// Render from the validated Book IR with explicit offline preview settings.
/// The optional font is embedded locally and cannot load a remote resource.
pub fn render_persian_book_html_with_options(
    book: &BookIr,
    options: BookHtmlOptions,
) -> Result<String, BookIrError> {
    render_html(book, options)
}

/// Render the same validated Book IR with only print styles specialized.
pub fn render_persian_book_html_with_print_profile(
    book: &BookIr,
    profile: BookPrintProfile,
) -> Result<String, BookIrError> {
    render_html(
        book,
        BookHtmlOptions {
            print_profile: Some(profile),
            ..BookHtmlOptions::default()
        },
    )
}

/// Render a validated Book IR as a self-contained, read-only HTML document.
///
/// Protected URLs, email addresses and other technical runs remain selectable
/// text; they are not turned into active links. Layout here is an offline
/// baseline, not a paginated PDF or a professional typography profile.
pub fn render_persian_book_html(book: &BookIr) -> Result<String, BookIrError> {
    render_html(book, BookHtmlOptions::default())
}

/// Add only the explicitly selected print layout to the existing book preview.
pub fn render_persian_book_html_with_chapter_layout(
    book: &BookIr,
    profile: Option<BookPrintProfile>,
    layout: BookChapterLayout,
) -> Result<String, BookIrError> {
    render_html(
        book,
        BookHtmlOptions {
            print_profile: profile,
            chapter_layout: layout,
            ..BookHtmlOptions::default()
        },
    )
}

/// Render optional source-verified local raster figures in reading previews.
pub fn render_persian_book_html_with_figures(
    book: &BookIr,
    options: BookHtmlOptions,
    figures: &BTreeMap<String, crate::epub_figures::PublicationFigure>,
) -> Result<String, BookIrError> {
    render_html_with_figures(book, options, figures, &Default::default())
}

fn render_html(book: &BookIr, options: BookHtmlOptions) -> Result<String, BookIrError> {
    render_html_with_figures(book, options, &BTreeMap::new(), &Default::default())
}

/// Render checked imported Word endnotes whose number is already present in the text.
pub fn render_persian_book_html_with_prelabelled_endnotes(
    book: &BookIr,
    options: BookHtmlOptions,
    figures: &BTreeMap<String, crate::epub_figures::PublicationFigure>,
    prelabelled: &std::collections::BTreeSet<String>,
) -> Result<String, BookIrError> {
    render_html_with_figures(book, options, figures, prelabelled)
}

fn render_html_with_figures(
    book: &BookIr,
    options: BookHtmlOptions,
    figures: &BTreeMap<String, crate::epub_figures::PublicationFigure>,
    prelabelled: &std::collections::BTreeSet<String>,
) -> Result<String, BookIrError> {
    book.validate()?;
    let profile = options.print_profile;
    let print_book = options.chapter_layout == BookChapterLayout::PrintBook;
    let first_line = options.paragraph_style == BookParagraphStyle::FirstLine;
    if options.print_text == BookPrintText::TighterB5
        && profile != Some(BookPrintProfile::LargeReading)
    {
        return Err(BookIrError::TighterPrintTextRequiresB5);
    }
    if options.print_text != BookPrintText::ProfileDefault && profile.is_none() {
        return Err(BookIrError::PrintTextRequiresPaper);
    }
    if options.print_scene_break != BookPrintSceneBreak::AsAuthored && profile.is_none() {
        return Err(BookIrError::PrintSceneRuleRequiresPaper);
    }
    if options.print_margins != BookPrintMargins::Balanced && profile.is_none() {
        return Err(BookIrError::PrintBindingMarginsRequirePaper);
    }
    if first_line && profile.is_none() {
        return Err(BookIrError::ParagraphStyleRequiresPaper);
    }
    if options.print_folios == BookPrintFolios::Outer && !print_book {
        return Err(BookIrError::OuterFoliosRequirePrintBook);
    }
    if print_book && profile.is_none() {
        return Err(BookIrError::PrintBookRequiresPaper);
    }
    if print_book
        && (book.title.trim().is_empty()
            || !book
                .blocks
                .first()
                .and_then(top_level_heading)
                .is_some_and(|heading| heading.runs.iter().any(|run| !run.text.trim().is_empty())))
    {
        return Err(BookIrError::PrintBookRequiresTitleAndOpeningChapter);
    }
    let chapter_navigation = book
        .blocks
        .iter()
        .filter_map(top_level_heading)
        .take(2)
        .count()
        == 2;
    let mut citations = BTreeMap::<&str, Vec<&BookNoteReference>>::new();
    let mut note_bodies = BTreeMap::<&str, &BookNoteReference>::new();
    // Print proofs keep their existing byte/layout contract.
    if profile.is_none() {
        for note in &book.note_references {
            citations
                .entry(&note.source_block_id)
                .or_default()
                .push(note);
            note_bodies.insert(&note.target_block_id, note);
        }
    }
    let figure_for = |block: &BookBlock| {
        let figure = figures.get(block.id())?;
        (matches!(block, BookBlock::Paragraph(p) if !p.quote)
            && !book.note_references.iter().any(|note| {
                note.target_block_id == block.id() && (!note.endnote || profile.is_none())
            }))
        .then_some(figure)
    };
    let has_figures = book.blocks.iter().any(|block| figure_for(block).is_some());
    let mut html = String::new();
    html.push_str("<!doctype html>\n<html lang=\"fa\" dir=\"rtl\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline';");
    if options.font_profile == BookFontProfile::Vazirmatn {
        html.push_str(" font-src data:;");
    }
    if has_figures {
        html.push_str(" img-src data:;");
    }
    html.push_str(" base-uri 'none'; form-action 'none'\">\n");
    html.push_str("<title>");
    escape(&mut html, &book.title);
    html.push_str("</title>\n<style>");
    html.push_str(STYLE);
    if book.has_quotes() {
        html.push_str(concat!(
            "blockquote[data-block-id] { margin-block: 0.9em; margin-inline: 1.1em; ",
            "padding-inline-start: .65em; border-inline-start: 1px solid currentColor; }\n",
            "blockquote[data-block-id] > p { margin: 0; text-indent: 0; widows: 3; orphans: 3; }\n",
        ));
    }
    if !note_bodies.is_empty() {
        html.push_str(concat!(
            ".book-footnote { margin-block: .8em; padding-inline-start: .65em; border-inline-start: 1px solid currentColor; }\n",
            ".book-footnote p { margin: 0; text-indent: 0; }\n",
            ".book-footnote:target, .book-noteref:target { outline: 2px solid currentColor; outline-offset: 3px; }\n",
            ".book-note-return { margin-inline-start: .5em; }\n",
        ));
    }
    if note_bodies.values().any(|note| note.endnote) {
        html.push_str(concat!(
            ".book-endnote { margin-block: .8em; padding-inline-start: .65em; border-inline-start: 1px solid currentColor; }\n",
            ".book-endnote:target { outline: 2px solid currentColor; outline-offset: 3px; }\n",
            ".book-endnote-ordinal { margin-inline-end: .5em; }\n",
        ));
    }
    if has_figures {
        html.push_str(concat!(
            ".book-figure { margin: 1.4em auto; text-align: center; }\n",
            ".book-figure img { display: block; max-width: 100%; height: auto; margin: 0 auto; }\n",
            ".book-figure figcaption { margin-top: .5em; overflow-wrap: anywhere; }\n",
        ));
    }
    if chapter_navigation {
        html.push_str(CHAPTERS_STYLE);
    }
    if let Some(profile) = profile {
        html.push_str(profile.css());
        if has_figures {
            html.push_str(PRINT_FIGURE_STYLE);
            html.push_str(profile.figure_css());
        }
        html.push_str(options.print_margins.css(profile));
        html.push_str(options.print_text.css(profile));
        if options.print_scene_break == BookPrintSceneBreak::ShortRule {
            html.push_str(PRINT_SCENE_RULE_STYLE);
        }
    }
    if print_book {
        html.push_str(PRINT_BOOK_STYLE);
        html.push_str(SCENE_PRINT_PAIR_STYLE);
        if options.print_folios == BookPrintFolios::Outer {
            html.push_str(OUTER_FOLIO_STYLE);
        }
    }
    if first_line {
        html.push_str(FIRST_LINE_STYLE);
    }
    if options.font_profile == BookFontProfile::Vazirmatn {
        append_vazirmatn_css(&mut html);
    }
    html.push_str("</style>\n</head>\n<body>\n<main");
    attribute(&mut html, "data-book-id", &book.id);
    if print_book {
        html.push_str(">\n<header class=\"print-book-cover\"><h1>");
    } else {
        html.push_str(">\n<header><h1>");
    }
    escape(&mut html, &book.title);
    html.push_str("</h1>");
    if let Some(author) = &book.author {
        html.push_str("<p class=\"author\">");
        escape(&mut html, author);
        html.push_str("</p>");
    }
    html.push_str("</header>\n");
    if chapter_navigation {
        append_chapter_navigation(&mut html, book);
    }

    let mut scene_pair_open = false;
    for (index, block) in book.blocks.iter().enumerate() {
        let note = note_bodies.get(block.id()).copied();
        let figure = figure_for(block);
        let (tag, runs) = match block {
            BookBlock::ChapterHeading(heading) => {
                let tag = match heading.level {
                    0..=1 => "h2",
                    2 => "h3",
                    3 => "h4",
                    4 => "h5",
                    _ => "h6",
                };
                (tag, heading.runs.as_slice())
            }
            BookBlock::Paragraph(paragraph) => (
                if let Some(note) = note {
                    if note.endnote {
                        "div"
                    } else {
                        "aside"
                    }
                } else if paragraph.quote {
                    "blockquote"
                } else if figure.is_some() {
                    "figcaption"
                } else {
                    "p"
                },
                paragraph.runs.as_slice(),
            ),
            BookBlock::SceneBreak(scene) => {
                scene_pair_open = print_book
                    && scene.marker.as_deref().is_none_or(short_scene_marker)
                    && book.blocks.get(index + 1).is_some_and(|next| {
                        figure_for(next).is_none() && short_scene_opening(next)
                    });
                if scene_pair_open {
                    html.push_str("<div class=\"scene-print-pair\">\n");
                }
                if let Some(marker) = &scene.marker {
                    html.push_str("<div class=\"scene-break\" role=\"separator\"");
                    attribute(&mut html, "data-block-id", &scene.id);
                    html.push('>');
                    escape(&mut html, marker);
                    html.push_str("</div>\n");
                } else {
                    html.push_str("<hr class=\"scene-break\"");
                    attribute(&mut html, "data-block-id", &scene.id);
                    html.push_str(">\n");
                }
                continue;
            }
        };
        if let Some(figure) = figure {
            let (width, height) = figure.dimensions();
            html.push_str("<figure class=\"book-figure\"><img");
            attribute(&mut html, "alt", figure.alt());
            attribute(&mut html, "width", &width.to_string());
            attribute(&mut html, "height", &height.to_string());
            html.push_str(" src=\"data:");
            html.push_str(figure.format().mime());
            html.push_str(";base64,");
            STANDARD.encode_string(figure.bytes(), &mut html);
            html.push_str("\">");
        }
        html.push('<');
        html.push_str(tag);
        attribute(&mut html, "data-block-id", block.id());
        if let Some(note) = note {
            attribute(&mut html, "id", &note_anchor("body", &note.target_block_id));
            if note.endnote {
                attribute(&mut html, "class", "book-endnote");
                attribute(&mut html, "role", "group");
                attribute(
                    &mut html,
                    "aria-label",
                    &format!("یادداشت پایانی {}", note.label),
                );
            } else {
                attribute(&mut html, "class", "book-footnote");
                attribute(&mut html, "role", "doc-footnote");
            }
            attribute(&mut html, "tabindex", "-1");
        }
        if top_level_heading(block).is_some() {
            if chapter_navigation {
                attribute(&mut html, "id", &chapter_anchor(block.id()));
                attribute(&mut html, "tabindex", "-1");
            }
            if print_book {
                attribute(&mut html, "data-print-chapter", "new-page");
            }
        }
        html.push('>');
        let note_wrapper = matches!(tag, "blockquote" | "aside") || note.is_some();
        if note_wrapper {
            html.push_str("<p>");
        }
        if let Some(note) = note.filter(|note| note.endnote && !prelabelled.contains(block.id())) {
            html.push_str(r#"<bdi dir="ltr" class="book-endnote-ordinal" aria-hidden="true">"#);
            escape(&mut html, &note.label);
            html.push_str(".</bdi>");
        }
        let citations = citations
            .get(block.id())
            .map(Vec::as_slice)
            .unwrap_or_default();
        // Keep the Persian paragraph box, alignment and print indentation.
        // Explicitly group only plain Latin prose fragmented by inline
        // isolates, so its ordered pieces do not inherit an RTL base.
        let ltr_group = tag == "p" && crate::book_ir::bounded_latin_prose_group(runs);
        if ltr_group {
            html.push_str(r#"<span dir="ltr">"#);
        }
        let mut offset = 0;
        for run in runs {
            append_run_with_notes(&mut html, run, citations, offset);
            offset += run.text.len();
        }
        if ltr_group {
            html.push_str("</span>");
        }
        if let Some(note) = note {
            html.push_str(
                "<a class=\"book-note-return\" role=\"doc-backlink\" aria-label=\"بازگشت به متن\"",
            );
            attribute(
                &mut html,
                "href",
                &format!("#{}", note_anchor("ref", &note.target_block_id)),
            );
            html.push_str(">↩</a>");
        }
        if note_wrapper {
            html.push_str("</p>");
        }
        html.push_str("</");
        html.push_str(tag);
        html.push('>');
        if figure.is_some() {
            html.push_str("</figure>");
        }
        html.push('\n');
        if scene_pair_open {
            html.push_str("</div>\n");
            scene_pair_open = false;
        }
    }
    html.push_str("</main>\n</body>\n</html>\n");
    Ok(html)
}

fn short_scene_marker(marker: &str) -> bool {
    marker.chars().take(33).count() <= 32 && !marker.contains(['\r', '\n', '\t'])
}

fn short_scene_opening(block: &BookBlock) -> bool {
    let BookBlock::Paragraph(paragraph) = block else {
        return false;
    };
    let mut breaks = 0;
    let mut previous_cr = false;
    let mut length = 0;
    for ch in paragraph.runs.iter().flat_map(|run| run.text.chars()) {
        length += 1;
        if ch == '\r' || (ch == '\n' && !previous_cr) {
            breaks += 1;
        }
        if length > 128 || breaks > 2 || ch == '\t' {
            return false;
        }
        previous_cr = ch == '\r';
    }
    length > 0
}

fn top_level_heading(block: &BookBlock) -> Option<&HeadingBlock> {
    match block {
        BookBlock::ChapterHeading(heading) if heading.level <= 1 => Some(heading),
        _ => None,
    }
}

/// Encode the complete stable block ID, not the mutable display title. The
/// fragment alphabet does not contain URL, selector or attribute syntax.
fn chapter_anchor(id: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut anchor = String::from("book-chapter-");
    for &byte in id.as_bytes() {
        anchor.push(char::from(HEX[usize::from(byte >> 4)]));
        anchor.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    anchor
}

fn note_anchor(part: &str, id: &str) -> String {
    format!("book-note-{part}-{}", chapter_anchor(id))
}

fn append_chapter_navigation(html: &mut String, book: &BookIr) {
    html.push_str("<nav class=\"book-chapters\" aria-label=\"فهرست فصل‌ها\">\n<details><summary>فهرست فصل‌ها</summary>\n<ol>\n");
    for (index, heading) in book.blocks.iter().filter_map(top_level_heading).enumerate() {
        html.push_str("<li><a");
        attribute(html, "href", &format!("#{}", chapter_anchor(&heading.id)));
        html.push('>');
        if heading.runs.iter().all(|run| run.text.trim().is_empty()) {
            html.push_str("فصل ");
            for digit in (index + 1).to_string().bytes() {
                html.push(char::from_u32(u32::from(digit - b'0') + u32::from('۰')).unwrap_or('?'));
            }
        } else {
            for run in &heading.runs {
                append_run(html, run);
            }
        }
        html.push_str("</a></li>\n");
    }
    html.push_str("</ol>\n</details>\n</nav>\n");
}

fn append_vazirmatn_css(html: &mut String) {
    // The pinned, verbatim license travels with any standalone copy of the
    // embedded font. Never add manuscript data or caller CSS in this section.
    html.push_str("\n/*\n");
    html.push_str(VAZIRMATN_LICENSE);
    html.push_str("\n*/\n");
    for (weight, asset) in [("400", VAZIRMATN_REGULAR), ("700", VAZIRMATN_BOLD)] {
        html.push_str("@font-face { font-family: Vazirmatn; src: url(data:font/woff2;base64,");
        STANDARD.encode_string(asset, html);
        html.push_str(") format('woff2'); font-weight: ");
        html.push_str(weight);
        html.push_str("; font-style: normal; font-display: block; }\n");
    }
    html.push_str(
        "body { font-family: Vazirmatn, serif; }\nbdi[dir=ltr] { font-family: serif; }\n",
    );
}

fn append_run(html: &mut String, run: &InlineRun) {
    append_run_with_notes(html, run, &[], 0);
}

fn append_run_with_notes(
    html: &mut String,
    run: &InlineRun,
    notes: &[&BookNoteReference],
    offset: usize,
) {
    html.push_str("<bdi");
    attribute(
        html,
        "dir",
        match run.direction {
            TextDirection::Rtl => "rtl",
            TextDirection::Ltr => "ltr",
            TextDirection::Auto => "auto",
        },
    );
    if let Some(lang) = &run.lang {
        attribute(html, "lang", lang);
    }
    if let RunProtection::Protected(kind) = run.protection {
        attribute(
            html,
            "data-protected",
            match kind {
                ProtectedKind::Url => "url",
                ProtectedKind::Email => "email",
                ProtectedKind::Isbn => "isbn",
                ProtectedKind::Identifier => "identifier",
                ProtectedKind::Code => "code",
                ProtectedKind::FilePath => "file_path",
                ProtectedKind::ExplicitLatin => "explicit_latin",
                ProtectedKind::Provenance => "provenance",
            },
        );
    }
    html.push('>');
    let mut segment_start = offset;
    run.for_styled_text(|text, strong, em, script| {
        if strong {
            html.push_str("<strong>");
        }
        if em {
            html.push_str("<em>");
        }
        if let Some(script) = script {
            html.push('<');
            html.push_str(script.tag());
            html.push('>');
        }
        let segment_end = segment_start + text.len();
        let mut last = 0;
        for note in notes[notes.partition_point(|r| r.span.start < segment_start)..]
            .iter()
            .take_while(|r| r.span.start < segment_end)
        {
            let from = note.span.start - segment_start;
            let to = note.span.end - segment_start;
            escape(html, &text[last..from]);
            html.push_str("<a class=\"book-noteref\" role=\"doc-noteref\"");
            attribute(html, "id", &note_anchor("ref", &note.target_block_id));
            attribute(
                html,
                "href",
                &format!("#{}", note_anchor("body", &note.target_block_id)),
            );
            html.push('>');
            escape(html, &text[from..to]);
            html.push_str("</a>");
            last = to;
        }
        escape(html, &text[last..]);
        segment_start = segment_end;
        if let Some(script) = script {
            html.push_str("</");
            html.push_str(script.tag());
            html.push('>');
        }
        if em {
            html.push_str("</em>");
        }
        if strong {
            html.push_str("</strong>");
        }
    });
    html.push_str("</bdi>");
}

// Callers choose only fixed, reviewed attribute names.
fn attribute(html: &mut String, name: &str, value: &str) {
    html.push(' ');
    html.push_str(name);
    html.push_str("=\"");
    escape(html, value);
    html.push('"');
}

fn escape(html: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BookBlock, HeadingBlock, InlineRun, ParagraphBlock, ProtectedKind, SceneBreakBlock,
    };

    #[test]
    fn only_split_unambiguous_latin_prose_gets_an_outer_direction_group() {
        let auto = |text| {
            let mut run = InlineRun::persian(text);
            run.direction = TextDirection::Auto;
            run
        };
        let url = InlineRun::protected_ltr("https://example.invalid/x", ProtectedKind::Url);
        let mut book = BookIr::new("safe-layout", "کتاب");
        for (id, runs, quote) in [
            (
                "latin",
                vec![auto("“First, "), url.clone(), auto(". Last.”")],
                false,
            ),
            (
                "persian",
                vec![auto("اول، می‌رود "), url.clone(), auto(". پایان")],
                false,
            ),
            ("hebrew", vec![auto("פתח "), url.clone()], false),
            ("control", vec![auto("First\u{202e} "), url.clone()], false),
            (
                "explicit",
                vec![InlineRun::persian("First "), url.clone()],
                false,
            ),
            ("simple", vec![auto("Only one run.")], false),
            ("numeric", vec![auto("12 "), url.clone()], false),
            ("quote", vec![auto("Quotation "), url.clone()], true),
        ] {
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                id: id.into(),
                runs,
                quote,
            }));
        }
        let html = render_persian_book_html(&book).unwrap();
        assert!(html.contains(r#"<html lang="fa" dir="rtl">"#));
        assert_eq!(html.matches(r#"<span dir="ltr">"#).count(), 1);
        assert!(html.contains(r#"<p data-block-id="latin"><span dir="ltr"><bdi dir="auto""#));
        assert!(html.contains(r#"data-protected="url">https://example.invalid/x</bdi>"#));
        assert!(html.contains(r#"</bdi></span></p>"#));
        assert!(html.contains("می‌رود"));
    }

    #[test]
    fn book_note_links_use_safe_local_ids_and_leave_paper_profiles_byte_identical() {
        let mut book = BookIr::new("safe-book", "کتاب");
        let text = "یک1 بند";
        let target = "note onclick=\"bad\"#outside";
        book.blocks.extend([
            BookBlock::Paragraph(crate::ParagraphBlock {
                id: "body".into(),
                quote: false,
                runs: vec![InlineRun::persian(text)],
            }),
            BookBlock::Paragraph(crate::ParagraphBlock {
                id: target.into(),
                quote: false,
                runs: vec![InlineRun::persian("یادداشت")],
            }),
        ]);
        let original = book.clone();
        let start = text.find('1').unwrap();
        let reference = BookNoteReference {
            source_block_id: "body".into(),
            target_block_id: target.into(),
            span: crate::InlineSpan {
                start,
                end: start + 1,
            },
            label: "1".into(),
            endnote: false,
            separate_resource: false,
            return_span: None,
        };
        book.set_verified_note_references(vec![reference.clone()])
            .unwrap();
        let preview =
            render_persian_book_html_with_options(&book, BookHtmlOptions::default()).unwrap();
        assert_eq!(preview.matches("role=\"doc-noteref\"").count(), 1);
        assert!(preview.contains(&format!("href=\"#{}\"", note_anchor("body", target))));
        assert!(preview.contains(&format!("href=\"#{}\"", note_anchor("ref", target))));
        assert!(!preview.contains("href=\"#outside") && !preview.contains(" onclick=\"bad"));
        for profile in [
            BookPrintProfile::CompactPaperback,
            BookPrintProfile::LargeReading,
        ] {
            let options = BookHtmlOptions {
                print_profile: Some(profile),
                ..Default::default()
            };
            assert_eq!(
                render_persian_book_html_with_options(&original, options).unwrap(),
                render_persian_book_html_with_options(&book, options).unwrap()
            );
        }
        let mut malformed = original.clone();
        malformed.note_references = vec![BookNoteReference {
            span: crate::InlineSpan { start: 1, end: 2 },
            ..reference.clone()
        }];
        assert_eq!(
            malformed.validate(),
            Err(BookIrError::InvalidNoteReferences)
        );
        let mut duplicated = original.clone();
        duplicated
            .set_verified_note_references(vec![reference.clone(), reference])
            .unwrap();
        assert!(duplicated.note_references.is_empty());
    }

    #[test]
    fn print_keeps_protected_isbn_together_with_a_width_limit() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![
                InlineRun::persian("شناسهٔ کتاب "),
                InlineRun::protected_ltr("ISBN 978-1-4028-9462-6", ProtectedKind::Isbn),
                InlineRun::persian("، جدا از "),
                InlineRun::protected_ltr("https://example.com", ProtectedKind::Url),
            ],
        }));
        let html = render_persian_book_html(&book).unwrap();
        assert!(html.contains(r#"bdi[data-protected="isbn"] { display: inline-block; max-inline-size: 100%; overflow-wrap: anywhere; }"#));
        assert!(html.contains(r#"data-protected="isbn">ISBN 978-1-4028-9462-6</bdi>"#));
        assert!(html.contains(r#"data-protected="url">https://example.com</bdi>"#));
        assert!(!html.contains(r#"bdi[data-protected="url"] {"#));
    }

    #[test]
    fn print_profiles_change_only_styles_and_keep_content_offline() {
        let mut book = BookIr::new("novel", "باغ روشن");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![
                InlineRun::persian("او می‌رود به "),
                InlineRun::protected_ltr("https://example.com", ProtectedKind::Url),
            ],
        }));
        let baseline = render_persian_book_html(&book).unwrap();
        let compact =
            render_persian_book_html_with_print_profile(&book, BookPrintProfile::CompactPaperback)
                .unwrap();
        let large =
            render_persian_book_html_with_print_profile(&book, BookPrintProfile::LargeReading)
                .unwrap();
        assert!(!baseline.contains("@page"));
        assert!(compact.contains("size: 148mm 210mm; margin: 18mm 17mm 19mm;"));
        assert!(compact.contains("font-size: 11pt; line-height: 1.7;"));
        assert!(large.contains("size: 176mm 250mm; margin: 20mm 20mm 21mm;"));
        assert!(large.contains("font-size: 14pt; line-height: 1.8;"));
        for styled in [compact, large] {
            let (before_css, after_css) = styled.split_once("<style>").unwrap();
            assert_eq!(before_css, baseline.split_once("<style>").unwrap().0);
            let (_, body) = after_css.split_once("</style>").unwrap();
            assert_eq!(body, baseline.split_once("</style>").unwrap().1);
            assert!(body.contains("می‌رود به "));
            assert!(body.contains("data-block-id=\"p1\""));
            assert!(body.contains("data-protected=\"url\">https://example.com"));
        }
    }

    #[test]
    fn opting_into_vazirmatn_embeds_only_the_pinned_faces_and_keeps_body_unchanged() {
        use base64::{engine::general_purpose::STANDARD, Engine};

        let mut book = BookIr::new("novel", "شهر و باغ");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![
                InlineRun::persian("می‌رود به "),
                InlineRun::protected_ltr("https://example.com", ProtectedKind::Url),
            ],
        }));
        let print_profile = BookPrintProfile::LargeReading;
        let baseline = render_persian_book_html_with_print_profile(&book, print_profile).unwrap();
        let styled = render_persian_book_html_with_options(
            &book,
            BookHtmlOptions {
                print_profile: Some(print_profile),
                font_profile: BookFontProfile::Vazirmatn,
                ..BookHtmlOptions::default()
            },
        )
        .unwrap();

        let scheme = "url(data:font/woff2;base64,";
        let data = styled
            .split(scheme)
            .skip(1)
            .map(|part| STANDARD.decode(part.split_once(')').unwrap().0).unwrap())
            .collect::<Vec<_>>();
        let assets: [&[u8]; 2] = [
            include_bytes!("../assets/vazirmatn-nl/Vazirmatn-NL-Regular.woff2"),
            include_bytes!("../assets/vazirmatn-nl/Vazirmatn-NL-Bold.woff2"),
        ];
        assert_eq!(data.len(), assets.len(), "expected two embedded font faces");
        for (embedded, asset) in data.iter().zip(assets) {
            assert!(
                embedded == asset,
                "embedded font must match its pinned bytes"
            );
        }
        assert!(styled.contains("@page { size: 176mm 250mm;"));
        assert!(styled.contains("font-weight: 400;"));
        assert!(styled.contains("font-weight: 700;"));
        assert!(styled.contains("font-src data:;"));
        assert!(styled.contains("default-src 'none';"));
        assert!(styled.contains("bdi[dir=ltr] { font-family: serif; }"));
        assert!(styled.contains(include_str!("../assets/vazirmatn-nl/OFL.txt")));
        assert!(!styled.contains("src: url(https:"));
        assert!(!styled.contains("<script"));
        assert_eq!(
            styled.split_once("</head>").unwrap().1,
            baseline.split_once("</head>").unwrap().1
        );
        assert!(!baseline.contains(scheme));
        assert!(!baseline.contains("font-src data:;"));
        assert!(!render_persian_book_html(&book).unwrap().contains(scheme));
    }

    #[test]
    fn outer_folios_are_print_book_only_and_do_not_change_body_markup() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
            id: "opening".into(),
            level: 1,
            runs: vec![InlineRun::persian("فصل نخست")],
        }));
        let outer = BookHtmlOptions {
            print_folios: BookPrintFolios::Outer,
            print_profile: Some(BookPrintProfile::CompactPaperback),
            ..BookHtmlOptions::default()
        };
        assert_eq!(
            render_persian_book_html_with_options(&book, outer),
            Err(BookIrError::OuterFoliosRequirePrintBook)
        );
        let outer = BookHtmlOptions {
            chapter_layout: BookChapterLayout::PrintBook,
            print_margins: BookPrintMargins::Binding,
            ..outer
        };
        let default = render_persian_book_html_with_options(
            &book,
            BookHtmlOptions {
                print_folios: BookPrintFolios::Centered,
                ..outer
            },
        )
        .unwrap();
        let preview = render_persian_book_html_with_options(&book, outer).unwrap();
        assert_eq!(preview.replacen(OUTER_FOLIO_STYLE, "", 1), default);
        assert!(OUTER_FOLIO_STYLE.contains("@page :left {"));
        assert!(OUTER_FOLIO_STYLE.contains("@page :right {"));
        assert!(OUTER_FOLIO_STYLE.contains("@page :first {"));
    }

    #[test]
    fn binding_margins_only_add_mirrored_page_rules_for_supported_trim() {
        let book = BookIr::new("novel", "شهر و باغ");
        let options = BookHtmlOptions {
            print_margins: BookPrintMargins::Binding,
            ..BookHtmlOptions::default()
        };
        assert_eq!(
            render_persian_book_html_with_options(&book, options),
            Err(BookIrError::PrintBindingMarginsRequirePaper)
        );
        for (profile, inner, outer) in [
            (BookPrintProfile::CompactPaperback, 20, 14),
            (BookPrintProfile::LargeReading, 23, 17),
        ] {
            let baseline = render_persian_book_html_with_print_profile(&book, profile).unwrap();
            let with_binding = render_persian_book_html_with_options(
                &book,
                BookHtmlOptions {
                    print_profile: Some(profile),
                    ..options
                },
            )
            .unwrap();
            let rules = BookPrintMargins::Binding.css(profile);
            assert!(rules.contains(&format!(
                "@page :left {{ margin-left: {outer}mm; margin-right: {inner}mm; }}"
            )));
            assert!(rules.contains(&format!(
                "@page :right {{ margin-left: {inner}mm; margin-right: {outer}mm; }}"
            )));
            assert_eq!(with_binding.replacen(rules, "", 1), baseline);
        }
    }

    #[test]
    fn short_print_scene_rule_does_not_replace_authored_text_or_mutate_the_book() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        for (id, marker) in [("plain", None), ("authored", Some("⁂ نیم‌فاصله <&>"))] {
            book.blocks
                .push(BookBlock::SceneBreak(crate::SceneBreakBlock {
                    id: id.into(),
                    marker: marker.map(str::to_owned),
                }));
        }
        let options = BookHtmlOptions {
            print_scene_break: BookPrintSceneBreak::ShortRule,
            ..BookHtmlOptions::default()
        };
        assert_eq!(
            render_persian_book_html_with_options(&book, options),
            Err(BookIrError::PrintSceneRuleRequiresPaper)
        );
        for profile in [
            BookPrintProfile::CompactPaperback,
            BookPrintProfile::LargeReading,
        ] {
            let baseline = render_persian_book_html_with_print_profile(&book, profile).unwrap();
            let styled = render_persian_book_html_with_options(
                &book,
                BookHtmlOptions {
                    print_profile: Some(profile),
                    ..options
                },
            )
            .unwrap();
            assert!(styled.contains(PRINT_SCENE_RULE_STYLE));
            assert_eq!(styled.replacen(PRINT_SCENE_RULE_STYLE, "", 1), baseline);
            assert!(styled.contains("⁂ نیم‌فاصله &lt;&amp;&gt;"));
            assert!(styled.contains(r#"<hr class="scene-break" data-block-id="plain">"#));
            assert!(styled.contains(r#"role="separator" data-block-id="authored">"#));
        }
    }

    #[test]
    fn larger_print_text_changes_only_the_prose_for_each_existing_trim() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![InlineRun::persian("می‌رود.")],
        }));
        let options = BookHtmlOptions {
            print_text: BookPrintText::Larger,
            ..BookHtmlOptions::default()
        };
        assert_eq!(
            render_persian_book_html_with_options(&book, options),
            Err(BookIrError::PrintTextRequiresPaper)
        );
        for (profile, size) in [
            (
                BookPrintProfile::CompactPaperback,
                "13pt; line-height: 1.85",
            ),
            (BookPrintProfile::LargeReading, "16pt; line-height: 1.9"),
        ] {
            let baseline = render_persian_book_html_with_print_profile(&book, profile).unwrap();
            let styled = render_persian_book_html_with_options(
                &book,
                BookHtmlOptions {
                    print_profile: Some(profile),
                    ..options
                },
            )
            .unwrap();
            let only_change = BookPrintText::Larger.css(profile);
            assert!(only_change.contains(size));
            assert!(only_change.contains("@media print { main > p[data-block-id]"));
            assert_eq!(styled.replacen(only_change, "", 1), baseline);
        }
    }

    #[test]
    fn tighter_book_lines_are_b5_only_and_leave_screen_and_prose_unchanged() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![InlineRun::persian("نیم‌فاصله و نشانهٔ فارسی.")],
        }));
        let default = BookHtmlOptions {
            print_profile: Some(BookPrintProfile::LargeReading),
            ..BookHtmlOptions::default()
        };
        let options = BookHtmlOptions {
            print_text: BookPrintText::TighterB5,
            ..default
        };
        let css = "\n@media print { body { line-height: 1.76; } }\n";
        let baseline = render_persian_book_html_with_options(&book, default).unwrap();
        let chosen = render_persian_book_html_with_options(&book, options).unwrap();
        assert_eq!(chosen.matches(css).count(), 1);
        assert!(chosen.contains("font-size: 14pt; line-height: 1.8;"));
        assert_eq!(chosen.replacen(css, "", 1), baseline);
        for paper in [None, Some(BookPrintProfile::CompactPaperback)] {
            assert_eq!(
                render_persian_book_html_with_options(
                    &book,
                    BookHtmlOptions {
                        print_profile: paper,
                        ..options
                    }
                ),
                Err(BookIrError::TighterPrintTextRequiresB5)
            );
        }
    }

    #[test]
    fn first_line_indent_is_opt_in_print_only_and_requires_paper() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p1".into(),
            runs: vec![InlineRun::persian("می‌رود.")],
        }));
        let options = BookHtmlOptions {
            paragraph_style: BookParagraphStyle::FirstLine,
            ..BookHtmlOptions::default()
        };
        assert_eq!(
            render_persian_book_html_with_options(&book, options),
            Err(BookIrError::ParagraphStyleRequiresPaper)
        );
        let paper = BookPrintProfile::CompactPaperback;
        let baseline = render_persian_book_html_with_print_profile(&book, paper).unwrap();
        let styled = render_persian_book_html_with_options(
            &book,
            BookHtmlOptions {
                print_profile: Some(paper),
                ..options
            },
        )
        .unwrap();
        assert_eq!(styled.replacen(FIRST_LINE_STYLE, "", 1), baseline);
    }

    #[test]
    fn print_keeps_scene_markers_with_surrounding_text() {
        let html = render_persian_book_html(&BookIr::new("novel", "باغ روشن")).unwrap();
        let (_, print_css) = html.split_once("@media print").unwrap();
        assert!(
            print_css
                .contains(".scene-break { break-before: avoid-page; break-after: avoid-page; }"),
            "the print profile should discourage a page break on either side of a scene marker"
        );
    }

    #[test]
    fn print_book_keeps_only_small_scene_openings_without_touching_story_order() {
        let mut book = BookIr::new("novel", "باغ روشن");
        let chapter = |id: &str| {
            BookBlock::ChapterHeading(HeadingBlock {
                id: id.into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل")],
            })
        };
        let scene = |id: &str, marker: Option<&str>| {
            BookBlock::SceneBreak(SceneBreakBlock {
                id: id.into(),
                marker: marker.map(str::to_owned),
            })
        };
        let para = |id: &str, lines: &[&str]| {
            BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: id.into(),
                runs: lines.iter().map(|line| InlineRun::persian(*line)).collect(),
            })
        };
        let long = "پارگراف بلند ".repeat(45);
        book.blocks = vec![
            chapter("first"),
            scene("short", Some("⁂")),
            para("short-text", &["یک\r", "\nدو\r\nسه"]),
            scene("long", None),
            para("long-text", &[&long]),
            scene("many-lines", None),
            para("many-text", &["۱\n۲\n۳\n۴"]),
            scene("tab", Some("***")),
            para("tab-text", &["راوی\tگفت"]),
            scene("long-marker", Some("آ\nب")),
            para("long-marker-text", &["متن کوتاه"]),
            scene("plain", None),
            para("plain-text", &["خط مستقل"]),
            scene("before-heading", None),
            chapter("next"),
            scene("at-end", Some("*")),
        ];
        let before = book.clone();
        let opts = BookHtmlOptions {
            print_profile: Some(BookPrintProfile::CompactPaperback),
            print_text: BookPrintText::Larger,
            paragraph_style: BookParagraphStyle::FirstLine,
            ..BookHtmlOptions::default()
        };
        let continuous = render_html(&book, opts).unwrap();
        assert!(!continuous.contains(r#"class="scene-print-pair""#));
        let html = render_html(
            &book,
            BookHtmlOptions {
                chapter_layout: BookChapterLayout::PrintBook,
                ..opts
            },
        )
        .unwrap();
        assert_eq!(html.matches(r#"class="scene-print-pair""#).count(), 2);
        for id in ["short", "plain"] {
            let start = html.find(&format!(r#"data-block-id="{id}""#)).unwrap();
            let prefix = &html[..start];
            assert!(prefix
                .lines()
                .rev()
                .take(2)
                .any(|line| line == r#"<div class="scene-print-pair">"#));
            let (body, _) = html[start..].split_once("</p>\n</div>").unwrap();
            assert!(body.contains(&format!(r#"data-block-id="{id}-text""#)));
        }
        let rendered_ids = |source: &str| {
            source
                .split(r#"data-block-id=""#)
                .skip(1)
                .map(|part| part.split('"').next().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(rendered_ids(&html), rendered_ids(&continuous));
        assert_eq!(book, before);
    }

    #[test]
    fn offline_html_preserves_book_order_and_mixed_script() {
        let mut book = BookIr::new("novel", "شهر و باغ");
        book.author = Some("شیرین".into());
        book.blocks = vec![
            BookBlock::ChapterHeading(HeadingBlock {
                id: "chapter-1".into(),
                level: 2,
                runs: vec![InlineRun::persian("فصل اول")],
            }),
            BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "paragraph-a".into(),
                runs: vec![
                    InlineRun::persian("او به "),
                    InlineRun::protected_ltr("https://example.com/a?x=1&y=2", ProtectedKind::Url),
                    InlineRun::persian(" می‌رود."),
                ],
            }),
            BookBlock::SceneBreak(SceneBreakBlock {
                id: "scene-a".into(),
                marker: Some("⁂".into()),
            }),
        ];
        let html = render_persian_book_html(&book).unwrap();
        assert_eq!(html, render_persian_book_html(&book).unwrap());
        assert!(html.contains("<html lang=\"fa\" dir=\"rtl\">"));
        assert!(html.contains("<title>شهر و باغ</title>"));
        assert!(html.contains("شیرین"));
        assert!(html.contains("<bdi dir=\"ltr\" lang=\"en-US\" data-protected=\"url\">https://example.com/a?x=1&amp;y=2</bdi>"));
        assert!(html.contains(" می‌رود."));
        assert!(html.contains("⁂"));
        let order = ["chapter-1", "paragraph-a", "scene-a"]
            .map(|id| html.find(&format!("data-block-id=\"{id}\"")).unwrap());
        assert!(order[0] < order[1] && order[1] < order[2]);
        assert!(!html.contains("<script"));
        assert!(!html.contains("href="));
    }

    #[test]
    fn chapter_navigation_is_local_stable_and_screen_only() {
        let mut book = BookIr::new("novel", "باغ روشن");
        let titles = [
            ("a", 1, "<فصل نخست>"),
            ("nested", 2, "بخش نخست"),
            ("b", 1, "فصل دوم"),
        ];
        for (id, level, title) in titles {
            book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
                id: id.into(),
                level,
                runs: vec![InlineRun::persian(title)],
            }));
        }
        let profile = BookPrintProfile::CompactPaperback;
        let html = render_persian_book_html_with_print_profile(&book, profile).unwrap();
        let (_, nav_and_body) = html.split_once("<nav ").expect("chapter navigation");
        let (nav, body) = nav_and_body.split_once("</nav>").unwrap();
        assert_eq!(nav.matches("href=\"#book-chapter-").count(), 2);
        assert!(
            nav.contains("href=\"#book-chapter-61\"") && body.contains("id=\"book-chapter-61\"")
        );
        assert!(
            nav.contains("href=\"#book-chapter-62\"") && body.contains("id=\"book-chapter-62\"")
        );
        assert!(!nav.contains("بخش نخست"));
        assert!(nav.contains("&lt;فصل نخست&gt;"));
        assert!(!html.contains("<فصل نخست>"));
        assert!(html.contains("@media print { .book-chapters { display: none !important; } }"));
        let BookBlock::ChapterHeading(first) = &mut book.blocks[0] else {
            panic!("heading");
        };
        first.runs[0].text = "فصل تازه".into();
        let renamed = render_persian_book_html(&book).unwrap();
        assert!(renamed.contains("href=\"#book-chapter-61\"") && renamed.contains("فصل تازه"));
    }

    #[test]
    fn html_escapes_text_metadata_and_attributes() {
        let mut book = BookIr::new("book\"&<", "عنوان <آزمایش> & متن");
        book.author = Some("نویسنده <نام>".into());
        let mut run = InlineRun::persian("«نشان» <tag> & 'متن'");
        run.lang = Some("fa\" & demo".into());
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p\"<>".into(),
            runs: vec![run],
        }));
        let html = render_persian_book_html(&book).unwrap();
        assert!(html.contains("data-book-id=\"book&quot;&amp;&lt;\""));
        assert!(html.contains("data-block-id=\"p&quot;&lt;&gt;\""));
        assert!(html.contains("lang=\"fa&quot; &amp; demo\""));
        assert!(html.contains("عنوان &lt;آزمایش&gt; &amp; متن"));
        assert!(html.contains("نویسنده &lt;نام&gt;"));
        assert!(html.contains("«نشان» &lt;tag&gt; &amp; &#39;متن&#39;"));
        assert!(!html.contains("<tag>"));
    }

    #[test]
    fn html_rejects_an_unsupported_book_schema() {
        let mut book = BookIr::new("book", "نمونه");
        book.schema_version = 999;
        assert_eq!(
            render_persian_book_html(&book),
            Err(BookIrError::UnsupportedSchema(999))
        );
    }

    #[test]
    fn print_book_opens_root_chapters_not_nested_headings() {
        let heading = |id: &str, level, text| {
            BookBlock::ChapterHeading(HeadingBlock {
                id: id.into(),
                level,
                runs: vec![InlineRun::persian(text)],
            })
        };
        let mut book = BookIr::new("probe", "آزمون");
        book.author = Some("نمونهٔ ساختگی".into());
        book.blocks = vec![
            heading("ch-1", 1, "فصل نخست"),
            heading("nested-1", 2, "زیربخش نخست"),
            heading("ch-2", 1, "فصل دوم"),
        ];
        let paper = Some(BookPrintProfile::CompactPaperback);
        let print = BookChapterLayout::PrintBook;
        let html = render_persian_book_html_with_chapter_layout(&book, paper, print).unwrap();
        assert_eq!(html.matches("data-print-chapter=\"new-page\"").count(), 2);
        assert!(html.contains("<h3 data-block-id=\"nested-1\"><bdi"));
        assert!(html.contains("<header class=\"print-book-cover\">"));
        assert!(html.contains("class=\"author\">نمونهٔ ساختگی"));
        assert!(html.contains("@page:first"));
        assert!(html.contains("content: counter(page, persian)"));
        assert!(html.contains("break-before: page;"));
        assert!(html.contains("href=\"#book-chapter-63682d31\""));
        assert!(html.contains("id=\"book-chapter-63682d31\""));
        let with_font = render_persian_book_html_with_options(
            &book,
            BookHtmlOptions {
                print_profile: paper,
                font_profile: BookFontProfile::Vazirmatn,
                chapter_layout: print,
                ..BookHtmlOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            html.split_once("</head>").unwrap().1,
            with_font.split_once("</head>").unwrap().1
        );
        assert!(with_font.contains("font-src data:;"));
        assert_eq!(with_font.matches("url(data:font/woff2;base64,").count(), 2);
        assert!(with_font.contains("counter(page, persian)"));
        assert!(with_font.contains("@media print { .book-chapters { display: none !important; } }"));

        assert_eq!(
            render_persian_book_html_with_chapter_layout(&book, None, print),
            Err(BookIrError::PrintBookRequiresPaper)
        );
        book.blocks.swap(0, 1);
        assert_eq!(
            render_persian_book_html_with_chapter_layout(&book, paper, print),
            Err(BookIrError::PrintBookRequiresTitleAndOpeningChapter)
        );
        assert!(
            render_persian_book_html(&book).is_ok(),
            "continuous preview still works"
        );
    }
}
