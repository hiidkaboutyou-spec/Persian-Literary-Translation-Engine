use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

use crate::models::DocumentFormat;
use crate::parser::{base_source, file_stem_title, BlockKind, ParsedBlock, ParsedDocument};
use crate::{load_document, Document, DocumentError};

mod figures;
pub(crate) mod local_note_graph;
pub(crate) mod local_note_graph_profile;
pub(crate) mod native_notes;

pub(crate) const GENERATED_CONTENTS_TAG: &str = "PLTEBookContentsV1";
pub(crate) const GENERATED_SOFT_BREAKS_PROFILE: &str = "PLTEBookSoftBreaksV1";
pub(crate) const GENERATED_CREDIT_PROFILE: &str = "PLTEBookCoverCreditV1";
pub(crate) const GENERATED_CREDIT_AND_BREAKS_PROFILE: &str = "PLTEBookCoverCreditSoftBreaksV1";
pub(crate) const GENERATED_NATIVE_NOTES_PROFILE: &str = "PLTEBookFootnotesV1";
pub(crate) const GENERATED_CREDIT_AND_NATIVE_NOTES_PROFILE: &str = "PLTEBookCoverCreditFootnotesV1";
pub(crate) const GENERATED_COVER_TITLE_STYLE: &str = "PLTECoverTitle";
pub(crate) const GENERATED_COVER_CREDIT_STYLE: &str = "PLTECoverCredit";
// Built-in parser signal consumed before the manuscript metadata is returned.
pub(crate) const SOFT_BREAKS_PARSE_FLAG: &str = "_plte_docx_soft_breaks";

/// Read only bounded local images in the generated Word figure story.
pub fn read_preview_figures(
    bytes: &[u8],
    captions: &[(usize, &str)],
) -> std::collections::BTreeMap<String, crate::epub_figures::PublicationFigure> {
    figures::read(bytes, captions)
}

pub fn load_docx_file(path: impl AsRef<Path>) -> Result<Document, DocumentError> {
    let path = path.as_ref();
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(DocumentError::Zip)?;
    let native_profile = archive.by_name("docProps/core.xml").ok().and_then(|entry| {
        if entry.size() > 64 * 1024 {
            return None;
        }
        let mut core = String::new();
        entry.take(64 * 1024 + 1).read_to_string(&mut core).ok()?;
        extract_element(&core, "cp:category")
    });
    if is_native_note_profile(native_profile.as_deref()) {
        drop(archive);
        let parsed = parse_docx(path)?;
        let text = parsed
            .blocks
            .into_iter()
            .map(|b| b.text)
            .collect::<Vec<_>>()
            .join("\n");
        let title = file_stem_title(path);
        return Ok(load_document(title, text));
    }
    let mut document_xml = String::new();

    archive
        .by_name("word/document.xml")
        .map_err(DocumentError::Zip)?
        .read_to_string(&mut document_xml)?;

    let text = extract_docx_text(&without_generated_contents(&document_xml));
    if text.trim().is_empty() {
        return Err(DocumentError::EmptyDocument(path.to_path_buf()));
    }

    let title = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("Untitled")
        .to_string();

    Ok(load_document(title, text))
}

