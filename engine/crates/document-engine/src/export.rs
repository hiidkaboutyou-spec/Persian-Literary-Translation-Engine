use std::fmt::Write as _;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::{BookBlock, BookIr, Chapter, DocumentError, InlineRun, RunProtection, TextDirection};

mod contents;
mod endnote_links;
mod figures;
mod navigation;
pub(crate) use navigation::checked_word_url;
mod notes;

use navigation::{Bookmark, DocxNavigation};

const ENGINE_CREATOR: &str = "Persian Literary Translation Engine";

#[derive(Clone, Copy)]
enum WordLayout<'a> {
    Legacy,
    CanonicalBook {
        navigation: &'a DocxNavigation<'a>,
        with_contents: bool,
        with_cover_credit: bool,
        has_quotes: bool,
        has_in_flow_note_links: bool,
        native_notes: [Option<&'a str>; 2],
        note_settings: Option<&'a str>,
        figures: &'a figures::WordFigures<'a>,
    },
}

pub fn export_persian_docx(
    path: impl AsRef<Path>,
    title: &str,
    chapters: &[Chapter],
) -> Result<(), DocumentError> {
    if chapters.is_empty() {
        return Err(DocumentError::InvalidStructure(
            "cannot export a DOCX without chapters".to_string(),
        ));
    }

    write_docx_package(
        path,
        title,
        None,
        &document_xml(title, chapters),
        WordLayout::Legacy,
    )
}

/// Export the canonical Book IR to a Persian DOCX without re-inferring inline direction.
///
/// Protected or explicitly LTR runs are represented with `w:rtl w:val="0"` inside
/// RTL paragraphs. Editable runs default to RTL unless their direction is explicitly
/// LTR. This keeps technical tokens stable while preserving the existing Persian
/// paragraph layout.
pub fn export_book_ir_persian_docx(
    path: impl AsRef<Path>,
    book: &BookIr,
) -> Result<(), DocumentError> {
    export_canonical_book(path, book, false, 0).map(|_| ())
}

/// Export an optional, updateable Word table of contents from the Book IR.
pub fn export_book_ir_persian_docx_with_contents(
    path: impl AsRef<Path>,
    book: &BookIr,
) -> Result<(), DocumentError> {
    export_canonical_book(path, book, true, 0).map(|_| ())
}

/// Write native Word notes only if the expected number of source-confirmed
/// note bodies all have verified republishable pairs. Returns whether the
/// native part was written; unresolved input retains legacy plain-text notes.
pub fn export_book_ir_persian_docx_with_verified_notes(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    expected: usize,
) -> Result<bool, DocumentError> {
    export_canonical_book(path, book, with_contents, expected)
}

/// Export a canonical editable Word copy with bounded source-verified figures
/// and notes. Figure bytes never come from document text or remote locations.
pub fn export_book_ir_persian_docx_with_verified_assets(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    expected_notes: usize,
    images: &std::collections::BTreeMap<String, crate::epub_figures::PublicationFigure>,
) -> Result<bool, DocumentError> {
    export_canonical_book_with_assets(path, book, with_contents, expected_notes, images)
}

fn export_canonical_book(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    expected: usize,
) -> Result<bool, DocumentError> {
    export_canonical_book_with_assets(path, book, with_contents, expected, &Default::default())
}

fn export_canonical_book_with_assets(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    expected: usize,
    images: &std::collections::BTreeMap<String, crate::epub_figures::PublicationFigure>,
) -> Result<bool, DocumentError> {
    export_canonical_story(
        path,
        book,
        with_contents,
        expected,
        images,
        false,
        &Default::default(),
    )
}

/// Retain a complete, provenance-checked Word endnote story. Refusing this
/// profile leaves the candidate path untouched so the caller can retain text.
pub fn export_recovered_word_endnotes(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    synthetic_heading: &str,
) -> Result<bool, DocumentError> {
    export_recovered_word_note_stories(
        path,
        book,
        with_contents,
        synthetic_heading,
        0,
        &Default::default(),
    )
}

/// Keep both native Word stories when the complete recovered automatic
/// footnotes and endnotes are independently verified. Failure is read-only.
pub fn export_recovered_word_note_stories(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    synthetic_heading: &str,
    footnotes: usize,
    endnote_layouts: &std::collections::BTreeMap<String, Vec<usize>>,
) -> Result<bool, DocumentError> {
    let count = book.note_references.iter().filter(|r| r.endnote).count();
    if book.note_references.len() != count + footnotes
        || book
            .note_references
            .iter()
            .any(|r| !r.endnote && r.separate_resource)
    {
        return Ok(false);
    }
    if count == 0 || count > crate::docx::native_notes::MAX_NOTES {
        return Ok(false);
    }
    let Some(endnotes) = book.blocks.len().checked_sub(count + 1) else {
        return Ok(false);
    };
    let tail = &book.blocks[endnotes..];
    if endnotes == 0
        || !matches!(&tail[0], BookBlock::ChapterHeading(h) if h.id == synthetic_heading
            && h.runs.iter().all(notes::plain_run)
            && h.runs.iter().map(|r| r.text.as_str()).collect::<String>() == "یادداشت‌های پایانی")
        || tail[1..].iter().any(|b| {
            !matches!(b, BookBlock::Paragraph(_))
                || !book
                    .note_references
                    .iter()
                    .any(|r| r.endnote && r.target_block_id == b.id())
        })
    {
        return Ok(false);
    }
    let mut edition = book.clone();
    edition.blocks.remove(endnotes);
    export_canonical_story(
        path,
        &edition,
        with_contents,
        footnotes,
        &Default::default(),
        true,
        endnote_layouts,
    )
}

fn export_canonical_story(
    path: impl AsRef<Path>,
    book: &BookIr,
    with_contents: bool,
    expected: usize,
    images: &std::collections::BTreeMap<String, crate::epub_figures::PublicationFigure>,
    recovered_endnotes: bool,
    endnote_layouts: &std::collections::BTreeMap<String, Vec<usize>>,
) -> Result<bool, DocumentError> {
    book.validate()
        .map_err(|error| DocumentError::InvalidStructure(format!("invalid Book IR: {error:?}")))?;
    if book.blocks.is_empty() {
        return Err(DocumentError::InvalidStructure(
            "cannot export a DOCX without Book IR blocks".to_string(),
        ));
    }

    let navigation = DocxNavigation::from_book(book)?;
    let cover_credit = book.author.as_deref().filter(|author| {
        !author.trim().is_empty()
            && *author != ENGINE_CREATOR
            && !author
                .chars()
                .chain(book.title.chars())
                .any(char::is_control)
    });
    let contents = if with_contents {
        Some(contents::document_xml(book, &navigation)?)
    } else {
        None
    };
    let mut notes = if recovered_endnotes {
        notes::Notes::from_recovered_endnotes(book, &navigation, endnote_layouts).and_then(
            |endnotes| {
                if expected == 0 {
                    Some(endnotes)
                } else {
                    let footnotes = notes::Notes::from_book(book, &navigation, expected)?;
                    endnotes.with_automatic_footnotes(footnotes)
                }
            },
        )
    } else {
        notes::Notes::from_book(book, &navigation, expected)
    };
    if recovered_endnotes && notes.is_none() {
        return Ok(false);
    }
    let figures = figures::WordFigures::from_book(book, images);
    let mut document = book_ir_document_xml_with_figures(
        book,
        &navigation,
        contents.as_deref(),
        cover_credit,
        notes.as_ref(),
        &figures,
    );
    let proposed_settings = notes.as_ref().and_then(notes::Notes::settings);
    if let Some(candidate) = notes.as_ref() {
        // Use the reader's exact bounded profile before writing the package.
        // Leave the old in-flow representation intact if it cannot be read.
        let prose = crate::docx::without_generated_contents(&document);
        let valid = if recovered_endnotes {
            proposed_settings.as_deref().is_some_and(|settings| {
                crate::docx::native_notes::verify_generated_endnote_xml(
                    &prose,
                    &candidate.xml,
                    settings,
                    &candidate.endnote_text,
                    &candidate.endnote_paragraph_layouts,
                    expected,
                ) && if expected == 0 {
                    candidate.mixed_footnotes_xml.is_none()
                } else {
                    candidate.footnote_text.len() == expected
                        && candidate.mixed_footnotes_xml.as_deref().is_some_and(|xml| {
                            crate::docx::native_notes::verify_generated_automatic_footnote_xml(
                                &prose,
                                xml,
                                settings,
                                &candidate.footnote_text,
                            )
                        })
                }
            })
        } else {
            crate::docx::native_notes::verify_generated_xml(
                &prose,
                &candidate.xml,
                proposed_settings.as_deref(),
                expected,
            )
            .is_some()
        };
        if !valid {
            if recovered_endnotes {
                return Ok(false);
            }
            notes = None;
            document = book_ir_document_xml_with_figures(
                book,
                &navigation,
                contents.as_deref(),
                cover_credit,
                None,
                &figures,
            );
        }
    }
    write_docx_package(
        path,
        &book.title,
        book.author.as_deref(),
        &document,
        WordLayout::CanonicalBook {
            navigation: &navigation,
            with_contents,
            with_cover_credit: cover_credit.is_some(),
            has_quotes: book.has_quotes(),
            has_in_flow_note_links: book
                .note_references
                .iter()
                .any(|r| r.endnote || r.separate_resource),
            native_notes: notes.as_ref().map_or([None; 2], notes::Notes::parts),
            note_settings: proposed_settings.as_deref().filter(|_| notes.is_some()),
            figures: &figures,
        },
    )?;
    Ok(notes.is_some())
}

