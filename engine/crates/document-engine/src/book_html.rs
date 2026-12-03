//! Offline semantic HTML for the Persian publishing pipeline.
//!
//! The renderer consumes Book IR without mutating it. Manuscript text is never
//! interpreted as markup, and this layer does not load fonts, assets or scripts.

use crate::{
    BookBlock, BookIr, BookIrError, InlineRun, ProtectedKind, RunProtection, TextDirection,
};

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

/// Render the same validated Book IR with only print styles specialized.
pub fn render_persian_book_html_with_print_profile(
    book: &BookIr,
    profile: BookPrintProfile,
) -> Result<String, BookIrError> {
    render_html(book, Some(profile))
}

/// Render a validated Book IR as a self-contained, read-only HTML document.
///
/// Protected URLs, email addresses and other technical runs remain selectable
/// text; they are not turned into active links. Layout here is an offline
/// baseline, not a paginated PDF or a professional typography profile.
pub fn render_persian_book_html(book: &BookIr) -> Result<String, BookIrError> {
    render_html(book, None)
}

fn render_html(book: &BookIr, profile: Option<BookPrintProfile>) -> Result<String, BookIrError> {
    book.validate()?;
    let mut html = String::new();
    html.push_str("<!doctype html>\n<html lang=\"fa\" dir=\"rtl\">\n<head>\n");
    html.push_str("<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">\n");
    html.push_str("<title>");
    escape(&mut html, &book.title);
    html.push_str("</title>\n<style>");
    html.push_str(STYLE);
    if let Some(profile) = profile {
        html.push_str(profile.css());
    }
    html.push_str("</style>\n</head>\n<body>\n<main");
    attribute(&mut html, "data-book-id", &book.id);
    html.push_str(">\n<header><h1>");
    escape(&mut html, &book.title);
    html.push_str("</h1>");
    if let Some(author) = &book.author {
        html.push_str("<p class=\"author\">");
        escape(&mut html, author);
        html.push_str("</p>");
    }
    html.push_str("</header>\n");

    for block in &book.blocks {
        let (tag, runs) = match block {
            BookBlock::ChapterHeading(heading) => {
                let tag = match heading.level {
                    0..=2 => "h2",
                    3 => "h3",
                    4 => "h4",
                    5 => "h5",
                    _ => "h6",
                };
                (tag, heading.runs.as_slice())
            }
            BookBlock::Paragraph(paragraph) => ("p", paragraph.runs.as_slice()),
            BookBlock::SceneBreak(scene) => {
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
        html.push('<');
        html.push_str(tag);
        attribute(&mut html, "data-block-id", block.id());
        html.push('>');
        for run in runs {
            append_run(&mut html, run);
        }
        html.push_str("</");
        html.push_str(tag);
        html.push_str(">\n");
    }
    html.push_str("</main>\n</body>\n</html>\n");
    Ok(html)
}

fn append_run(html: &mut String, run: &InlineRun) {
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
    escape(html, &run.text);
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
    fn print_profiles_change_only_styles_and_keep_content_offline() {
        let mut book = BookIr::new("novel", "باغ روشن");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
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
    fn html_escapes_text_metadata_and_attributes() {
        let mut book = BookIr::new("book\"&<", "عنوان <آزمایش> & متن");
        book.author = Some("نویسنده <نام>".into());
        let mut run = InlineRun::persian("«نشان» <tag> & 'متن'");
        run.lang = Some("fa\" & demo".into());
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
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
}