pub(crate) fn parse_docx(path: &Path) -> Result<ParsedDocument, DocumentError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|error| {
        DocumentError::CorruptedFile(format!(
            "{} is not a readable DOCX archive: {error}",
            path.display()
        ))
    })?;
    let core = read_docx_core(&mut archive);
    let profile = core
        .as_deref()
        .and_then(|value| extract_element(value, "cp:category"));
    let native_note_profile = is_native_note_profile(profile.as_deref());
    // Separate profile avoids reinterpreting arbitrary incoming Word links.
    // The local package marker alone is never authority for a graph.
    let local_note_profile = local_note_graph_profile::package_has_profile(&mut archive).is_some();
    let mut xml = String::new();
    let mut entry = archive.by_name("word/document.xml").map_err(|error| {
        DocumentError::CorruptedFile(format!("DOCX is missing word/document.xml: {error}"))
    })?;
    if native_note_profile || local_note_profile {
        if entry.size() > native_notes::MAX_DOCUMENT as u64 {
            return Err(unsupported_native_notes());
        }
        (&mut entry)
            .take(native_notes::MAX_DOCUMENT as u64 + 1)
            .read_to_string(&mut xml)?;
        if xml.len() > native_notes::MAX_DOCUMENT {
            return Err(unsupported_native_notes());
        }
    } else {
        entry.read_to_string(&mut xml)?;
    }
    drop(entry);
    let original_counts = if native_note_profile && xml.contains("endnoteReference") {
        Some(native_notes::reference_counts(&xml).ok_or_else(unsupported_native_endnotes)?)
    } else {
        None
    };
    let xml = without_generated_contents(&xml);
    let mut linked_paragraphs = if local_note_profile {
        const MAIN_RELS: &str = "word/_rels/document.xml.rels";
        if archive
            .file_names()
            .filter(|n| n.as_ref().is_ok_and(|n| n.eq_ignore_ascii_case(MAIN_RELS)))
            .count()
            != 1
        {
            return Err(unsupported_local_notes());
        }
        let relationships =
            native_notes::read_part(&mut archive, MAIN_RELS).ok_or_else(unsupported_local_notes)?;
        local_note_graph::verified_paragraphs(&xml, &relationships)
            .filter(|p| !p.is_empty())
            .ok_or_else(unsupported_local_notes)?
    } else {
        Default::default()
    };
    let (native_footnote_count, native_endnote_count) = original_counts.unwrap_or_default();
    if native_endnote_count > 0 && native_notes::reference_counts(&xml) != original_counts {
        return Err(unsupported_native_endnotes());
    }
    let core_title = core
        .as_deref()
        .and_then(|value| extract_element(value, "dc:title"))
        .filter(|v| !v.trim().is_empty());
    let title = core_title.clone().unwrap_or_else(|| file_stem_title(path));
    let author = core
        .as_deref()
        .and_then(|value| extract_element(value, "dc:creator"));
    let language = core
        .as_deref()
        .and_then(|value| extract_element(value, "dc:language"));
    // External and previously exported DOCX retain their exact historical
    // parsing behavior so existing source fingerprints do not change.
    let mut native_endnotes = if native_endnote_count > 0 {
        native_notes::read_endnotes(&mut archive, &xml).ok_or_else(unsupported_native_endnotes)?
    } else {
        Default::default()
    };
    let mut native_notes =
        if native_note_profile && (native_endnote_count == 0 || native_footnote_count > 0) {
            native_notes::read_notes(&mut archive, &xml).ok_or_else(unsupported_native_notes)?
        } else {
            Default::default()
        };
    let mut endnote_bodies = Vec::new();
    let preserve_docx_soft_breaks = native_note_profile
        || matches!(
            profile.as_deref(),
            Some(GENERATED_SOFT_BREAKS_PROFILE | GENERATED_CREDIT_AND_BREAKS_PROFILE)
        );
    let verify_generated_cover = matches!(
        profile.as_deref(),
        Some(
            GENERATED_CREDIT_PROFILE
                | GENERATED_CREDIT_AND_BREAKS_PROFILE
                | GENERATED_CREDIT_AND_NATIVE_NOTES_PROFILE
        )
    );
    let mut exact_cover_title = false;
    let mut exact_cover_credit = false;
    let base = base_source(path, DocumentFormat::Docx);
    let mut blocks = Vec::new();
    let mut duplicate_cover = false;
    for (index, paragraph_xml) in collect_elements(&xml, "w:p").into_iter().enumerate() {
        let offset = paragraph_xml.as_ptr() as usize - xml.as_ptr() as usize;
        let notes = native_notes.remove(&offset);
        let endnotes = native_endnotes.remove(&offset);
        // Insert verified ASCII label text only into the ingestion view,
        // ordered by the actual markers even when both stories share a line.
        let markers = || notes.iter().flatten().chain(endnotes.iter().flatten());
        let augmented = restore_automatic_labels(paragraph_xml, offset, markers());
        if augmented.is_none() && markers().any(|note| note.automatic_label.is_some()) {
            return Err(if endnotes.is_some() {
                unsupported_native_endnotes()
            } else {
                unsupported_native_notes()
            });
        }
        let mut text = extract_docx_text_with_profile(
            augmented.as_deref().unwrap_or(paragraph_xml),
            preserve_docx_soft_breaks,
        );
        if text.trim().is_empty() {
            if endnotes.is_some() {
                return Err(unsupported_native_endnotes());
            }
            if notes.is_some() {
                return Err(unsupported_native_notes());
            }
            continue;
        }
        let style = find_attribute_value(paragraph_xml, "w:pStyle", "w:val")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if verify_generated_cover {
            if index == 0 && style.eq_ignore_ascii_case(GENERATED_COVER_TITLE_STYLE) {
                exact_cover_title = core_title.as_deref() == Some(text.trim());
            } else if index == 1 && style.eq_ignore_ascii_case(GENERATED_COVER_CREDIT_STYLE) {
                exact_cover_credit = author.as_deref() == Some(text.trim());
            }
        }
        if blocks.is_empty()
            && style == "title"
            && core_title
                .as_deref()
                .is_some_and(|title| text.trim() == title.trim())
        {
            duplicate_cover = true;
        }
        let kind = if let Some(level) = style.strip_prefix("heading") {
            BlockKind::Heading(level.trim().parse::<u8>().unwrap_or(1).clamp(1, 9))
        } else if style == "scenebreak" || matches!(text.trim(), "***" | "---" | "* * *") {
            BlockKind::SceneBreak
        } else {
            BlockKind::Paragraph
        };
        let mut source = base.clone();
        source.resource = Some("word/document.xml".into());
        source.paragraph = Some(index + 1);
        source.docx_figure_caption = figures::is_caption_style(&style);
        let native_spans = if notes.is_some() || endnotes.is_some() {
            verified_native_note_spans(
                paragraph_xml,
                offset,
                notes.as_deref().unwrap_or_default(),
                endnotes.as_deref().unwrap_or_default(),
                preserve_docx_soft_breaks,
                &text,
            )
        } else {
            None
        };
        if let Some(marks) = native_spans {
            source.docx_native_footnote_marks = marks.footnotes;
            source.docx_native_endnote_marks = marks.endnotes;
        }
        source.publication_quote = kind == BlockKind::Paragraph
            && matches!(style.as_str(), "bookquote" | "quote" | "intensequote");
        if let Some(graph) = linked_paragraphs.remove(&offset) {
            if kind != BlockKind::Paragraph
                || text != graph.visible
                || notes.is_some()
                || endnotes.is_some()
            {
                return Err(unsupported_local_notes());
            }
            text = graph.marked;
            source.docx_local_note_anchors = graph.anchors;
        }
        blocks.push(ParsedBlock { kind, text, source });
        if let Some(notes) = endnotes {
            if kind == BlockKind::SceneBreak || (verify_generated_cover && index < 2) {
                return Err(unsupported_native_endnotes());
            }
            endnote_bodies.extend(notes);
        }
        // The checked XML reader records exact byte offsets; the historical
        // main-story slices must match them, not just nearby paragraph text.
        if let Some(notes) = notes {
            if kind == BlockKind::SceneBreak || (verify_generated_cover && index < 2) {
                return Err(unsupported_native_notes());
            }
            for note in notes {
                let mut source = base.clone();
                source.resource = Some(native_notes::PART.into());
                source.block_id = Some(format!("word-footnote-{}", note.id));
                source.docx_footnote = true;
                blocks.push(ParsedBlock {
                    kind: BlockKind::Paragraph,
                    text: note.text,
                    source,
                });
            }
        }
    }
    if !linked_paragraphs.is_empty() {
        return Err(unsupported_local_notes());
    }
    if !native_notes.is_empty() {
        return Err(unsupported_native_notes());
    }
    if !native_endnotes.is_empty() || endnote_bodies.len() != native_endnote_count {
        return Err(unsupported_native_endnotes());
    }
    // A standard cover that repeats core metadata is not an extra chapter.
    // Keep a title-only file readable, and never discard a mismatched title.
    if exact_cover_title && exact_cover_credit && blocks.len() > 2 {
        // Only our first two precisely matching front-matter paragraphs are
        // redundant; never strip changed or unmarked prose.
        blocks.drain(..2);
    } else if duplicate_cover && blocks.len() > 1 {
        blocks.remove(0);
    }
    if blocks.is_empty() {
        return Err(DocumentError::EmptyDocument(path.to_path_buf()));
    }
    if !endnote_bodies.is_empty() {
        let mut section = base.clone();
        section.resource = Some(native_notes::ENDNOTE_PART.into());
        section.block_id = Some("word-endnotes-section".into());
        blocks.push(ParsedBlock {
            kind: BlockKind::Heading(1),
            text: "یادداشت‌های پایانی".into(),
            source: section,
        });
        for note in endnote_bodies {
            let Some((_, label)) = note
                .automatic_label
                .as_ref()
                .or(note.custom_label_slot.as_ref())
            else {
                return Err(unsupported_native_endnotes());
            };
            let mut source = base.clone();
            source.resource = Some(native_notes::ENDNOTE_PART.into());
            source.block_id = Some(format!("word-endnote-{}", note.id));
            source.docx_endnote = true;
            source.docx_native_endnote_paragraph_breaks = note.paragraph_breaks;
            blocks.push(ParsedBlock {
                kind: BlockKind::Paragraph,
                text: format!("{label}. {}", note.text),
                source,
            });
        }
    }
    let mut metadata = std::collections::BTreeMap::new();
    if let Some(value) = &author {
        metadata.insert("author".into(), value.clone());
    }
    if let Some(value) = &language {
        metadata.insert("language".into(), value.clone());
    }
    if preserve_docx_soft_breaks {
        metadata.insert(SOFT_BREAKS_PARSE_FLAG.into(), String::new());
    }
    Ok(ParsedDocument {
        title,
        author,
        language,
        metadata,
        source: base,
        blocks,
    })
}