fn write_docx_package(
    path: impl AsRef<Path>,
    title: &str,
    author: Option<&str>,
    document: &str,
    layout: WordLayout<'_>,
) -> Result<(), DocumentError> {
    let file = File::create(path)?;
    let mut archive = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let (mut types, mut styles, mut relationships) = match layout {
        WordLayout::Legacy => (
            std::borrow::Cow::Borrowed(content_types()),
            std::borrow::Cow::Borrowed(styles_xml()),
            std::borrow::Cow::Borrowed(document_relationships()),
        ),
        WordLayout::CanonicalBook {
            navigation,
            with_contents,
            with_cover_credit,
            has_quotes,
            has_in_flow_note_links,
            ..
        } => (
            std::borrow::Cow::Owned(content_types().replace(
                "</Types>",
                "  <Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>\n</Types>",
            )),
            std::borrow::Cow::Owned(book_styles_xml(navigation.has_links() || has_in_flow_note_links, with_contents, with_cover_credit, has_quotes)),
            std::borrow::Cow::Owned(document_relationships().replace(
                "</Relationships>",
                &format!(
                    "  <Relationship Id=\"rIdPageFooter\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>\n{}</Relationships>",
                    navigation.relationships()
                ),
            )),
        ),
    };
    let (native_notes, note_settings, figures) = match layout {
        WordLayout::CanonicalBook {
            native_notes,
            note_settings,
            figures,
            ..
        } => (native_notes, note_settings, Some(figures)),
        WordLayout::Legacy => ([None; 2], None, None),
    };
    if let Some(figures) = figures.filter(|f| !f.is_empty()) {
        // Word package defaults precede overrides.
        types = types
            .replacen(
                "<Override ",
                &format!("{}\n  <Override ", figures.extensions()),
                1,
            )
            .into();
        relationships = relationships
            .replace(
                "</Relationships>",
                &format!("{}\n</Relationships>", figures.relationships()),
            )
            .into();
        styles = styles
            .replace("</w:styles>", &format!("{}\n</w:styles>", figures::STYLES))
            .into();
    }
    for (part, part_type, part_rel) in [
        (native_notes[0], notes::PART_TYPE, notes::PART_REL),
        (
            native_notes[1],
            notes::ENDNOTE_PART_TYPE,
            notes::ENDNOTE_PART_REL,
        ),
    ] {
        if part.is_none() {
            continue;
        }
        types = types
            .replace("</Types>", &format!("{part_type}\n</Types>"))
            .into();
        relationships = relationships
            .replace("</Relationships>", &format!("{part_rel}\n</Relationships>"))
            .into();
    }
    let has_native_notes = native_notes.iter().any(Option::is_some);
    if has_native_notes {
        styles = styles.replace("</w:styles>", r#"<w:style w:type="paragraph" w:styleId="BookFootnote"><w:name w:val="Book Footnote"/><w:basedOn w:val="Normal"/><w:pPr><w:bidi/><w:spacing w:after="80" w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/></w:pPr><w:rPr><w:sz w:val="19"/><w:szCs w:val="19"/></w:rPr></w:style></w:styles>"#).into();
    }
    if note_settings.is_some() {
        types = types
            .replace("</Types>", &format!("{}\n</Types>", notes::SETTINGS_TYPE))
            .into();
        relationships = relationships
            .replace(
                "</Relationships>",
                &format!("{}\n</Relationships>", notes::SETTINGS_REL),
            )
            .into();
    }

    // Only the complete identifier graph admitted by the same reader can
    // opt this output into the bounded local-note profile. Never mark legacy
    // or mixed native-story files under this narrower profile.
    let can_reimport_local_links = matches!(
        layout,
        WordLayout::CanonicalBook {
            has_in_flow_note_links: true,
            ..
        }
    ) && !has_native_notes
        && crate::docx::local_note_graph::supports_written_profile(
            &crate::docx::without_generated_contents(document),
            &relationships,
        );
    let mut package_rels = std::borrow::Cow::Borrowed(package_relationships());
    if can_reimport_local_links {
        let part = crate::docx::local_note_graph_profile::PART_TYPE;
        let relation = crate::docx::local_note_graph_profile::ROOT_REL;
        types = types
            .replace("</Types>", &format!("{part}\n</Types>"))
            .into();
        package_rels = package_rels
            .replace("</Relationships>", &format!("{relation}\n</Relationships>"))
            .into();
        write_part(
            &mut archive,
            "docProps/custom.xml",
            crate::docx::local_note_graph_profile::XML,
            deflated,
        )?;
    }
    write_part(&mut archive, "[Content_Types].xml", &types, stored)?;
    write_part(&mut archive, "_rels/.rels", &package_rels, deflated)?;
    write_part(
        &mut archive,
        "docProps/core.xml",
        &core_properties(
            title,
            author,
            matches!(layout, WordLayout::CanonicalBook { .. })
                && (document.contains("<w:br/>") || document.contains("<w:tab/>")),
            matches!(
                layout,
                WordLayout::CanonicalBook {
                    with_cover_credit: true,
                    ..
                }
            ),
            has_native_notes,
        ),
        deflated,
    )?;
    write_part(&mut archive, "word/styles.xml", &styles, deflated)?;
    write_part(
        &mut archive,
        "word/_rels/document.xml.rels",
        &relationships,
        deflated,
    )?;
    write_part(&mut archive, "word/document.xml", document, deflated)?;
    if matches!(layout, WordLayout::CanonicalBook { .. }) {
        write_part(
            &mut archive,
            "word/footer1.xml",
            page_footer_xml(),
            deflated,
        )?;
    }

    for (part, xml) in [
        (crate::docx::native_notes::PART, native_notes[0]),
        (crate::docx::native_notes::ENDNOTE_PART, native_notes[1]),
    ] {
        if let Some(xml) = xml {
            write_part(&mut archive, part, xml, deflated)?;
        }
    }
    if let Some(xml) = note_settings {
        write_part(
            &mut archive,
            crate::docx::native_notes::SETTINGS,
            xml,
            deflated,
        )?;
    }
    if let Some(figures) = figures {
        for (name, bytes) in figures.parts() {
            archive
                .start_file(&name, stored)
                .map_err(DocumentError::Zip)?;
            archive.write_all(bytes)?;
        }
    }
    archive.finish().map_err(DocumentError::Zip)?;
    Ok(())
}

fn write_part(
    archive: &mut ZipWriter<File>,
    name: &str,
    content: &str,
    options: SimpleFileOptions,
) -> Result<(), DocumentError> {
    archive
        .start_file(name, options)
        .map_err(DocumentError::Zip)?;
    archive.write_all(content.as_bytes())?;
    Ok(())
}

fn content_types() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
</Types>"#
}

