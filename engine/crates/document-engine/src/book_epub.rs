//! Reflowable Persian EPUB authored from canonical, already translated Book IR.
//! Source-aware EPUB import/rebuild is a separate path and never uses this.
use crate::book_html::{VAZIRMATN_BOLD, VAZIRMATN_LICENSE, VAZIRMATN_REGULAR};
use crate::{
    BookBlock, BookFontProfile, BookIr, DocumentError, HeadingBlock, InlineRun, TextDirection,
};
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, DateTime, ZipWriter};

const START: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
const XHTML: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="fa" lang="fa" dir="rtl">"#;
const CSS: &str = "body {text-align:start; line-height:1.75} p {white-space:pre-wrap} .scene-break {text-align:center; margin:1.5em 0}";

const EMBEDDED_CSS: &str = r#"
@font-face {font-family:"Vazirmatn NL"; src:url("fonts/Vazirmatn-NL-Regular.woff2") format("woff2"); font-weight:400; font-style:normal}
@font-face {font-family:"Vazirmatn NL"; src:url("fonts/Vazirmatn-NL-Bold.woff2") format("woff2"); font-weight:700; font-style:normal}
body {font-family:"Vazirmatn NL", serif}
bdi[dir=ltr] {font-family:serif}
"#;
const EMBEDDED_FACES: [(&str, &[u8]); 2] = [
    ("fonts/Vazirmatn-NL-Regular.woff2", VAZIRMATN_REGULAR),
    ("fonts/Vazirmatn-NL-Bold.woff2", VAZIRMATN_BOLD),
];
const STYLESHEET: &str = r#"<link rel="stylesheet" href="book.css" type="text/css"/>"#;

/// Construct the complete EPUB before the project replaces an export file.
/// `modified` is the latest persisted book revision time, not the current
/// export time, so regeneration of the same book is byte reproducible.
pub fn render_persian_book_epub(book: &BookIr, modified: &str) -> Result<Vec<u8>, DocumentError> {
    render_persian_book_epub_with_font(book, modified, BookFontProfile::System)
}

/// Author the same reflowable book with an explicit optional, local font profile.
pub fn render_persian_book_epub_with_font(
    book: &BookIr,
    modified: &str,
    font_profile: BookFontProfile,
) -> Result<Vec<u8>, DocumentError> {
    render_authored_book_epub(book, modified, font_profile, false)
}

/// Authored Markdown prose uses the revised, explicitly marked head-title profile
/// so the pinned reader cannot create phantom editor chapters on re-import.
pub fn render_persian_prose_markdown_epub(
    book: &BookIr,
    modified: &str,
    font_profile: BookFontProfile,
) -> Result<Vec<u8>, DocumentError> {
    render_authored_book_epub(book, modified, font_profile, true)
}

pub(crate) const AUTHORED_TITLE_VERSION: &str =
    r#"<title data-literary-engine-title="markdown-prose-v1">"#;