fn read_docx_core(archive: &mut ZipArchive<File>) -> Option<String> {
    let mut entry = archive.by_name("docProps/core.xml").ok()?;
    let mut value = String::new();
    entry.read_to_string(&mut value).ok().map(|_| value)
}

fn unsupported_local_notes() -> DocumentError {
    DocumentError::CorruptedFile("The generated Word file has note links that can no longer be verified. Keep the original and restore each complete local note link before importing again.".into())
}

fn is_native_note_profile(profile: Option<&str>) -> bool {
    matches!(
        profile,
        Some(GENERATED_NATIVE_NOTES_PROFILE | GENERATED_CREDIT_AND_NATIVE_NOTES_PROFILE)
    )
}

fn restore_automatic_labels<'a>(
    paragraph: &str,
    offset: usize,
    notes: impl Iterator<Item = &'a native_notes::Note>,
) -> Option<String> {
    let mut output = None::<String>;
    let mut last = 0;
    let mut ordered = notes
        .filter_map(|note| note.automatic_label.as_ref())
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(end, _)| *end);
    for (end, label) in ordered {
        let local = end.checked_sub(offset)?;
        let prefix = paragraph.get(last..local)?;
        // A logical note number cannot change protected manuscript text or XML
        // outside the already checked marker's owning paragraph.
        if !prefix.ends_with("/>") {
            return None;
        }
        let view = output.get_or_insert_with(|| String::with_capacity(paragraph.len() + 40));
        view.push_str(prefix);
        view.push_str("<w:t>");
        view.push_str(label);
        view.push_str("</w:t>");
        last = local;
    }
    let mut view = output?;
    view.push_str(paragraph.get(last..)?);
    Some(view)
}