fn package_relationships() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#
}

fn document_relationships() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#
}

fn core_properties(
    title: &str,
    author: Option<&str>,
    soft_breaks: bool,
    cover_credit: bool,
    native_notes: bool,
) -> String {
    let profile = match (soft_breaks, cover_credit, native_notes) {
        (_, true, true) => Some(crate::docx::GENERATED_CREDIT_AND_NATIVE_NOTES_PROFILE),
        (_, false, true) => Some(crate::docx::GENERATED_NATIVE_NOTES_PROFILE),
        (true, true, false) => Some(crate::docx::GENERATED_CREDIT_AND_BREAKS_PROFILE),
        (true, false, false) => Some(crate::docx::GENERATED_SOFT_BREAKS_PROFILE),
        (false, true, false) => Some(crate::docx::GENERATED_CREDIT_PROFILE),
        (false, false, false) => None,
    }
    .map_or_else(String::new, |value| {
        format!("  <cp:category>{value}</cp:category>\n")
    });
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <dc:title>{}</dc:title>
  <dc:creator>{}</dc:creator>
  <dc:language>fa-IR</dc:language>
{profile}</cp:coreProperties>"#,
        escape_xml(title),
        escape_xml(author.unwrap_or(ENGINE_CREATOR))
    )
}

fn styles_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults>
    <w:rPrDefault><w:rPr><w:rFonts w:ascii="Tahoma" w:hAnsi="Tahoma" w:cs="Tahoma"/><w:lang w:val="fa-IR" w:bidi="fa-IR"/><w:sz w:val="24"/><w:szCs w:val="24"/><w:rtl/></w:rPr></w:rPrDefault>
    <w:pPrDefault><w:pPr><w:bidi/><w:spacing w:after="160" w:line="360" w:lineRule="auto"/><w:ind w:firstLine="567"/><w:jc w:val="both"/></w:pPr></w:pPrDefault>
  </w:docDefaults>
  <w:style w:type="paragraph" w:default="1" w:styleId="Normal">
    <w:name w:val="Normal"/><w:qFormat/>
    <w:pPr><w:bidi/><w:spacing w:after="160" w:line="360" w:lineRule="auto"/><w:ind w:firstLine="567"/><w:jc w:val="both"/></w:pPr>
    <w:rPr><w:rFonts w:ascii="Tahoma" w:hAnsi="Tahoma" w:cs="Tahoma"/><w:lang w:val="fa-IR" w:bidi="fa-IR"/><w:sz w:val="24"/><w:szCs w:val="24"/><w:rtl/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Title">
    <w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:qFormat/>
    <w:pPr><w:bidi/><w:spacing w:before="1200" w:after="480"/><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr>
    <w:rPr><w:b/><w:bCs/><w:sz w:val="44"/><w:szCs w:val="44"/><w:rtl/></w:rPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="Heading1">
    <w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/>
    <w:pPr><w:keepNext/><w:pageBreakBefore/><w:bidi/><w:spacing w:before="360" w:after="360"/><w:ind w:firstLine="0"/><w:jc w:val="right"/></w:pPr>
    <w:rPr><w:b/><w:bCs/><w:sz w:val="36"/><w:szCs w:val="36"/><w:rtl/></w:rPr>
  </w:style>
</w:styles>"#
}

fn book_styles_xml(
    has_links: bool,
    with_contents: bool,
    with_cover_credit: bool,
    has_quotes: bool,
) -> String {
    // Word's heading levels are one-based; OOXML outline levels are zero-based.
    // Only top-level chapters have a page break. Nested headings stay in flow.
    let mut additional = String::new();
    for level in 2..=9 {
        let size = match level {
            2 => 30,
            3 => 28,
            _ => 26,
        };
        write!(
            additional,
            r#"
  <w:style w:type="paragraph" w:styleId="Heading{level}">
    <w:name w:val="heading {level}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/>
    <w:pPr><w:keepNext/><w:keepLines/><w:bidi/><w:spacing w:before="240" w:after="120"/><w:ind w:firstLine="0"/><w:jc w:val="start"/><w:outlineLvl w:val="{outline}"/></w:pPr>
    <w:rPr><w:b/><w:bCs/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/><w:rtl/></w:rPr>
  </w:style>"#,
            outline = level - 1
        )
        .expect("writing to a String cannot fail");
    }
    additional.push_str(
        r#"
  <w:style w:type="paragraph" w:styleId="SceneBreak">
    <w:name w:val="Scene Break"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
    <w:pPr><w:keepNext/><w:keepLines/><w:bidi/><w:spacing w:before="180" w:after="180"/><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="PageFooter">
    <w:name w:val="Page Footer"/><w:basedOn w:val="Normal"/>
    <w:pPr><w:bidi/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/><w:jc w:val="center"/></w:pPr>
    <w:rPr><w:sz w:val="20"/><w:szCs w:val="20"/></w:rPr>
  </w:style>
</w:styles>"#,
    );
    if has_quotes {
        additional = additional.replace(
            "</w:styles>",
            r#"<w:style w:type="paragraph" w:styleId="BookQuote">
  <w:name w:val="Book Quotation"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/>
  <w:pPr><w:widowControl/><w:bidi/><w:spacing w:before="144" w:after="144"/><w:ind w:left="500" w:right="500" w:firstLine="0"/></w:pPr>
</w:style></w:styles>"#,
        );
    }
    if has_links {
        additional = additional.replace(
            "</w:styles>",
            r#"<w:style w:type="character" w:styleId="BookLink"><w:name w:val="Book link"/><w:rPr><w:color w:val="245889"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#,
        );
    }
    if with_contents {
        additional.insert_str(
            additional.len() - "</w:styles>".len(),
            &contents::styles_xml(),
        );
    }
    if with_cover_credit {
        let insertion = format!(
            r#"
  <w:style w:type="paragraph" w:styleId="{}">
    <w:name w:val="Book Cover Title"/><w:basedOn w:val="Title"/>
    <w:pPr><w:keepNext/><w:keepLines/><w:bidi/><w:spacing w:before="1200" w:after="240"/><w:ind w:firstLine="0"/><w:jc w:val="center"/><w:outlineLvl w:val="9"/></w:pPr>
  </w:style>
  <w:style w:type="paragraph" w:styleId="{}">
    <w:name w:val="Book Author Credit"/><w:basedOn w:val="Normal"/>
    <w:pPr><w:keepLines/><w:bidi/><w:spacing w:after="480"/><w:ind w:firstLine="0"/><w:jc w:val="center"/><w:outlineLvl w:val="9"/></w:pPr>
    <w:rPr><w:sz w:val="28"/><w:szCs w:val="28"/><w:rtl/></w:rPr>
  </w:style>"#,
            crate::docx::GENERATED_COVER_TITLE_STYLE,
            crate::docx::GENERATED_COVER_CREDIT_STYLE,
        );
        additional.insert_str(additional.len() - "</w:styles>".len(), &insertion);
    }
    styles_xml()
        .replace(
            r#"<w:pPr><w:keepNext/><w:pageBreakBefore/><w:bidi/><w:spacing w:before="360" w:after="360"/><w:ind w:firstLine="0"/><w:jc w:val="right"/></w:pPr>"#,
            r#"<w:pPr><w:keepNext/><w:keepLines/><w:pageBreakBefore/><w:bidi/><w:spacing w:before="360" w:after="360"/><w:ind w:firstLine="0"/><w:jc w:val="start"/><w:outlineLvl w:val="0"/></w:pPr>"#,
        )
        .replace("</w:styles>", &additional)
}