fn render_authored_book_epub(
    book: &BookIr,
    modified: &str,
    font_profile: BookFontProfile,
    markdown_prose: bool,
) -> Result<Vec<u8>, DocumentError> {
    let embed_font = font_profile == BookFontProfile::Vazirmatn;
    book.validate()
        .map_err(|error| invalid(format!("invalid Book IR: {error:?}")))?;
    let timestamp = modified.as_bytes();
    if timestamp.len() != 20
        || !timestamp
            .iter()
            .enumerate()
            .all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                10 => *byte == b'T',
                13 | 16 => *byte == b':',
                19 => *byte == b'Z',
                _ => byte.is_ascii_digit(),
            })
    {
        return Err(invalid("expected a UTC publication revision timestamp"));
    }
    if !valid_text(&book.title)
        || book.title.trim().is_empty()
        || book
            .author
            .as_deref()
            .is_some_and(|author| !valid_text(author))
    {
        return Err(invalid("invalid EPUB title or author"));
    }

    let mut starts = Vec::new();
    for (index, block) in book.blocks.iter().enumerate() {
        if let BookBlock::ChapterHeading(heading) = block {
            if heading.level == 1 {
                starts.push(index);
            } else if !(2..=6).contains(&heading.level) {
                return Err(invalid("EPUB heading level must be 1 through 6"));
            }
        }
        let runs = match block {
            BookBlock::ChapterHeading(heading) => &heading.runs,
            BookBlock::Paragraph(paragraph) => &paragraph.runs,
            BookBlock::SceneBreak(scene) => {
                if scene
                    .marker
                    .as_deref()
                    .is_some_and(|value| !valid_text(value))
                {
                    return Err(invalid("invalid EPUB scene break"));
                }
                continue;
            }
        };
        let prose = matches!(block, BookBlock::Paragraph(_));
        if !runs.iter().any(|run| !run.text.trim().is_empty())
            || runs.iter().any(|run| {
                !valid_xml_text(&run.text, prose)
                    || run.lang.as_deref().is_some_and(|lang| !valid_lang(lang))
            })
        {
            return Err(invalid("empty EPUB block or unsupported XML text/language"));
        }
    }
    if starts.first() != Some(&0) {
        return Err(invalid("authored EPUB requires an opening chapter heading"));
    }
    if markdown_prose && starts.len() > 64 {
        return Err(invalid("prose Markdown EPUB is limited to 64 chapters"));
    }
    starts.push(book.blocks.len());

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    // OCF requires mimetype first, uncompressed and without ZIP extra data.
    entry(
        &mut zip,
        "mimetype",
        "application/epub+zip",
        CompressionMethod::Stored,
    )?;
    entry(
        &mut zip,
        "META-INF/container.xml",
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="EPUB/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#
        ),
        CompressionMethod::Deflated,
    )?;
    let mut css = if embed_font {
        format!("{CSS}{EMBEDDED_CSS}")
    } else {
        CSS.into()
    };
    if book.has_quotes() {
        css.push_str("\nblockquote { margin-block: 1em; margin-inline: 1em; }\nblockquote > p { margin: 0; text-indent: 0; }\n");
    }
    entry(&mut zip, "EPUB/book.css", &css, CompressionMethod::Deflated)?;
    if embed_font {
        entry(
            &mut zip,
            "META-INF/Vazirmatn-OFL.txt",
            VAZIRMATN_LICENSE,
            CompressionMethod::Deflated,
        )?;
        for (face, bytes) in EMBEDDED_FACES {
            entry_bytes(
                &mut zip,
                &format!("EPUB/{face}"),
                bytes,
                CompressionMethod::Stored,
            )?;
        }
    }

    let identifier_kind = if markdown_prose {
        "book-prose-v1"
    } else {
        "book"
    };
    let mut package = format!(
        r#"{START}<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book-id" xml:lang="fa"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="book-id">urn:literary-engine:{identifier_kind}:{}"#,
        anchor(&book.id)
    );
    package.push_str("</dc:identifier><dc:title>");
    escape(&mut package, &book.title);
    package.push_str("</dc:title><dc:language>fa</dc:language>");
    if let Some(author) = book
        .author
        .as_ref()
        .filter(|author| !author.trim().is_empty())
    {
        package.push_str("<dc:creator>");
        escape(&mut package, author);
        package.push_str("</dc:creator>");
    }
    write!(package, r#"<meta property="dcterms:modified">{modified}</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="style" href="book.css" media-type="text/css"/>"#).unwrap();

    if embed_font {
        for (index, (face, _)) in EMBEDDED_FACES.iter().enumerate() {
            write!(
                package,
                r#"<item id="font-{index}" href="{face}" media-type="font/woff2"/>"#
            )
            .unwrap();
        }
    }
    let nav_stylesheet = if embed_font { STYLESHEET } else { "" };
    let mut nav = format!(
        r#"{START}{XHTML}<head><title>فهرست فصل‌ها</title>{nav_stylesheet}</head><body><nav epub:type="toc" id="toc"><h1>فهرست فصل‌ها</h1><ol>"#
    );
    let mut spine = String::from(r#"<spine page-progression-direction="rtl">"#);
    for (index, range) in starts.windows(2).enumerate() {
        let n = index + 1;
        let blocks = &book.blocks[range[0]..range[1]];
        let BookBlock::ChapterHeading(heading) = &blocks[0] else {
            unreachable!()
        };
        let name = format!("chapter-{n}.xhtml");
        let chapter_id = anchor(&heading.id);
        write!(
            package,
            r#"<item id="chapter-{n}" href="{name}" media-type="application/xhtml+xml"/>"#
        )
        .unwrap();
        write!(spine, r#"<itemref idref="chapter-{n}"/>"#).unwrap();
        write!(nav, r#"<li><a href="{name}#{chapter_id}">"#).unwrap();
        heading_label(&mut nav, heading);
        nav.push_str("</a></li>");

        let title_tag = if markdown_prose {
            AUTHORED_TITLE_VERSION
        } else {
            "<title>"
        };
        let mut html = format!("{START}{XHTML}<head>{title_tag}");
        heading_label(&mut html, heading);
        html.push_str("</title>");
        html.push_str(STYLESHEET);
        html.push_str(r#"</head><body><section epub:type="chapter">"#);
        for block in blocks {
            let (tag, runs) = match block {
                BookBlock::ChapterHeading(h) => (
                    ["h1", "h2", "h3", "h4", "h5", "h6"][usize::from(h.level - 1)],
                    &h.runs,
                ),
                BookBlock::Paragraph(p) => (if p.quote { "blockquote" } else { "p" }, &p.runs),
                BookBlock::SceneBreak(scene) => {
                    write!(
                        html,
                        r#"<p id="{}" class="scene-break">"#,
                        anchor(&scene.id)
                    )
                    .unwrap();
                    escape(&mut html, scene.marker.as_deref().unwrap_or("***"));
                    html.push_str("</p>\n");
                    continue;
                }
            };
            write!(html, r#"<{tag} id="{}">"#, anchor(block.id())).unwrap();
            if tag == "blockquote" {
                html.push_str("<p>");
            }
            let mut previous_cr = false;
            for run in runs {
                append_run(&mut html, run, &mut previous_cr);
            }
            if tag == "blockquote" {
                html.push_str("</p>");
            }
            writeln!(html, "</{tag}>").unwrap();
        }
        html.push_str("</section></body></html>");
        if markdown_prose && html.len() > 512 * 1024 {
            return Err(invalid(
                "a translated Markdown EPUB chapter exceeds the 512 KiB proof bound",
            ));
        }
        entry(
            &mut zip,
            &format!("EPUB/{name}"),
            &html,
            CompressionMethod::Deflated,
        )?;
    }
    spine.push_str("</spine>");
    package.push_str("</manifest>");
    package.push_str(&spine);
    package.push_str("</package>");
    nav.push_str("</ol></nav></body></html>");
    entry(
        &mut zip,
        "EPUB/nav.xhtml",
        &nav,
        CompressionMethod::Deflated,
    )?;
    entry(
        &mut zip,
        "EPUB/package.opf",
        &package,
        CompressionMethod::Deflated,
    )?;
    Ok(zip.finish().map_err(DocumentError::Zip)?.into_inner())
}

fn invalid(message: impl Into<String>) -> DocumentError {
    DocumentError::InvalidStructure(message.into())
}

fn valid_text(value: &str) -> bool {
    valid_xml_text(value, false)
}

fn valid_xml_text(value: &str, allow_carriage_return: bool) -> bool {
    value.chars().all(|c| {
        (allow_carriage_return && c == '\r')
            || matches!(c, '\t' | '\n' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
    })
}

fn valid_lang(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && value.split('-').all(|part| {
            !part.is_empty() && part.len() <= 8 && part.bytes().all(|c| c.is_ascii_alphanumeric())
        })
}

/// An injective XML ID, not dependent on the revision's visible prose.
fn anchor(id: &str) -> String {
    let mut result = String::from("b-");
    for byte in id.bytes() {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn heading_label(output: &mut String, heading: &HeadingBlock) {
    for run in &heading.runs {
        escape(output, &run.text);
    }
}

fn append_run(output: &mut String, run: &InlineRun, previous_cr: &mut bool) {
    let wrap = run.direction != TextDirection::Rtl
        || run
            .lang
            .as_deref()
            .is_some_and(|lang| lang != "fa" && lang != "fa-IR");
    if wrap {
        let direction = match run.direction {
            TextDirection::Rtl => "rtl",
            TextDirection::Ltr => "ltr",
            TextDirection::Auto => "auto",
        };
        write!(output, r#"<bdi dir="{direction}""#).unwrap();
        if let Some(lang) = &run.lang {
            // valid_lang accepted only a bounded ASCII tag.
            write!(output, r#" lang="{lang}" xml:lang="{lang}""#).unwrap();
        }
        output.push('>');
    }
    run.for_styled_text(|text, strong, em, script| {
        if strong {
            output.push_str("<strong>");
        }
        if em {
            output.push_str("<em>");
        }
        if let Some(script) = script {
            output.push('<');
            output.push_str(script.tag());
            output.push('>');
        }
        append_text_with_breaks(output, text, previous_cr);
        if let Some(script) = script {
            output.push_str("</");
            output.push_str(script.tag());
            output.push('>');
        }
        if em {
            output.push_str("</em>");
        }
        if strong {
            output.push_str("</strong>");
        }
    });
    if wrap {
        output.push_str("</bdi>");
    }
}

// CRLF is one soft break even when an emphasis or direction boundary divides it.
fn append_text_with_breaks(output: &mut String, text: &str, previous_cr: &mut bool) {
    let mut start = 0;
    for (offset, marker) in text.match_indices(['\r', '\n']) {
        if offset > start {
            escape(output, &text[start..offset]);
            *previous_cr = false;
        }
        if marker == "\r" || !*previous_cr {
            output.push_str("<br/>");
        }
        *previous_cr = marker == "\r";
        start = offset + 1;
    }
    if start < text.len() {
        escape(output, &text[start..]);
        *previous_cr = false;
    }
}

fn escape(output: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            _ => output.push(ch),
        }
    }
}

fn entry(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &str,
    method: CompressionMethod,
) -> Result<(), DocumentError> {
    entry_bytes(zip, name, data.as_bytes(), method)
}

fn entry_bytes(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    data: &[u8],
    method: CompressionMethod,
) -> Result<(), DocumentError> {
    zip.start_file(
        name,
        SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(DateTime::default())
            .unix_permissions(0o644),
    )
    .map_err(DocumentError::Zip)?;
    zip.write_all(data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HeadingBlock, ParagraphBlock, ProtectedKind};
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn ocf_mime_and_stable_fragment_ids_are_deterministic_and_target_real_blocks() {
        let mut book = BookIr::new("safe-id", "آزمون & نمونه");
        book.blocks = vec![
            BookBlock::ChapterHeading(HeadingBlock {
                id: "original-chapter:heading".into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل <یک>")],
            }),
            BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "original:publication-part-2".into(),
                runs: vec![
                    InlineRun::persian("می‌رود.\nنشانی "),
                    InlineRun::protected_ltr("https://example.com/a?b=c&d=e", ProtectedKind::Url),
                ],
            }),
        ];
        let bytes = render_persian_book_epub(&book, "2026-12-04T12:53:00Z").unwrap();
        assert_eq!(
            bytes,
            render_persian_book_epub(&book, "2026-12-04T12:53:00Z").unwrap()
        );
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mimetype = zip.by_index(0).unwrap();
        assert_eq!(mimetype.name().unwrap(), "mimetype");
        assert_eq!(mimetype.compression(), CompressionMethod::Stored);
        assert!(mimetype.extra_data().is_none_or(|bytes| bytes.is_empty()));
        drop(mimetype);
        let mut read = |name| {
            let mut s = String::new();
            zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let chapter = read("EPUB/chapter-1.xhtml");
        let nav = read("EPUB/nav.xhtml");
        let package = read("EPUB/package.opf");
        let id = anchor("original-chapter:heading");
        assert!(nav.contains(&format!("chapter-1.xhtml#{id}")));
        assert!(chapter.contains(&format!("id=\"{id}\">فصل &lt;یک&gt;")));
        assert!(chapter.contains(&format!(
            "id=\"{}\">می‌رود.<br/>نشانی ",
            anchor("original:publication-part-2")
        )));
        assert!(chapter.contains("dir=\"ltr\""));
        assert!(chapter.contains("https://example.com/a?b=c&amp;d=e"));
        assert!(package.contains("آزمون &amp; نمونه"));
        assert!(package.contains("page-progression-direction=\"rtl\""));
        assert!(!chapter.contains("<script"));
        book.blocks[0] = BookBlock::ChapterHeading(HeadingBlock {
            id: "original-chapter:heading".into(),
            level: 1,
            runs: vec![InlineRun::persian("عنوان ویرایش‌شده")],
        });
        let mut amended = ZipArchive::new(Cursor::new(
            render_persian_book_epub(&book, "2026-12-04T12:54:00Z").unwrap(),
        ))
        .unwrap();
        let mut changed_nav = String::new();
        amended
            .by_name("EPUB/nav.xhtml")
            .unwrap()
            .read_to_string(&mut changed_nav)
            .unwrap();
        assert!(changed_nav.contains(&format!("chapter-1.xhtml#{id}")));
        assert!(changed_nav.contains("عنوان ویرایش‌شده"));
    }

    #[test]
    fn prose_line_endings_survive_as_soft_breaks_across_styled_runs() {
        let mut book = BookIr::new("safe", "کتاب");
        book.blocks = vec![
            BookBlock::ChapterHeading(HeadingBlock {
                id: "c".into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل")],
            }),
            BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "p".into(),
                runs: vec![
                    InlineRun::persian("بند\r"),
                    InlineRun::persian("\nسطر\rمیانی\n\nپایان"),
                ],
            }),
        ];
        let bytes = render_persian_book_epub(&book, "2026-12-04T12:53:00Z").unwrap();
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut chapter = String::new();
        zip.by_name("EPUB/chapter-1.xhtml")
            .unwrap()
            .read_to_string(&mut chapter)
            .unwrap();
        assert!(chapter.contains("بند<br/>سطر<br/>میانی<br/><br/>پایان"));
        let BookBlock::Paragraph(ref mut paragraph) = book.blocks[1] else {
            unreachable!()
        };
        paragraph.runs[0].strong_spans.push(crate::InlineSpan {
            start: "بند".len(),
            end: "بند\r".len(),
        });
        let bytes = render_persian_book_epub(&book, "2026-12-04T12:53:00Z").unwrap();
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut chapter = String::new();
        zip.by_name("EPUB/chapter-1.xhtml")
            .unwrap()
            .read_to_string(&mut chapter)
            .unwrap();
        assert!(chapter.contains("بند<strong><br/></strong>سطر<br/>میانی<br/><br/>پایان"));
        let BookBlock::Paragraph(ref mut paragraph) = book.blocks[1] else {
            unreachable!()
        };
        paragraph.runs[0].text = "بند\u{0001}".to_owned();
        assert!(render_persian_book_epub(&book, "2026-12-04T12:53:00Z").is_err());
    }

    #[test]
    fn refuses_undefined_structure_instead_of_emitting_invalid_xml() {
        let mut book = BookIr::new("safe", "کتاب");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p".into(),
            runs: vec![InlineRun::persian("متن")],
        }));
        let stamp = "2026-12-04T12:53:00Z";
        assert!(render_persian_book_epub(&book, stamp).is_err());
        book.blocks.insert(
            0,
            BookBlock::ChapterHeading(HeadingBlock {
                id: "c".into(),
                level: 1,
                runs: vec![InlineRun::persian("\u{0}")],
            }),
        );
        assert!(render_persian_book_epub(&book, stamp).is_err());
        let BookBlock::ChapterHeading(ref mut heading) = book.blocks[0] else {
            unreachable!()
        };
        heading.runs[0] = InlineRun::persian("فصل");
        assert!(render_persian_book_epub(&book, "<meta/>").is_err());
    }
}

#[cfg(test)]
mod quote_tests {
    use super::*;
    use crate::{HeadingBlock, ParagraphBlock};
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn exact_quote_uses_a_semantic_wrapper_and_keeps_its_paragraph_anchor() {
        let quote: ParagraphBlock = serde_json::from_str(r#"{"id":"q1","runs":[]}"#).unwrap();
        assert!(!quote.quote);
        let mut book = BookIr::new("safe", "نمونه");
        book.blocks = vec![
            BookBlock::ChapterHeading(HeadingBlock {
                id: "h1".into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل")],
            }),
            BookBlock::Paragraph(ParagraphBlock {
                id: quote.id,
                runs: vec![InlineRun::persian("«نقلِ قول» و <متن>")],
                quote: true,
            }),
        ];
        let bytes = render_persian_book_epub(&book, "2026-12-05T00:00:00Z").unwrap();
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut xhtml = String::new();
        zip.by_name("EPUB/chapter-1.xhtml")
            .unwrap()
            .read_to_string(&mut xhtml)
            .unwrap();
        assert!(
            xhtml.contains("<blockquote id=\"b-7131\"><p>«نقلِ قول» و &lt;متن&gt;</p></blockquote>")
        );
    }
}