struct NativeNoteSpans {
    footnotes: Vec<crate::models::DocxNativeNoteMark>,
    endnotes: Vec<crate::models::DocxNativeNoteMark>,
}

/// Derive spans using the very same text projection as the original import.
/// The scratch XML is never stored, sent to a provider, or used as prose.
fn verified_native_note_spans(
    paragraph: &str,
    offset: usize,
    footnotes: &[native_notes::Note],
    endnotes: &[native_notes::Note],
    preserve_soft_breaks: bool,
    exact_text: &str,
) -> Option<NativeNoteSpans> {
    const START: char = '\u{e712}';
    const END: char = '\u{e713}';
    if exact_text.contains([START, END]) {
        return None;
    }
    let mut edits = Vec::with_capacity(footnotes.len() + endnotes.len());
    for note in footnotes {
        let ((offset, label), insert) = if let Some(label) = &note.automatic_label {
            (label, true)
        } else {
            (note.custom_label_slot.as_ref()?, false)
        };
        edits.push((
            *offset,
            label.as_str(),
            insert,
            note.id,
            false,
            note.footnote_placement,
        ));
    }
    for note in endnotes {
        let ((offset, label), insert) = if let Some(label) = &note.automatic_label {
            (label, true)
        } else {
            (note.custom_label_slot.as_ref()?, false)
        };
        edits.push((*offset, label.as_str(), insert, note.id, true, None));
    }
    edits.sort_by_key(|e| e.0);
    let mut scratch = String::new();
    let mut last = 0;
    let mut labels = Vec::with_capacity(edits.len());
    for (position, label, insert, id, endnote, footnote_placement) in edits {
        let index = position.checked_sub(offset)?;
        let prefix = paragraph.get(last..index)?;
        scratch.push_str(prefix);
        if insert {
            if !prefix.ends_with("/>") {
                return None;
            }
            scratch.push_str("<w:t>");
            last = index;
        } else {
            last = index.checked_add(label.len())?;
            if paragraph.get(index..last)? != label {
                return None;
            }
        }
        scratch.push(START);
        scratch.push_str(label);
        scratch.push(END);
        labels.push((id, label, endnote, insert, footnote_placement));
        if insert {
            scratch.push_str("</w:t>");
        }
    }
    scratch.push_str(paragraph.get(last..)?);
    let projected = extract_docx_text_with_profile(&scratch, preserve_soft_breaks);
    let mut rest = projected.as_str();
    let mut plain = String::new();
    let mut foot = Vec::with_capacity(footnotes.len());
    let mut ends = Vec::with_capacity(endnotes.len());
    for (id, label, endnote, automatic, footnote_placement) in labels {
        let (prefix, tail) = rest.split_once(START)?;
        if prefix.contains(END) {
            return None;
        }
        rest = tail.strip_prefix(label)?.strip_prefix(END)?;
        plain.push_str(prefix);
        let start = plain.len();
        plain.push_str(label);
        (if endnote { &mut ends } else { &mut foot }).push(crate::models::DocxNativeNoteMark {
            automatic_endnote: endnote && automatic,
            footnote_placement,
            id,
            start,
            end: plain.len(),
            label: label.to_owned(),
        });
    }
    if rest.contains([START, END]) {
        return None;
    }
    plain.push_str(rest);
    (plain == exact_text).then_some(NativeNoteSpans {
        footnotes: foot,
        endnotes: ends,
    })
}