fn page_footer_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:pPr><w:pStyle w:val="PageFooter"/><w:jc w:val="center"/></w:pPr>
    <w:fldSimple w:instr=" PAGE " w:dirty="true"><w:r><w:rPr><w:rtl w:val="0"/></w:rPr><w:t>1</w:t></w:r></w:fldSimple>
  </w:p>
</w:ftr>"#
}

fn document_xml(title: &str, chapters: &[Chapter]) -> String {
    let mut body = String::new();
    body.push_str(&paragraph_xml(title, "Title"));

    for chapter in chapters {
        body.push_str(&paragraph_xml(&chapter.title, "Heading1"));
        for paragraph in split_paragraphs(&chapter.content) {
            body.push_str(&paragraph_xml(paragraph, "Normal"));
        }
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1276" w:bottom="1134" w:left="1276" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/><w:docGrid w:linePitch="360"/></w:sectPr></w:body>
</w:document>"#
    )
}

#[cfg(test)]
fn book_ir_document_xml(
    book: &BookIr,
    navigation: &DocxNavigation<'_>,
    contents: Option<&str>,
    cover_credit: Option<&str>,
    notes: Option<&notes::Notes<'_>>,
) -> String {
    book_ir_document_xml_with_figures(
        book,
        navigation,
        contents,
        cover_credit,
        notes,
        &Default::default(),
    )
}

fn book_ir_document_xml_with_figures(
    book: &BookIr,
    navigation: &DocxNavigation<'_>,
    contents: Option<&str>,
    cover_credit: Option<&str>,
    notes: Option<&notes::Notes<'_>>,
    figures: &figures::WordFigures<'_>,
) -> String {
    let mut body = String::new();
    let endnotes = endnote_links::EndnoteLinks::from_book(book, navigation, notes);
    if let Some(author) = cover_credit {
        body.push_str(&paragraph_xml(
            &book.title,
            crate::docx::GENERATED_COVER_TITLE_STYLE,
        ));
        body.push_str(&paragraph_xml(
            author,
            crate::docx::GENERATED_COVER_CREDIT_STYLE,
        ));
    } else {
        body.push_str(&paragraph_xml(&book.title, "Title"));
    }
    if let Some(contents) = contents {
        body.push_str(contents);
    }

    for block in &book.blocks {
        match block {
            BookBlock::ChapterHeading(heading) => {
                let style = format!("Heading{}", heading.level.clamp(1, 9));
                body.push_str(&navigation_paragraph_xml(
                    &heading.runs,
                    &style,
                    navigation.bookmark(&heading.id),
                    Some(navigation),
                    WordMarks::default(),
                ));
            }
            BookBlock::Paragraph(paragraph) => {
                if notes.is_some_and(|notes| notes.bodies.contains(paragraph.id.as_str())) {
                    continue;
                }
                let drawing = figures.drawing(&paragraph.id);
                if let Some(drawing) = &drawing {
                    body.push_str(drawing);
                }
                let marks = notes
                    .and_then(|n| n.marks.get(paragraph.id.as_str()))
                    .map_or(&[][..], Vec::as_slice);
                body.push_str(&navigation_paragraph_xml(
                    &paragraph.runs,
                    if drawing.is_some() {
                        "PLTEBookFigureCaptionV1"
                    } else if paragraph.quote {
                        "BookQuote"
                    } else {
                        "Normal"
                    },
                    endnotes.bookmark(&paragraph.id),
                    Some(navigation),
                    WordMarks {
                        native: marks,
                        links: endnotes.links(&paragraph.id),
                    },
                ));
            }
            BookBlock::SceneBreak(scene_break) => {
                body.push_str(&paragraph_xml(
                    scene_break.marker.as_deref().unwrap_or("***"),
                    "SceneBreak",
                ));
            }
        }
    }

    let note_properties = notes.map(notes::Notes::properties).unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:body>{body}<w:sectPr><w:footerReference w:type="default" r:id="rIdPageFooter"/>{note_properties}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1276" w:bottom="1134" w:left="1276" w:header="708" w:footer="708" w:gutter="0"/><w:cols w:space="708"/><w:titlePg/><w:docGrid w:linePitch="360"/></w:sectPr></w:body>
</w:document>"#
    )
}

fn paragraph_xml(text: &str, style: &str) -> String {
    inline_paragraph_xml(&legacy_directional_runs(text), style)
}

/// Recover display direction at the legacy flattened-chapter boundary.
///
/// This runs only after translation, while serializing DOCX. It does not mark
/// text as protected and cannot influence translation or Book IR authority.
/// New code should carry explicit direction through Book IR instead.
fn legacy_directional_runs(text: &str) -> Vec<InlineRun> {
    let mut runs = Vec::new();
    let mut start = 0;
    let mut current = None;

    for (index, character) in text.char_indices() {
        let ascii_graphic = character.is_ascii_graphic();
        if let Some(previous) = current {
            if previous != ascii_graphic {
                runs.push(legacy_directional_run(&text[start..index], previous));
                start = index;
            }
        }
        current = Some(ascii_graphic);
    }
    if let Some(ascii_graphic) = current {
        runs.push(legacy_directional_run(&text[start..], ascii_graphic));
    }
    runs
}

fn legacy_directional_run(text: &str, ascii_graphic: bool) -> InlineRun {
    let ltr = ascii_graphic && text.bytes().any(|byte| byte.is_ascii_alphanumeric());
    InlineRun {
        text: text.to_string(),
        direction: if ltr {
            TextDirection::Ltr
        } else {
            TextDirection::Rtl
        },
        protection: RunProtection::Editable,
        lang: Some(if ltr { "en-US" } else { "fa-IR" }.to_string()),
        strong_spans: Vec::new(),
        em_spans: Vec::new(),
        sup_spans: Vec::new(),
        sub_spans: Vec::new(),
    }
}

fn inline_paragraph_xml(runs: &[InlineRun], style: &str) -> String {
    navigation_paragraph_xml(runs, style, None, None, WordMarks::default())
}

#[derive(Clone, Copy, Default)]
struct WordMarks<'a> {
    native: &'a [notes::Mark<'a>],
    links: &'a [endnote_links::Link],
}

enum WordMark<'a> {
    NativeNote(&'a notes::Mark<'a>),
    EndnoteLink(&'a endnote_links::Link),
}

impl WordMark<'_> {
    fn span(&self) -> crate::InlineSpan {
        match self {
            Self::NativeNote(mark) => crate::InlineSpan {
                start: mark.start,
                end: mark.end,
            },
            Self::EndnoteLink(link) => link.span,
        }
    }
}