fn unsupported_native_notes() -> DocumentError {
    DocumentError::InvalidStructure(
        "generated Word footnotes could not be read without losing note content".into(),
    )
}

fn unsupported_native_endnotes() -> DocumentError {
    DocumentError::InvalidStructure(
        "Word endnotes in this generated copy cannot be read safely. Keep this file and move the notes to visible text in a separate copy before reimporting.".into(),
    )
}

/// A live automatic contents control holds derived front matter, not new prose.
/// Word-compatible editors can remove our tag on save, so also identify a
/// standard TOC gallery control containing a real TOC instruction. Ordinary
/// content controls and TOC-styled text are not sufficient evidence.
pub(crate) fn without_generated_contents(xml: &str) -> std::borrow::Cow<'_, str> {
    let mut cleaned = String::new();
    let mut retained_from = 0;
    for (start, tag) in xml.match_indices("<w:sdt>") {
        if start < retained_from {
            continue;
        }
        let remainder = &xml[start + tag.len()..];
        let Some(properties) = remainder.trim_start().strip_prefix("<w:sdtPr>") else {
            continue;
        };
        let Some((properties, body)) = properties.split_once("</w:sdtPr>") else {
            continue;
        };
        if properties.contains("<w:sdt>") || properties.contains("</w:sdt>") {
            continue;
        }
        let engine_tag = find_attribute_value(properties, "w:tag", "w:val")
            .is_some_and(|tag| tag == GENERATED_CONTENTS_TAG);
        let standard_gallery = find_attribute_value(properties, "w:docPartGallery", "w:val")
            .is_some_and(|gallery| gallery.eq_ignore_ascii_case("Table of Contents"));
        if !engine_tag && !standard_gallery {
            continue;
        }
        let Some(end_in_body) = end_of_content_control(body) else {
            continue;
        };
        if !collect_elements(&body[..end_in_body], "w:instrText")
            .into_iter()
            .filter_map(|instruction| extract_element(instruction, "w:instrText"))
            .any(|instruction| instruction.split_whitespace().next() == Some("TOC"))
        {
            continue;
        }
        cleaned.push_str(&xml[retained_from..start]);
        retained_from = xml.len() - body.len() + end_in_body;
    }
    if retained_from == 0 {
        return std::borrow::Cow::Borrowed(xml);
    }
    cleaned.push_str(&xml[retained_from..]);
    std::borrow::Cow::Owned(cleaned)
}