fn navigation_paragraph_xml(
    runs: &[InlineRun],
    style: &str,
    bookmark: Option<&Bookmark>,
    navigation: Option<&DocxNavigation<'_>>,
    marks: WordMarks<'_>,
) -> String {
    // Keep the Normal style (including its justification) and only
    // change the direction of unambiguous split Latin paragraphs.
    let latin_prose = style == "Normal"
        && navigation.is_some()
        && crate::book_ir::bounded_latin_prose_group(runs);
    let direction = if latin_prose {
        r#"<w:bidi w:val="0"/>"#
    } else {
        "<w:bidi/>"
    };
    let mut xml = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="{}"/>{direction}</w:pPr>"#,
        escape_xml(style)
    );
    if let Some(mark) = bookmark {
        let _ = write!(
            xml,
            "<w:bookmarkStart w:id=\"{}\" w:name=\"{}\"/>",
            mark.id, mark.name
        );
    }
    let mut previous_cr = false;
    let mut offset = 0;
    for run in runs {
        let relationship = navigation.and_then(|nav| nav.relationship_id(run));
        if let Some(id) = relationship {
            let _ = write!(xml, "<w:hyperlink r:id=\"{id}\">");
        }
        xml.push_str(&directional_run_xml_with_marks(
            run,
            relationship.is_some(),
            &mut previous_cr,
            marks,
            offset,
            latin_prose,
        ));
        offset += run.text.len();
        if relationship.is_some() {
            xml.push_str("</w:hyperlink>");
        }
    }
    if let Some(mark) = bookmark {
        let _ = write!(xml, "<w:bookmarkEnd w:id=\"{}\"/>", mark.id);
    }
    xml.push_str("</w:p>");
    xml
}

fn directional_run_xml(run: &InlineRun, as_link: bool, previous_cr: &mut bool) -> String {
    directional_run_xml_with_marks(run, as_link, previous_cr, WordMarks::default(), 0, false)
}

fn directional_run_xml_with_marks(
    run: &InlineRun,
    as_link: bool,
    previous_cr: &mut bool,
    marks: WordMarks<'_>,
    mut offset: usize,
    latin_prose: bool,
) -> String {
    let ltr = latin_prose
        || run.direction == TextDirection::Ltr
        || matches!(&run.protection, RunProtection::Protected(_));
    let language = run
        .lang
        .as_deref()
        .unwrap_or(if ltr { "en-US" } else { "fa-IR" });
    let properties = if ltr {
        format!(
            "<w:rtl w:val=\"0\"/><w:lang w:val=\"{}\"/>",
            escape_xml(language)
        )
    } else {
        format!(
            "<w:rtl/><w:lang w:val=\"{}\" w:bidi=\"fa-IR\"/>",
            escape_xml(language)
        )
    };
    let link_style = if as_link {
        "<w:rStyle w:val=\"BookLink\"/>"
    } else {
        ""
    };
    let mut xml = String::new();
    run.for_styled_text(|text, strong, em, script| {
        let bold = if strong { "<w:b/><w:bCs/>" } else { "" };
        let italic = if em { "<w:i/><w:iCs/>" } else { "" };
        let baseline = match script {
            Some(crate::book_ir::InlineScript::Sup) => "<w:vertAlign w:val=\"superscript\"/>",
            Some(crate::book_ir::InlineScript::Sub) => "<w:vertAlign w:val=\"subscript\"/>",
            None => "",
        };
        let emit = |xml: &mut String, text: &str, style: &str, previous_cr: &mut bool| {
            let _ = write!(xml, "<w:r><w:rPr>{style}{bold}{italic}{baseline}{properties}</w:rPr>");
            word_text_elements(xml, text, previous_cr);
            xml.push_str("</w:r>");
        };
        let mut last = 0;
        let mut native = marks.native.iter().map(WordMark::NativeNote).peekable();
        let mut links = marks.links.iter().map(WordMark::EndnoteLink).peekable();
        while let Some(mark) = match (native.peek(), links.peek()) {
            (Some(a), Some(b)) if a.span().start <= b.span().start => native.next(),
            (_, Some(_)) => links.next(),
            _ => native.next(),
        } {
            let span = mark.span();
            if span.start < offset || span.end > offset + text.len() {
                continue;
            }
            let (start, end) = (span.start - offset, span.end - offset);
            if start > last { emit(&mut xml, &text[last..start], link_style, previous_cr); }
            match mark {
                WordMark::NativeNote(mark) => {
                    let id = mark.id;
                    let label = escape_xml(mark.label);
                    if mark.automatic {
                        let kind = if mark.endnote { "endnoteReference" } else { "footnoteReference" };
                        let _ = write!(xml, r#"<w:r><w:rPr>{bold}{italic}<w:vertAlign w:val="superscript"/>{properties}</w:rPr><w:{kind} w:id="{id}"/></w:r>"#);
                    } else {
                        let _ = write!(xml, r#"<w:r><w:rPr>{bold}{italic}<w:vertAlign w:val="superscript"/>{properties}</w:rPr><w:footnoteReference w:id="{id}" w:customMarkFollows="1"/><w:t>{label}</w:t></w:r>"#);
                    }
                    *previous_cr = false;
                }
                WordMark::EndnoteLink(link) => {
                    if let Some(bookmark) = &link.inline_bookmark {
                        let _ = write!(xml, r#"<w:bookmarkStart w:id="{}" w:name="{}"/>"#, bookmark.id, bookmark.name);
                    }
                    let _ = write!(xml, r#"<w:hyperlink w:anchor="{}" w:history="1">"#, link.target);
                    emit(&mut xml, &text[start..end], "<w:rStyle w:val=\"BookLink\"/>", previous_cr);
                    xml.push_str("</w:hyperlink>");
                    if let Some(bookmark) = &link.inline_bookmark {
                        let _ = write!(xml, r#"<w:bookmarkEnd w:id="{}"/>"#, bookmark.id);
                    }
                }
            }
            last = end;
        }
        if (marks.native.is_empty() && marks.links.is_empty()) || last < text.len() {
            emit(&mut xml, &text[last..], link_style, previous_cr);
        }
        offset += text.len();
    });
    xml
}

// Word needs native controls, not literal tabs/newlines in w:t. Treat CRLF
// as one soft break even if direction or emphasis changes between the bytes.
fn word_text_elements(xml: &mut String, text: &str, previous_cr: &mut bool) {
    fn emit_text(xml: &mut String, text: &str) {
        let _ = write!(
            xml,
            "<w:t xml:space=\"preserve\">{}</w:t>",
            escape_xml(text)
        );
    }

    if text.is_empty() {
        emit_text(xml, text);
        return;
    }
    let mut start = 0;
    for (offset, marker) in text.match_indices(['\r', '\n', '\t']) {
        if offset > start {
            emit_text(xml, &text[start..offset]);
            *previous_cr = false;
        }
        match marker {
            "\r" => xml.push_str("<w:br/>"),
            "\n" if !*previous_cr => xml.push_str("<w:br/>"),
            "\t" => xml.push_str("<w:tab/>"),
            _ => {}
        }
        *previous_cr = marker == "\r";
        start = offset + 1;
    }
    if start < text.len() {
        emit_text(xml, &text[start..]);
        *previous_cr = false;
    }
}

fn split_paragraphs(text: &str) -> Vec<&str> {
    let mut paragraphs = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut cursor = 0usize;

    while cursor + 1 < bytes.len() {
        if bytes[cursor] == b'\n' && bytes[cursor + 1] == b'\n' {
            let paragraph = text[start..cursor].trim();
            if !paragraph.is_empty() {
                paragraphs.push(paragraph);
            }
            cursor += 2;
            while cursor < bytes.len() && bytes[cursor] == b'\n' {
                cursor += 1;
            }
            start = cursor;
        } else {
            cursor += 1;
        }
    }

    let paragraph = text[start..].trim();
    if !paragraph.is_empty() {
        paragraphs.push(paragraph);
    }
    paragraphs
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_docx_file;
    use crate::{HeadingBlock, ParagraphBlock, ProtectedKind, SceneBreakBlock};
    use std::fs;
    use std::io::Read;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_docx() -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("persian-literary-export-{nonce}.docx"))
    }

    #[test]
    fn exported_docx_round_trips_persian_chapters() {
        let path = temp_docx();
        let chapters = vec![
            Chapter::translated(0, "فصل ۱", "این پاراگراف اول است.\n\nاین پاراگراف دوم است."),
            Chapter::translated(1, "فصل ۲", "پایان داستان."),
        ];

        export_persian_docx(&path, "رمان آزمایشی", &chapters).unwrap();
        let loaded = load_docx_file(&path).unwrap();
        fs::remove_file(path).ok();

        assert!(loaded.text.contains("رمان آزمایشی"));
        assert!(loaded.text.contains("فصل ۱"));
        assert!(loaded.text.contains("این پاراگراف دوم است"));
        assert!(loaded.text.contains("پایان داستان"));
    }

    #[test]
    fn word_style_properties_follow_transitional_schema_order() {
        let expected = [
            r#"<w:bidi/><w:spacing w:after="160" w:line="360" w:lineRule="auto"/><w:ind w:firstLine="567"/><w:jc w:val="both"/>"#,
            r#"<w:bidi/><w:spacing w:before="1200" w:after="480"/><w:ind w:firstLine="0"/><w:jc w:val="center"/>"#,
            r#"<w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/>"#,
        ];
        let legacy = styles_xml();
        let canonical = book_styles_xml(true, true, true, true);
        for fragment in expected {
            assert!(legacy.contains(fragment));
            assert!(canonical.contains(fragment));
        }
        assert!(legacy.contains(r#"<w:keepNext/><w:pageBreakBefore/><w:bidi/><w:spacing"#));
        assert!(canonical
            .contains(r#"<w:keepNext/><w:keepLines/><w:pageBreakBefore/><w:bidi/><w:spacing"#));
        assert!(canonical.matches(r#"<w:outlineLvl w:val="0"/>"#).count() >= 1);
        assert!(figures::STYLES.contains(r#"<w:spacing w:before="120" w:after="60"/><w:ind w:firstLine="0"/><w:jc w:val="center"/>"#));
        assert!(figures::STYLES.contains(
            r#"<w:spacing w:after="140"/><w:ind w:firstLine="0"/><w:jc w:val="center"/>"#
        ));
    }

    #[test]
    fn canonical_word_changes_direction_for_verified_latin_prose_only() {
        let path = temp_docx();
        let mut book = BookIr::new("latin-layout", "کتاب");
        let auto = |text| {
            let mut r = InlineRun::persian(text);
            r.direction = TextDirection::Auto;
            r
        };
        let link = InlineRun::protected_ltr("https://e.invalid/a", crate::ProtectedKind::Url);
        for (id, lead) in [
            ("latin", auto("First ")),
            ("persian", auto("آغازِ می‌رود ")),
            ("explicit-rtl", InlineRun::persian("First ")),
        ] {
            book.blocks
                .push(BookBlock::Paragraph(crate::ParagraphBlock {
                    id: id.into(),
                    runs: vec![lead, link.clone(), auto(" Last.")],
                    quote: false,
                }));
        }
        export_book_ir_persian_docx(&path, &book).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        drop(archive);
        let tag = r#"<w:p><w:pPr><w:pStyle w:val="Normal"/><w:bidi w:val="0"/></w:pPr>"#;
        assert_eq!(document.matches(tag).count(), 1);
        let en = document
            .split_once(tag)
            .unwrap()
            .1
            .split("</w:p>")
            .next()
            .unwrap();
        assert_eq!(en.matches(r#"<w:rtl w:val="0"/>"#).count(), 3);
        assert!(en.contains("<w:hyperlink r:id=") && !en.contains("<w:rtl/>"));
        assert!(document.contains("می‌رود"));
        let reopened = crate::ingest_file(&path).unwrap();
        assert!(reopened
            .translation_units()
            .any(|p| p.original_text == "First https://e.invalid/a Last."));
        fs::remove_file(path).ok();
    }

    #[test]
    fn legacy_export_preserves_mixed_script_direction_and_exact_text() {
        let path = temp_docx();
        let original =
            "به OpenAI.com و user@example.org نگاه کن؛ ISBN 978-1-4028-9462-6. می\u{200c}رود.";
        let chapters = vec![Chapter::translated(0, "فصل ۱", original)];

        export_persian_docx(&path, "نمونه", &chapters).unwrap();

        let file = File::open(&path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        drop(archive);
        let loaded = load_docx_file(&path).unwrap();
        fs::remove_file(path).ok();

        assert!(document.contains(
            "<w:rtl w:val=\"0\"/><w:lang w:val=\"en-US\"/></w:rPr><w:t xml:space=\"preserve\">OpenAI.com"
        ));
        assert!(document.contains(
            "<w:rtl w:val=\"0\"/><w:lang w:val=\"en-US\"/></w:rPr><w:t xml:space=\"preserve\">user@example.org"
        ));
        assert!(document.contains("می\u{200c}رود"));
        assert!(loaded.text.contains(original));
    }

    #[test]
    fn legacy_direction_inference_is_display_only_and_byte_preserving() {
        let original = "«سلام» A&B <tag> کتاب\u{200c}ها ۱۲۳";
        let runs = legacy_directional_runs(original);

        assert_eq!(
            runs.iter().map(|run| run.text.as_str()).collect::<String>(),
            original
        );
        assert!(runs
            .iter()
            .all(|run| run.protection == RunProtection::Editable));
        assert!(runs
            .iter()
            .any(|run| run.text == "A&B" && run.direction == TextDirection::Ltr));
    }

    #[test]
    fn escapes_xml_sensitive_characters() {
        assert_eq!(escape_xml("A & <B>"), "A &amp; &lt;B&gt;");
    }

    #[test]
    fn rejects_empty_manuscript() {
        let path = temp_docx();
        let error = export_persian_docx(&path, "خالی", &[]).unwrap_err();
        assert!(error.to_string().contains("without chapters"));
        fs::remove_file(path).ok();
    }

    #[test]
    fn book_ir_export_preserves_protected_ltr_runs_inside_rtl_paragraphs() {
        let path = temp_docx();
        let mut book = BookIr::new("book-1", "رمان آزمایشی");
        book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
            id: "heading-1".to_string(),
            level: 1,
            runs: vec![InlineRun::persian("فصل یک")],
        }));
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "paragraph-1".to_string(),
            runs: vec![
                InlineRun::persian("می\u{200c}روم به "),
                InlineRun::protected_ltr("https://example.com", ProtectedKind::Url),
                InlineRun::persian("؛ تمام."),
            ],
        }));
        book.blocks.push(BookBlock::SceneBreak(SceneBreakBlock {
            id: "break-1".to_string(),
            marker: None,
        }));

        export_book_ir_persian_docx(&path, &book).unwrap();

        let file = File::open(&path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        drop(archive);
        let loaded = load_docx_file(&path).unwrap();
        fs::remove_file(path).ok();

        assert!(document.contains("<w:pPr><w:pStyle w:val=\"Normal\"/><w:bidi/></w:pPr>"));
        assert!(document.contains(
            "<w:rtl w:val=\"0\"/><w:lang w:val=\"en-US\"/></w:rPr><w:t xml:space=\"preserve\">https://example.com"
        ));
        assert!(document.contains("می\u{200c}روم به "));
        assert!(loaded
            .text
            .contains("می\u{200c}روم به https://example.com؛ تمام."));
        assert!(loaded.text.contains("***"));
    }

    #[test]
    fn word_soft_breaks_and_tabs_survive_as_one_rtl_paragraph() {
        use crate::InlineSpan;
        let path = temp_docx();
        let mut book = BookIr::new("book", "نمونه");
        book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
            id: "h".into(),
            level: 1,
            runs: vec![InlineRun::persian("فصل یک")],
        }));
        let line1 = InlineRun::persian("می‌رود.\r");
        let mut rest = InlineRun::persian("\n\nگفت: «سلام»\t");
        rest.em_spans.push(InlineSpan {
            start: "\n\n".len(),
            end: rest.text.len() - 1,
        });
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p".into(),
            runs: vec![
                line1,
                rest,
                InlineRun::protected_ltr("https://example.com", ProtectedKind::Url),
                InlineRun::persian("\rپایان & آغاز."),
            ],
        }));
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p2".into(),
            runs: vec![InlineRun::persian("بندِ مستقل.")],
        }));

        export_book_ir_persian_docx_with_contents(&path, &book).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut xml = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        drop(zip);
        let reopened = crate::ingest_file(&path).unwrap();
        fs::remove_file(path).unwrap();

        assert_eq!(xml.matches("<w:br/>").count(), 3);
        assert_eq!(xml.matches("<w:tab/>").count(), 1);
        assert_eq!(xml.matches("<w:hyperlink r:id=").count(), 1);
        assert!(xml.contains("<w:i/><w:iCs/><w:rtl/>"));
        for text in xml.split("<w:t ").skip(1) {
            let (_, text) = text.split_once('>').unwrap();
            let (literal, _) = text.split_once("</w:t>").unwrap();
            assert!(!literal.contains(['\r', '\n', '\t']));
        }
        let paragraphs: Vec<_> = reopened
            .translation_units()
            .map(|p| p.original_text.as_str())
            .collect();
        assert_eq!(
            paragraphs,
            [
                "می‌رود.\n\nگفت: «سلام»\thttps://example.com\nپایان & آغاز.",
                "بندِ مستقل."
            ]
        );
    }

    #[test]
    fn word_cover_credit_shows_once_and_does_not_become_a_story_paragraph() {
        let title = "داستان & باد";
        let author = "شیرین <نمونه> A. B.";
        let mut book = BookIr::new("book", title);
        book.author = Some(author.into());
        book.blocks = vec![
            BookBlock::ChapterHeading(HeadingBlock {
                id: "h".into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل یک")],
            }),
            BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "p".into(),
                runs: vec![InlineRun::persian("اول.\nدوم.")],
            }),
            BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "real-credit-like-prose".into(),
                runs: vec![InlineRun::persian(author)],
            }),
        ];
        let navigation = DocxNavigation::from_book(&book).unwrap();
        let path = temp_docx();

        for with_contents in [false, true] {
            export_canonical_book(&path, &book, with_contents, 0).unwrap();
            let imported = crate::ingest_file(&path).unwrap();
            assert_eq!(imported.book.title, title);
            assert_eq!(imported.book.author.as_deref(), Some(author));
            assert_eq!(
                imported
                    .translation_units()
                    .map(|unit| unit.original_text.as_str())
                    .collect::<Vec<_>>(),
                ["اول.\nدوم.", author],
            );
            let mut package = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
            let mut document = String::new();
            package
                .by_name("word/document.xml")
                .unwrap()
                .read_to_string(&mut document)
                .unwrap();
            let mut styles = String::new();
            package
                .by_name("word/styles.xml")
                .unwrap()
                .read_to_string(&mut styles)
                .unwrap();
            assert_eq!(document.matches("w:val=\"PLTECoverCredit\"").count(), 1);
            assert_eq!(document.matches("w:val=\"PLTECoverTitle\"").count(), 1);
            assert!(styles.contains("<w:name w:val=\"Book Author Credit\"/>"));
            assert!(styles.contains("<w:jc w:val=\"center\"/><w:outlineLvl w:val=\"9\"/>"));
        }

        // Even our reserved style names cannot hide prose without the right
        // generator profile, nor when one of the visible lines has changed.
        let original = book_ir_document_xml(&book, &navigation, None, Some(author), None);
        for (verified_profile, visible_author, expected) in [
            (false, author, author),
            (true, "اعتبار دست‌خورده", "اعتبار دست‌خورده"),
        ] {
            let altered =
                book_ir_document_xml(&book, &navigation, None, Some(visible_author), None);
            assert_eq!(altered == original, !verified_profile);
            write_docx_package(
                &path,
                title,
                Some(author),
                &altered,
                WordLayout::CanonicalBook {
                    navigation: &navigation,
                    with_contents: false,
                    with_cover_credit: verified_profile,
                    has_quotes: false,
                    has_in_flow_note_links: false,
                    native_notes: [None; 2],
                    note_settings: None,
                    figures: &Default::default(),
                },
            )
            .unwrap();
            let imported = crate::ingest_file(&path).unwrap();
            let paragraphs = imported
                .translation_units()
                .map(|unit| unit.original_text.as_str())
                .collect::<Vec<_>>();
            assert!(paragraphs.contains(&title));
            assert!(paragraphs.contains(&expected));
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn word_does_not_change_legacy_docx_source_segmentation() {
        let path = temp_docx();
        let body = concat!(
            "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>",
            "<w:p><w:r><w:t>one</w:t><w:br/><w:t>two</w:t><w:br/><w:br/><w:t>three</w:t></w:r></w:p>",
            "</w:body></w:document>",
        );
        write_docx_package(&path, "Legacy", None, body, WordLayout::Legacy).unwrap();
        let parsed = crate::ingest_file(&path).unwrap();
        fs::remove_file(path).unwrap();
        let paragraphs: Vec<_> = parsed
            .translation_units()
            .map(|p| p.original_text.as_str())
            .collect();
        assert_eq!(paragraphs, ["one two", "three"]);
    }

    #[test]
    fn word_em_keeps_rtl_complex_script_and_one_complete_link_target() {
        use crate::InlineSpan;
        let mut persian = InlineRun::persian("ابجد");
        persian.strong_spans.push(InlineSpan { start: 0, end: 6 });
        persian.em_spans.push(InlineSpan { start: 2, end: 8 });
        let mut url = InlineRun::protected_ltr("https://example.com/path", ProtectedKind::Url);
        url.em_spans.push(InlineSpan { start: 20, end: 24 });
        let output = temp_docx();
        let mut book = BookIr::new("book", "نمونه");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p".into(),
            runs: vec![persian, InlineRun::persian(" "), url],
        }));
        export_book_ir_persian_docx(&output, &book).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&output).unwrap()).unwrap();
        let mut document = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        let mut rels = String::new();
        zip.by_name("word/_rels/document.xml.rels")
            .unwrap()
            .read_to_string(&mut rels)
            .unwrap();
        drop(zip);
        let reread = load_docx_file(&output).unwrap().text;
        fs::remove_file(output).unwrap();
        assert!(reread.contains("ابجد https://example.com/path"));
        assert!(document.contains("<w:b/><w:bCs/><w:i/><w:iCs/><w:rtl/>"));
        assert!(document.contains("<w:i/><w:iCs/><w:rtl/>"));
        assert_eq!(document.matches("<w:hyperlink ").count(), 1);
        assert!(document.contains("<w:i/><w:iCs/><w:rtl w:val=\"0\"/>"));
        assert!(document.contains(">https://example.com/</w:t>"));
        assert!(document.contains(">path</w:t>"));
        assert_eq!(
            rels.matches("Target=\"https://example.com/path\"").count(),
            1
        );
    }

    #[test]
    fn word_strong_keeps_complex_script_and_one_complete_link_target() {
        use crate::StrongSpan;
        let output = temp_docx();
        let mut persian = InlineRun::persian("به باغِ ");
        persian.strong_spans.push(StrongSpan {
            start: "به ".len(),
            end: "به باغِ".len(),
        });
        let mut url = InlineRun::protected_ltr("https://example.com/path", ProtectedKind::Url);
        url.strong_spans.push(StrongSpan {
            start: "https://example.com/".len(),
            end: url.text.len(),
        });
        let mut book = BookIr::new("book", "نمونه");
        book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
            id: "h".into(),
            level: 1,
            runs: vec![InlineRun::persian("فصل")],
        }));
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p".into(),
            runs: vec![persian, url, InlineRun::persian(" می‌رود.")],
        }));
        export_book_ir_persian_docx_with_contents(&output, &book).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&output).unwrap()).unwrap();
        let mut document = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        let mut rels = String::new();
        zip.by_name("word/_rels/document.xml.rels")
            .unwrap()
            .read_to_string(&mut rels)
            .unwrap();
        drop(zip);
        let reread = load_docx_file(&output).unwrap().text;
        fs::remove_file(output).unwrap();
        assert!(reread.contains("به باغِ https://example.com/path می‌رود."));
        assert!(document.contains("<w:b/><w:bCs/><w:rtl/><w:lang w:val=\"fa-IR\" w:bidi=\"fa-IR\"/></w:rPr><w:t xml:space=\"preserve\">باغِ"));
        assert_eq!(document.matches("<w:hyperlink r:id=").count(), 1);
        assert!(document.contains("<w:b/><w:bCs/><w:rtl w:val=\"0\"/><w:lang w:val=\"en-US\"/></w:rPr><w:t xml:space=\"preserve\">path"));
        assert_eq!(
            rels.matches("Target=\"https://example.com/path\"").count(),
            1
        );
    }

    #[test]
    fn canonical_word_book_has_reflowing_page_numbers_and_distinct_heading_levels() {
        let path = temp_docx();
        let mut book = BookIr::new("book", "نمونهٔ ساختگی");
        for (id, level, title) in [
            ("h1", 1, "فصل نخست"),
            ("h2", 2, "بخش اول"),
            ("h9", 9, "زیربخش"),
            ("h2-top", 1, "فصل دوم"),
        ] {
            book.blocks.push(BookBlock::ChapterHeading(HeadingBlock {
                id: id.into(),
                level,
                runs: vec![InlineRun::persian(title)],
            }));
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: format!("{id}-p"),
                runs: vec![InlineRun::persian("این متن می‌رود.")],
            }));
        }
        book.blocks.insert(
            2,
            BookBlock::SceneBreak(SceneBreakBlock {
                id: "s1".into(),
                marker: Some("⁂".into()),
            }),
        );
        export_book_ir_persian_docx(&path, &book).unwrap();

        let mut archive = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut part = |name| {
            let mut xml = String::new();
            archive
                .by_name(name)
                .unwrap()
                .read_to_string(&mut xml)
                .unwrap();
            xml
        };
        let document = part("word/document.xml");
        assert_eq!(document.matches("w:val=\"Heading1\"").count(), 2);
        assert!(document.contains("w:val=\"Heading2\""));
        assert!(document.contains("w:val=\"Heading9\""));
        assert!(document.contains("w:val=\"SceneBreak\""));
        assert!(document.contains("<w:footerReference w:type=\"default\" r:id=\"rIdPageFooter\"/>"));
        assert!(document.contains("<w:titlePg/>"));
        let styles = part("word/styles.xml");
        let chapter = styles
            .split_once("w:styleId=\"Heading1\"")
            .unwrap()
            .1
            .split_once("</w:style>")
            .unwrap()
            .0;
        let section = styles
            .split_once("w:styleId=\"Heading2\"")
            .unwrap()
            .1
            .split_once("</w:style>")
            .unwrap()
            .0;
        assert!(chapter.contains("<w:pageBreakBefore/>"));
        assert!(chapter.contains(r#"<w:jc w:val="start"/>"#));
        assert!(section.contains(r#"<w:jc w:val="start"/>"#));
        assert!(chapter.contains("<w:outlineLvl w:val=\"0\"/>"));
        assert!(section.contains("<w:keepNext/>"));
        assert!(section.contains("<w:outlineLvl w:val=\"1\"/>"));
        assert!(!section.contains("pageBreakBefore"));
        let relationships = part("word/_rels/document.xml.rels");
        assert!(relationships.contains("Id=\"rIdPageFooter\""));
        assert!(relationships.contains("relationships/footer\" Target=\"footer1.xml\""));
        let types = part("[Content_Types].xml");
        assert!(types.contains("PartName=\"/word/footer1.xml\""));
        let footer = part("word/footer1.xml");
        assert!(footer.contains("<w:fldSimple w:instr=\" PAGE \""));
        assert!(footer.contains("<w:jc w:val=\"center\"/>"));
        drop(archive);
        let reopened = load_docx_file(&path).unwrap();
        assert_eq!(reopened.text.matches("این متن می‌رود.").count(), 4);
        assert!(!reopened.text.contains(" PAGE "));

        let imported = crate::DocumentIngestor::default().ingest(&path).unwrap();
        fs::remove_file(path).ok();
        assert_eq!(
            imported
                .chapters
                .iter()
                .map(|chapter| chapter.title.as_str())
                .collect::<Vec<_>>(),
            ["فصل نخست", "فصل دوم"],
        );
        assert_eq!(imported.chapters[0].scenes.len(), 2);
        let rebuilt = crate::manuscript_to_book_ir(&imported).unwrap();
        let levels = rebuilt
            .blocks
            .iter()
            .filter_map(|block| match block {
                BookBlock::ChapterHeading(heading) => Some(heading.level),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(levels, [1, 2, 9, 1]);
        assert!(rebuilt.blocks.iter().any(|block| matches!(
            block, BookBlock::SceneBreak(scene) if scene.marker.as_deref() == Some("⁂")
        )));
    }

    #[test]
    fn book_ir_export_rejects_invalid_ir_before_writing() {
        let path = temp_docx();
        let mut book = BookIr::new("book-1", "نمونه");
        for _ in 0..2 {
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "duplicate".to_string(),
                runs: vec![InlineRun::persian("متن")],
            }));
        }

        let error = export_book_ir_persian_docx(&path, &book).unwrap_err();

        assert!(error.to_string().contains("DuplicateId"));
        assert!(!path.exists());
    }
}

#[cfg(test)]
mod script_tests {
    use super::*;

    #[test]
    fn verified_baseline_shifts_emit_native_word_properties_without_reversing_text() {
        let mut run = InlineRun::persian("ابجد");
        run.strong_spans
            .push(crate::InlineSpan { start: 0, end: 4 });
        run.sup_spans.push(crate::InlineSpan { start: 2, end: 4 });
        run.sub_spans.push(crate::InlineSpan { start: 4, end: 6 });
        let xml = inline_paragraph_xml(&[run], "Normal");
        assert_eq!(xml.matches("<w:vertAlign").count(), 2);
        let sup = xml.find("<w:vertAlign w:val=\"superscript\"/>").unwrap();
        let sub = xml.find("<w:vertAlign w:val=\"subscript\"/>").unwrap();
        let first = xml.find(">ا</w:t>").unwrap();
        let second = xml.find(">ب</w:t>").unwrap();
        let third = xml.find(">ج</w:t>").unwrap();
        let fourth = xml.find(">د</w:t>").unwrap();
        assert!(first < sup && sup < second && second < sub && sub < third && third < fourth);
        assert!(xml.contains("<w:b/><w:bCs/><w:vertAlign w:val=\"superscript\"/><w:rtl/>"));
    }
}