/// Check that the generated block is balanced before it can hide any text.
fn end_of_content_control(body: &str) -> Option<usize> {
    let mut depth = 1;
    let mut offset = 0;
    for token in body.split_inclusive('>') {
        offset += token.len();
        match token.rsplit('<').next() {
            Some("w:sdt>") => depth += 1,
            Some("/w:sdt>") => {
                depth -= 1;
                if depth == 0 {
                    return Some(offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut output = Vec::new();
    let mut cursor = 0;
    while let Some(start_rel) = xml[cursor..].find(&open) {
        let start = cursor + start_rel;
        let Some(end_rel) = xml[start..].find(&close) else {
            break;
        };
        let end = start + end_rel + close.len();
        output.push(&xml[start..end]);
        cursor = end;
    }
    output
}

fn extract_element(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let start = xml.find(&open)?;
    let body = start + xml[start..].find('>')? + 1;
    let close = format!("</{name}>");
    let end = body + xml[body..].find(&close)?;
    Some(decode_xml_entities(xml[body..end].trim()))
}

fn find_attribute_value(xml: &str, tag: &str, attribute: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}"))?;
    let end = start + xml[start..].find('>')?;
    let tag = &xml[start..=end];
    for quote in ['"', '\''] {
        let pattern = format!("{attribute}={quote}");
        if let Some(pos) = tag.find(&pattern) {
            let value = &tag[pos + pattern.len()..];
            return Some(value[..value.find(quote)?].to_string());
        }
    }
    None
}

pub(crate) fn extract_docx_text(xml: &str) -> String {
    extract_docx_text_with_profile(xml, false)
}

fn extract_docx_text_with_profile(xml: &str, preserve_docx_soft_breaks: bool) -> String {
    let mut output = String::new();
    let mut cursor = 0;

    while let Some(relative_start) = xml[cursor..].find('<') {
        let start = cursor + relative_start;
        let Some(relative_end) = xml[start..].find('>') else {
            break;
        };
        let end = start + relative_end;
        let tag = &xml[start + 1..end];

        if tag == "w:t" || tag.starts_with("w:t ") {
            let text_start = end + 1;
            if let Some(close_rel) = xml[text_start..].find("</w:t>") {
                let text_end = text_start + close_rel;
                output.push_str(&decode_xml_entities(&xml[text_start..text_end]));
                cursor = text_end + "</w:t>".len();
                continue;
            }
        } else if tag == "/w:p" {
            if !output.ends_with('\n') {
                output.push('\n');
            }
        } else if tag == "w:tab/" || tag == "w:tab /" {
            output.push('\t');
        } else if matches!(tag, "w:br/" | "w:br /")
            || tag.starts_with("w:br ")
            || (preserve_docx_soft_breaks && matches!(tag, "w:cr/" | "w:cr /"))
        {
            output.push('\n');
        }

        cursor = end + 1;
    }

    output.trim().to_string()
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::extract_docx_text;

    #[test]
    fn verified_footnote_offsets_keep_repeated_numbers_and_other_native_story_distinct() {
        use super::{native_notes::Note, verified_native_note_spans, NativeNoteSpans};
        let p = "<w:p><w:r><w:t>  سر 1 </w:t><w:footnoteReference w:id=\"8\"/>                 <w:t>1</w:t><w:t> A 7 </w:t><w:endnoteReference w:id=\"8\"/>                 <w:t> میان 17 </w:t><w:footnoteReference w:id=\"2\"/><w:t>17</w:t></w:r></w:p>";
        let custom = |id, found: &str, label: &str| Note {
            id,
            text: String::new(),
            automatic_label: None,
            paragraph_breaks: None,
            footnote_placement: None,
            custom_label_slot: Some((p.find(found).unwrap() + "<w:t>".len(), label.to_owned())),
        };
        let foot = [
            custom(8, "<w:t>1</w:t>", "1"),
            custom(2, "<w:t>17</w:t>", "17"),
        ];
        let reference = "<w:endnoteReference w:id=\"8\"/>";
        let end = [Note {
            id: 8,
            text: String::new(),
            automatic_label: Some((p.find(reference).unwrap() + reference.len(), "7".into())),
            paragraph_breaks: None,
            footnote_placement: None,
            custom_label_slot: None,
        }];
        let actual = "سر 1 1 A 7 7 میان 17 17";
        let NativeNoteSpans {
            footnotes: marks,
            endnotes: ends,
        } = verified_native_note_spans(p, 0, &foot, &end, false, actual).unwrap();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].id, 8);
        assert_eq!(ends[0].start, "سر 1 1 A 7 ".len());
        assert_eq!(&actual[ends[0].start..ends[0].end], "7");
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].id, 8);
        assert_eq!(marks[0].start, "سر 1 ".len());
        assert_eq!(marks[1].id, 2);
        assert_eq!(marks[1].start, "سر 1 1 A 7 7 میان 17 ".len());
        assert_eq!(marks[1].end, actual.len());
        assert!(verified_native_note_spans(
            p,
            0,
            &foot,
            &end,
            false,
            "plausible different text 1 17"
        )
        .is_none());
        let collided = format!("{actual}\u{e712}");
        assert!(verified_native_note_spans(p, 0, &foot, &end, false, &collided).is_none());
    }

    #[test]
    fn only_a_balanced_control_with_a_toc_field_is_removed_from_word_reimport() {
        use super::without_generated_contents;
        let xml = r#"<w:body><w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:r><w:instrText xml:space="preserve"> TOC \o &quot;1-9&quot; \h </w:instrText><w:t>derived chapter index</w:t></w:r></w:p><w:sdt><w:sdtPr><w:id w:val="5"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>derived nested cache</w:t></w:r></w:p></w:sdtContent></w:sdt></w:sdtContent></w:sdt><w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr><w:r><w:t>ordinary user text</w:t></w:r></w:p></w:sdtContent></w:sdt><w:p><w:r><w:t>actual book text</w:t></w:r></w:p></w:body>"#;
        let filtered = without_generated_contents(xml);
        assert!(!filtered.contains("derived"));
        assert!(filtered.contains("ordinary user text") && filtered.contains("actual book text"));
        let malformed = r#"<w:sdt><w:sdtPr><w:tag w:val="PLTEBookContentsV1"/></w:sdtPr><w:sdtContent><w:p><w:r><w:instrText>TOC</w:instrText><w:t>tail remains visible</w:t></w:r></w:p>"#;
        assert_eq!(without_generated_contents(malformed), malformed);
    }

    #[test]
    fn extracts_paragraphs_and_inline_runs() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Hello </w:t></w:r><w:r><w:t>world</w:t></w:r></w:p><w:p><w:r><w:t>Second line</w:t></w:r></w:p></w:body></w:document>"#;
        assert_eq!(extract_docx_text(xml), "Hello world\nSecond line");
    }

    #[test]
    fn decodes_common_xml_entities() {
        let xml = r#"<w:p><w:r><w:t>Tom &amp; Jerry &lt;3</w:t></w:r></w:p>"#;
        assert_eq!(extract_docx_text(xml), "Tom & Jerry <3");
    }

    #[test]
    fn preserves_tabs_and_line_breaks() {
        let xml = r#"<w:p><w:r><w:t>A</w:t></w:r><w:tab/><w:r><w:t>B</w:t></w:r><w:br/><w:r><w:t>C</w:t></w:r></w:p>"#;
        assert_eq!(extract_docx_text(xml), "A\tB\nC");
    }

    #[test]
    fn accepts_text_nodes_with_xml_space_attribute() {
        let xml = r#"<w:p><w:r><w:t xml:space="preserve"> spaced </w:t></w:r></w:p>"#;
        assert_eq!(extract_docx_text(xml), "spaced");
    }

    #[test]
    fn does_not_confuse_table_tags_with_text_nodes() {
        let xml = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell text</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        assert_eq!(extract_docx_text(xml), "Cell text");
    }
}
