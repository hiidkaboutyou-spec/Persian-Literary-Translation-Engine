use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

#[cfg(feature = "bookforge-epub")]
use std::collections::HashMap;

#[cfg(feature = "bookforge-epub")]
use bookforge_core::{
    ir::{Block as BookForgeBlock, BlockKind as BookForgeBlockKind},
    BookforgeError,
};

use crate::models::DocumentFormat;
use crate::parser::{
    base_source, file_stem_title as parser_file_stem_title, BlockKind, ParsedBlock, ParsedDocument,
};
use crate::{load_document, Document, DocumentError};

const BOOKFORGE_REVISION: &str = "16c424b24ef218449c7df6b58744dcfe2dcbe59b";

pub fn load_epub_file(path: impl AsRef<Path>) -> Result<Document, DocumentError> {
    let path = path.as_ref();
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(DocumentError::Zip)?;

    let container_xml = read_zip_entry(&mut archive, "META-INF/container.xml")?;
    let opf_path = extract_rootfile_path(&container_xml).ok_or_else(|| {
        DocumentError::InvalidStructure("EPUB container has no rootfile".to_string())
    })?;
    let opf_xml = read_zip_entry(&mut archive, &opf_path)?;
    let base_dir = Path::new(&opf_path)
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .to_path_buf();

    let title = extract_metadata_title(&opf_xml)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| file_stem_title(path));

    let manifest = extract_manifest_items(&opf_xml);
    let spine = extract_spine_ids(&opf_xml);
    if spine.is_empty() {
        return Err(DocumentError::InvalidStructure(
            "EPUB package has an empty spine".to_string(),
        ));
    }

    let mut sections = Vec::new();
    for idref in spine {
        let Some(href) = manifest
            .iter()
            .find(|item| item.id == idref)
            .map(|item| item.href.as_str())
        else {
            continue;
        };

        let entry_path = normalize_archive_path(&base_dir, href);
        let html = read_zip_entry(&mut archive, &entry_path)?;
        let text = extract_html_text(&html);
        if !text.trim().is_empty() {
            sections.push(text);
        }
    }

    let text = sections.join("\n\n");
    if text.trim().is_empty() {
        return Err(DocumentError::EmptyDocument(path.to_path_buf()));
    }

    Ok(load_document(title, text))
}

pub(crate) fn parse_epub(path: &Path) -> Result<ParsedDocument, DocumentError> {
    #[cfg(feature = "bookforge-epub")]
    {
        parse_epub_bookforge(path)
    }

    #[cfg(not(feature = "bookforge-epub"))]
    {
        parse_epub_builtin(path)
    }
}

#[cfg(feature = "bookforge-epub")]
fn parse_epub_bookforge(path: &Path) -> Result<ParsedDocument, DocumentError> {
    let book = bookforge_epub::read_epub(path).map_err(|error| match error {
        BookforgeError::Io(error) => DocumentError::Io(error),
        BookforgeError::Zip(error) => DocumentError::CorruptedFile(format!(
            "BookForge could not read {} as an EPUB ZIP archive: {error}",
            path.display()
        )),
        BookforgeError::Xml(error) => DocumentError::CorruptedFile(format!(
            "BookForge found invalid EPUB XML in {}: {error}",
            path.display()
        )),
        BookforgeError::InvalidInput(message) => DocumentError::InvalidStructure(format!(
            "BookForge EPUB validation rejected {}: {message}",
            path.display()
        )),
    })?;

    let mut title = book
        .metadata
        .title
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| parser_file_stem_title(path));
    let mut author = book
        .metadata
        .creators
        .iter()
        .find(|value| !value.trim().is_empty())
        .cloned();
    let language = book
        .metadata
        .language
        .clone()
        .filter(|value| !value.trim().is_empty());

    let root = base_source(path, DocumentFormat::Epub);
    let block_by_id = book
        .blocks
        .iter()
        .map(|block| (block.id.0.as_str(), block))
        .collect::<HashMap<_, _>>();
    let mut parsed_blocks = Vec::new();
    let mut cross_pairs = read_cross_note_pairs(path, &book, &block_by_id).unwrap_or_default();
    let mut supplemental = None;
    let mut note_budget = 8 * crate::epub_note_pairs::MAX_NOTE_RESOURCE;
    let mut title_budget = 8 * crate::epub_note_pairs::MAX_NOTE_RESOURCE;
    let mut authored_title_budget = 64 * crate::epub_note_pairs::MAX_NOTE_RESOURCE;
    let opf_xml = read_epub_package_xml(path).ok();
    let authored = opf_xml
        .as_deref()
        .and_then(|xml| extract_element_text(xml, "dc:identifier"))
        .is_some_and(|id| {
            id.strip_prefix("urn:literary-engine:book-prose-v1:b-")
                .is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_hexdigit())
                })
        });
    let repeated_hrefs = book.spine.iter().filter_map(|s| s.href.as_deref()).fold(
        std::collections::BTreeMap::new(),
        |mut counts, href| {
            *counts.entry(href).or_insert(0_u32) += 1;
            counts
        },
    );

    // BookForge exposes synthetic sections for OPF/nav/NCX metadata in addition
    // to real spine content. Only real spine sections are translation input.
    for section in book
        .sections
        .iter()
        .filter(|section| section.spine_index < book.spine.len())
    {
        let source_blocks = section
            .block_ids
            .iter()
            .filter_map(|id| block_by_id.get(id.0.as_str()).copied())
            .collect::<Vec<_>>();
        let mut note_pairs = if repeated_hrefs.get(section.href.as_str()) == Some(&1)
            && source_blocks
                .iter()
                .any(|b| b.kind == BookForgeBlockKind::Footnote)
        {
            read_bounded_note_resource(path, &section.href, &mut supplemental, &mut note_budget)
                .and_then(|xml| {
                    crate::epub_note_pairs::find_pairs(&xml, &section.href, &source_blocks)
                })
                .unwrap_or_default()
        } else {
            Default::default()
        };
        // A newly authored prose EPUB explicitly marks its hidden title.
        // Leave older imports and their stable editor addresses unchanged.
        let skip_authored_title = match source_blocks.as_slice() {
            [first, second, ..]
                if authored
                    && book.spine.len() <= 64
                    && repeated_hrefs.get(section.href.as_str()) == Some(&1)
                    && first.kind == BookForgeBlockKind::Paragraph
                    && first.inline_marks.is_empty()
                    && second.kind == BookForgeBlockKind::Heading(1) =>
            {
                let text = bookforge_block_text(first);
                let heading = bookforge_block_text(second);
                if !text.is_empty()
                    && crate::visible_epub_publication_text(&heading, &heading)
                        .is_some_and(|value| value == text)
                {
                    read_bounded_note_resource(
                        path,
                        &section.href,
                        &mut supplemental,
                        &mut authored_title_budget,
                    )
                    .and_then(|xml| {
                        crate::epub_note_pairs::authored_prose_head_title(&xml, first, second)
                    })
                    .is_some()
                } else {
                    false
                }
            }
            _ => false,
        };
        let shadow_title = match source_blocks.as_slice() {
            [first, second, ..]
                if repeated_hrefs.get(section.href.as_str()) == Some(&1)
                    && first.kind == BookForgeBlockKind::Paragraph
                    && second.kind == BookForgeBlockKind::Heading(1)
                    && first.inline_marks.is_empty()
                    && second.inline_marks.is_empty() =>
            {
                let text = bookforge_block_text(first);
                if !text.is_empty()
                    && text == bookforge_block_text(second)
                    && section.title.as_deref() == Some(&text)
                {
                    read_bounded_note_resource(
                        path,
                        &section.href,
                        &mut supplemental,
                        &mut title_budget,
                    )
                    .and_then(|xml| {
                        crate::epub_note_pairs::repeated_head_title(&xml, first, second)
                    })
                    .map(|()| (first.id.0.as_str(), second.id.0.as_str()))
                } else {
                    None
                }
            }
            _ => None,
        };
        let mut section_blocks = Vec::new();
        for block_id in &section.block_ids {
            if skip_authored_title
                && source_blocks
                    .first()
                    .is_some_and(|first| first.id == *block_id)
            {
                continue;
            }
            let Some(block) = block_by_id.get(block_id.0.as_str()) else {
                continue;
            };
            let Some(kind) = map_bookforge_block_kind(&block.kind) else {
                continue;
            };
            let text = bookforge_block_text(block);
            if text.is_empty() {
                continue;
            }
            let kind = if matches!(text.as_str(), "***" | "---" | "* * *") {
                BlockKind::SceneBreak
            } else {
                kind
            };
            let ids = |role: &str| {
                block
                    .inline_marks
                    .iter()
                    .filter(|mark| mark.kind == role && mark.id.starts_with('m'))
                    .map(|mark| mark.id.clone())
                    .collect::<Vec<_>>()
            };
            let break_ids = block
                .inline_marks
                .iter()
                .filter(|mark| mark.kind == "br" && mark.id.starts_with('r'))
                .map(|mark| mark.id.clone())
                .collect::<Vec<_>>();
            section_blocks.push((
                kind,
                text,
                block.id.0.clone(),
                ids("strong"),
                ids("em"),
                ids("sup"),
                ids("sub"),
                break_ids,
                block.kind == BookForgeBlockKind::Quote,
                block.kind == BookForgeBlockKind::Footnote,
            ));
        }

        if section_blocks.is_empty() {
            continue;
        }

        let mut paragraph_index = 0usize;
        let has_explicit_heading = section_blocks
            .first()
            .is_some_and(|(kind, _, _, _, _, _, _, _, _, _)| matches!(kind, BlockKind::Heading(_)));
        if !has_explicit_heading {
            let section_title = section
                .title
                .clone()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| {
                    Path::new(&section.href)
                        .file_stem()
                        .and_then(|value| value.to_str())
                        .unwrap_or("Chapter")
                        .replace(['-', '_'], " ")
                });
            paragraph_index += 1;
            let mut source = root.clone();
            source.resource = Some(section.href.clone());
            source.paragraph = Some(paragraph_index);
            parsed_blocks.push(ParsedBlock {
                kind: BlockKind::Heading(section.heading_level.unwrap_or(1).max(1)),
                text: section_title,
                source,
            });
        }

        for (
            kind,
            text,
            block_id,
            strong_ids,
            em_ids,
            sup_ids,
            sub_ids,
            break_ids,
            quote,
            footnote,
        ) in section_blocks
        {
            paragraph_index += 1;
            let mut source = root.clone();
            source.resource = Some(section.href.clone());
            source.paragraph = Some(paragraph_index);
            source.epub_note_references = note_pairs.remove(&block_id).unwrap_or_default();
            if let Some(additional) = cross_pairs.remove(&block_id) {
                source.epub_note_references.extend(additional);
            }
            source.epub_head_title_duplicates = shadow_title
                .filter(|(hidden, _)| *hidden == block_id)
                .map(|(_, visible)| visible.to_owned());
            source.block_id = Some(block_id);
            source.epub_strong_marker_ids = strong_ids;
            source.epub_em_marker_ids = em_ids;
            source.epub_sup_marker_ids = sup_ids;
            source.epub_sub_marker_ids = sub_ids;
            source.epub_break_marker_ids = break_ids;
            source.publication_quote = quote && kind == BlockKind::Paragraph;
            source.epub_footnote = footnote;
            if let Some(caption) = block_by_id
                .get(source.block_id.as_deref().unwrap_or_default())
                .filter(|b| b.kind == BookForgeBlockKind::Caption)
            {
                source.epub_caption_dom_path = caption.dom_path.0.clone();
            }
            parsed_blocks.push(ParsedBlock { kind, text, source });
        }
    }

    if parsed_blocks.is_empty() {
        return Err(DocumentError::EmptyDocument(path.to_path_buf()));
    }

    let mut metadata = std::collections::BTreeMap::new();
    metadata.insert("epub_reader".into(), "bookforge".into());
    metadata.insert("bookforge_revision".into(), BOOKFORGE_REVISION.into());
    metadata.insert("bookforge_book_id".into(), book.id.0.clone());
    metadata.insert("manifest_count".into(), book.manifest.len().to_string());
    metadata.insert("spine_count".into(), book.spine.len().to_string());
    metadata.insert("section_count".into(), book.sections.len().to_string());
    metadata.insert("block_count".into(), book.blocks.len().to_string());
    if let Some(opf_xml) = opf_xml {
        merge_package_metadata(&mut metadata, &opf_xml);
        // The pinned BookForge reader keeps only the first XML text event in
        // a metadata value. Only our authored profile recomposes the complete
        // title and author across escaped XML entities. Existing source
        // packages keep their historical title, author and source identity.
        if authored
            || metadata.get("epub_identifier").is_some_and(|id| {
                id.strip_prefix("urn:literary-engine:book:b-")
                    .is_some_and(|rest| {
                        !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
            })
        {
            if let Some(value) =
                extract_element_text(&opf_xml, "dc:title").filter(|value| !value.is_empty())
            {
                title = value;
            }
            author = extract_element_text(&opf_xml, "dc:creator").filter(|value| !value.is_empty());
        }
    }
    if let Some(value) = &author {
        metadata.insert("author".into(), value.clone());
    }
    if let Some(value) = &language {
        metadata.insert("language".into(), value.clone());
    }

    Ok(ParsedDocument {
        title,
        author,
        language,
        metadata,
        source: root,
        blocks: parsed_blocks,
    })
}

#[cfg(feature = "bookforge-epub")]
fn read_cross_note_pairs(
    path: &Path,
    book: &bookforge_core::ir::Book,
    block_by_id: &HashMap<&str, &bookforge_core::ir::Block>,
) -> Option<crate::epub_note_pairs::NotePairs> {
    use crate::epub_note_pairs::{
        find_cross_pairs, NoteDocument, MAX_CROSS_NOTE_BYTES, MAX_CROSS_NOTE_MEMBERS,
        MAX_NOTE_RESOURCE,
    };
    if !(2..=MAX_CROSS_NOTE_MEMBERS).contains(&book.spine.len())
        || !book.blocks.iter().any(|b| {
            b.kind == BookForgeBlockKind::Footnote
                || (b.kind == BookForgeBlockKind::ListItem
                    && b.inline_marks.iter().any(|mark| mark.kind == "a"))
        })
    {
        return None;
    }
    let sections = book
        .sections
        .iter()
        .filter(|section| section.spine_index < book.spine.len())
        .collect::<Vec<_>>();
    if sections.len() != book.spine.len() {
        return None;
    }
    let mut indices = std::collections::BTreeSet::new();
    if sections.iter().any(|section| {
        !indices.insert(section.spine_index)
            || book.spine[section.spine_index].href.as_deref() != Some(section.href.as_str())
    }) {
        return None;
    }
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    if archive.len() > 10_000 || archive.has_overlapping_entries().ok()? {
        return None;
    }
    let mut counts = std::collections::BTreeMap::new();
    for name in archive.file_names() {
        *counts
            .entry(name.ok()?.to_ascii_lowercase())
            .or_insert(0_u32) += 1;
    }
    // A whole bounded set of spine documents is necessary to disambiguate
    // incoming links. Never bind a cross-document note from a partial scan.
    let mut snapshots = Vec::new();
    let mut remaining = MAX_CROSS_NOTE_BYTES;
    for section in sections {
        if counts.get(&section.href.to_ascii_lowercase()) != Some(&1) {
            return None;
        }
        let entry = archive.by_name(&section.href).ok()?;
        let limit = MAX_NOTE_RESOURCE.min(remaining);
        if entry.is_dir() || entry.size() > limit {
            return None;
        }
        let mut xhtml = String::new();
        entry.take(limit + 1).read_to_string(&mut xhtml).ok()?;
        if xhtml.len() as u64 > limit {
            return None;
        }
        remaining -= xhtml.len() as u64;
        let blocks = section
            .block_ids
            .iter()
            .map(|id| block_by_id.get(id.0.as_str()).copied())
            .collect::<Option<Vec<_>>>()?;
        snapshots.push((section.href.as_str(), xhtml, blocks));
    }
    let documents = snapshots
        .iter()
        .map(|(member, xhtml, blocks)| NoteDocument {
            member,
            xhtml,
            blocks,
        })
        .collect::<Vec<_>>();
    find_cross_pairs(&documents)
}

#[cfg(feature = "bookforge-epub")]
fn read_bounded_note_resource(
    path: &Path,
    member: &str,
    supplemental: &mut Option<ZipArchive<File>>,
    budget: &mut u64,
) -> Option<String> {
    let limit = crate::epub_note_pairs::MAX_NOTE_RESOURCE;
    if *budget < limit {
        return None;
    }
    *budget -= limit; // Charge every attempt, including unreadable or oversized resources.
    if supplemental.is_none() {
        *supplemental = ZipArchive::new(File::open(path).ok()?).ok();
    }
    let entry = supplemental.as_mut()?.by_name(member).ok()?;
    if entry.size() > limit {
        return None;
    }
    let mut xml = String::new();
    entry.take(limit + 1).read_to_string(&mut xml).ok()?;
    (xml.len() as u64 <= limit).then_some(xml)
}

#[cfg(feature = "bookforge-epub")]
fn map_bookforge_block_kind(kind: &BookForgeBlockKind) -> Option<BlockKind> {
    match kind {
        BookForgeBlockKind::Heading(level) => Some(BlockKind::Heading((*level).max(1))),
        BookForgeBlockKind::PageFurniture | BookForgeBlockKind::Code => None,
        BookForgeBlockKind::Paragraph
        | BookForgeBlockKind::ListItem
        | BookForgeBlockKind::Quote
        | BookForgeBlockKind::TableCell
        | BookForgeBlockKind::TableRow
        | BookForgeBlockKind::Footnote
        | BookForgeBlockKind::Caption
        | BookForgeBlockKind::Unknown => Some(BlockKind::Paragraph),
    }
}

#[cfg(feature = "bookforge-epub")]
fn bookforge_block_text(block: &BookForgeBlock) -> String {
    block
        .text_runs
        .iter()
        .map(|run| run.text.as_str())
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(not(feature = "bookforge-epub"))]
fn parse_epub_builtin(path: &Path) -> Result<ParsedDocument, DocumentError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|error| {
        DocumentError::CorruptedFile(format!(
            "{} is not a readable EPUB archive: {error}",
            path.display()
        ))
    })?;
    let container = read_zip_entry(&mut archive, "META-INF/container.xml")
        .map_err(|error| DocumentError::CorruptedFile(error.to_string()))?;
    let opf_path = extract_rootfile_path(&container)
        .ok_or_else(|| DocumentError::InvalidStructure("EPUB container has no rootfile".into()))?;
    let opf = read_zip_entry(&mut archive, &opf_path)
        .map_err(|error| DocumentError::CorruptedFile(error.to_string()))?;
    let base_dir = Path::new(&opf_path)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let title = extract_metadata_title(&opf)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| parser_file_stem_title(path));
    let author =
        extract_element_text(&opf, "dc:creator").or_else(|| extract_element_text(&opf, "creator"));
    let language = extract_element_text(&opf, "dc:language")
        .or_else(|| extract_element_text(&opf, "language"));
    let manifest = extract_manifest_items(&opf);
    let spine = extract_spine_ids(&opf);
    if spine.is_empty() {
        return Err(DocumentError::InvalidStructure(
            "EPUB package has an empty spine".into(),
        ));
    }
    let root = base_source(path, DocumentFormat::Epub);
    let mut blocks = Vec::new();
    for idref in spine {
        let Some(href) = manifest
            .iter()
            .find(|item| item.id == idref)
            .map(|item| item.href.as_str())
        else {
            continue;
        };
        let resource = normalize_archive_path(base_dir, href);
        let html = read_zip_entry(&mut archive, &resource).map_err(|error| {
            DocumentError::CorruptedFile(format!(
                "failed to read EPUB spine resource {resource}: {error}"
            ))
        })?;
        let text = extract_html_text(&html);
        if text.trim().is_empty() {
            continue;
        }
        let mut location = root.clone();
        location.resource = Some(resource.clone());
        let lines = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>();
        let has_explicit_heading = lines
            .first()
            .is_some_and(|line| crate::parser::looks_like_chapter_heading(line));
        if !has_explicit_heading {
            let mut source = location.clone();
            source.paragraph = Some(1);
            let section_title = Path::new(href)
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("Chapter")
                .replace(['-', '_'], " ");
            blocks.push(ParsedBlock {
                kind: BlockKind::Heading(1),
                text: section_title,
                source,
            });
        }
        for (index, line) in lines.into_iter().enumerate() {
            let mut source = location.clone();
            source.paragraph = Some(index + 1);
            let value = line.trim().to_string();
            let kind = if index == 0 && has_explicit_heading {
                BlockKind::Heading(1)
            } else if matches!(value.as_str(), "***" | "---" | "* * *") {
                BlockKind::SceneBreak
            } else {
                BlockKind::Paragraph
            };
            blocks.push(ParsedBlock {
                kind,
                text: value,
                source,
            });
        }
    }
    if blocks.is_empty() {
        return Err(DocumentError::EmptyDocument(path.to_path_buf()));
    }
    let mut metadata = std::collections::BTreeMap::new();
    metadata.insert("epub_reader".into(), "builtin".into());
    metadata.insert("package_path".into(), opf_path);
    if let Some(value) = &author {
        metadata.insert("author".into(), value.clone());
    }
    if let Some(value) = &language {
        metadata.insert("language".into(), value.clone());
    }
    merge_package_metadata(&mut metadata, &opf);
    Ok(ParsedDocument {
        title,
        author,
        language,
        metadata,
        source: root,
        blocks,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ManifestItem {
    id: String,
    href: String,
}

fn read_zip_entry(archive: &mut ZipArchive<File>, name: &str) -> Result<String, DocumentError> {
    let mut entry = archive.by_name(name).map_err(DocumentError::Zip)?;
    let mut content = String::new();
    entry.read_to_string(&mut content)?;
    Ok(content)
}

fn extract_rootfile_path(xml: &str) -> Option<String> {
    find_attribute_on_tag(xml, "rootfile", "full-path")
}

fn extract_metadata_title(xml: &str) -> Option<String> {
    extract_element_text(xml, "dc:title").or_else(|| extract_element_text(xml, "title"))
}

const MAX_IMPORTED_METADATA_CHARS: usize = 16_384;
const MAX_IMPORTED_SUBJECTS: usize = 256;
const AO3_DOMAINS: [&str; 9] = [
    "archiveofourown.org",
    "archiveofourown.com",
    "archiveofourown.net",
    "www.archiveofourown.org",
    "www.archiveofourown.com",
    "www.archiveofourown.net",
    "download.archiveofourown.org",
    "ao3.org",
    "www.ao3.org",
];

fn read_epub_package_xml(path: &Path) -> Result<String, DocumentError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(DocumentError::Zip)?;
    let container_xml = read_zip_entry(&mut archive, "META-INF/container.xml")?;
    let opf_path = extract_rootfile_path(&container_xml).ok_or_else(|| {
        DocumentError::InvalidStructure("EPUB container has no rootfile".to_string())
    })?;
    read_zip_entry(&mut archive, &opf_path)
}

/// Complete source package credit for publication only. The historical import
/// title, manuscript IDs, chapter addresses and translation plans do not change.
pub fn publication_credit(path: &Path) -> (Option<String>, Option<String>) {
    #[cfg(feature = "bookforge-epub")]
    {
        let read = || -> Option<(Option<String>, Option<String>)> {
            fn bounded_entry(
                archive: &mut ZipArchive<File>,
                name: &str,
                limit: u64,
            ) -> Option<String> {
                let entry = archive.by_name(name).ok()?;
                if entry.size() > limit {
                    return None;
                }
                let mut text = String::new();
                entry.take(limit + 1).read_to_string(&mut text).ok()?;
                (text.len() as u64 <= limit).then_some(text)
            }
            let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
            let container = bounded_entry(&mut archive, "META-INF/container.xml", 256 * 1024)?;
            let package_path = extract_rootfile_path(&container)?;
            let package = bounded_entry(&mut archive, &package_path, 4 * 1024 * 1024)?;
            parse_publication_credit(&package)
        };
        read().unwrap_or_default()
    }

    #[cfg(not(feature = "bookforge-epub"))]
    {
        // The built-in reader already uses the package credit for its title
        // and author. Publication can use those parser values as before.
        let _ = path;
        (None, None)
    }
}

#[cfg(feature = "bookforge-epub")]
fn parse_publication_credit(xml: &str) -> Option<(Option<String>, Option<String>)> {
    use quick_xml::events::Event;
    use quick_xml::name::{Namespace, ResolveResult};
    use quick_xml::NsReader;

    const OPF: &[u8] = b"http://www.idpf.org/2007/opf";
    const DC: &[u8] = b"http://purl.org/dc/elements/1.1/";
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0usize;
    let mut package = false;
    let mut metadata = false;
    let mut title = None;
    let mut author = None;
    let mut capture: Option<(bool, String)> = None;
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                depth += 1;
                let (ns, name) = reader.resolver().resolve_element(e.name());
                let opf = matches!(ns, ResolveResult::Bound(Namespace(OPF)));
                let dc = matches!(ns, ResolveResult::Bound(Namespace(DC)));
                match depth {
                    1 => package = opf && name.as_ref() == b"package",
                    2 => metadata = package && opf && name.as_ref() == b"metadata",
                    3 if metadata && dc => match name.as_ref() {
                        b"title" if title.is_none() => capture = Some((true, String::new())),
                        b"creator" if author.is_none() => capture = Some((false, String::new())),
                        _ => {}
                    },
                    _ => capture = None,
                }
            }
            Event::Empty(_) if depth >= 3 => capture = None,
            Event::Text(text) if capture.is_some() => {
                capture.as_mut()?.1.push_str(&text.xml10_content().ok()?);
            }
            Event::CData(text) if capture.is_some() => {
                capture.as_mut()?.1.push_str(&text.xml10_content().ok()?);
            }
            Event::GeneralRef(reference) if capture.is_some() => {
                let entity = format!("&{};", reference.decode().ok()?);
                capture
                    .as_mut()?
                    .1
                    .push_str(&quick_xml::escape::unescape(&entity).ok()?);
            }
            Event::End(_) => {
                if depth == 3 {
                    if let Some((is_title, value)) = capture.take() {
                        let value = value.trim();
                        if !value.is_empty()
                            && value.chars().count() <= MAX_IMPORTED_METADATA_CHARS
                            && value.chars().all(|c| {
                                matches!(
                                    c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}'
                                        | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}'
                                )
                            })
                        {
                            if is_title {
                                title = Some(value.to_owned());
                            } else {
                                author = Some(value.to_owned());
                            }
                        }
                    }
                }
                if depth == 2 && metadata {
                    return Some((title, author));
                }
                depth = depth.checked_sub(1)?;
            }
            Event::DocType(_) | Event::Eof => return None,
            _ => {}
        }
        if capture
            .as_ref()
            .is_some_and(|(_, text)| text.len() > MAX_IMPORTED_METADATA_CHARS * 4)
        {
            capture = None;
        }
    }
}

fn merge_package_metadata(metadata: &mut std::collections::BTreeMap<String, String>, xml: &str) {
    for (key, names) in [
        ("epub_identifier", &["dc:identifier", "identifier"][..]),
        ("epub_publisher", &["dc:publisher", "publisher"][..]),
        ("epub_source", &["dc:source", "source"][..]),
        ("epub_description", &["dc:description", "description"][..]),
        ("epub_rights", &["dc:rights", "rights"][..]),
        ("epub_date", &["dc:date", "date"][..]),
    ] {
        if let Some(value) = first_metadata_text(xml, names) {
            metadata.entry(key.to_string()).or_insert(value);
        }
    }

    let mut subjects = metadata_texts(xml, &["dc:subject", "subject"]);
    subjects.dedup();
    let bounded_subjects = subjects
        .into_iter()
        .take(MAX_IMPORTED_SUBJECTS)
        .collect::<Vec<_>>()
        .join(" | ")
        .chars()
        .take(MAX_IMPORTED_METADATA_CHARS)
        .collect::<String>();
    if !bounded_subjects.is_empty() {
        metadata
            .entry("epub_subjects".to_string())
            .or_insert(bounded_subjects);
    }

    if let Some(work_id) = extract_ao3_work_id_from_metadata(xml) {
        metadata.insert("source_site".to_string(), "archiveofourown.org".to_string());
        metadata.insert(
            "source_url".to_string(),
            format!("https://archiveofourown.org/works/{work_id}"),
        );
        metadata.insert("ao3_work_id".to_string(), work_id);
    }
}

fn first_metadata_text(xml: &str, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| collect_element_texts(xml, name).into_iter().next())
}

fn metadata_texts(xml: &str, names: &[&str]) -> Vec<String> {
    let mut values = Vec::new();
    for name in names {
        for value in collect_element_texts(xml, name) {
            if !values.contains(&value) {
                values.push(value);
            }
        }
    }
    values
}

fn collect_element_texts(xml: &str, name: &str) -> Vec<String> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut values = Vec::new();
    let mut cursor = 0usize;

    while let Some(relative_start) = xml[cursor..].find(&open) {
        let start = cursor + relative_start;
        let Some(relative_body_start) = xml[start..].find('>') else {
            break;
        };
        let body_start = start + relative_body_start + 1;
        let Some(relative_body_end) = xml[body_start..].find(&close) else {
            break;
        };
        let body_end = body_start + relative_body_end;
        let normalized = collapse_whitespace(&decode_entities(xml[body_start..body_end].trim()));
        let bounded = normalized
            .chars()
            .take(MAX_IMPORTED_METADATA_CHARS)
            .collect::<String>();
        if !bounded.is_empty() {
            values.push(bounded);
        }
        cursor = body_end + close.len();
    }

    values
}

fn extract_ao3_work_id_from_metadata(xml: &str) -> Option<String> {
    metadata_texts(xml, &["dc:identifier", "identifier", "dc:source", "source"])
        .into_iter()
        .find_map(|value| extract_ao3_work_id(&value))
}

fn extract_ao3_work_id(input: &str) -> Option<String> {
    let lower = input.to_ascii_lowercase();
    for domain in AO3_DOMAINS {
        let marker = format!("{domain}/works/");
        let mut search_from = 0usize;
        while let Some(relative_position) = lower[search_from..].find(&marker) {
            let position = search_from + relative_position;
            let prefix = &lower[..position];
            let valid_host_boundary =
                position == 0 || prefix.ends_with("://") || prefix.ends_with("//");
            let start = position + marker.len();
            search_from = start;

            if !valid_host_boundary {
                continue;
            }

            let digits = lower[start..]
                .chars()
                .take_while(|value| value.is_ascii_digit())
                .collect::<String>();
            if digits.is_empty() {
                continue;
            }
            let normalized = digits.trim_start_matches('0');
            return Some(if normalized.is_empty() {
                "0".to_string()
            } else {
                normalized.to_string()
            });
        }
    }
    None
}

fn extract_manifest_items(xml: &str) -> Vec<ManifestItem> {
    collect_start_tags(xml, "item")
        .into_iter()
        .filter_map(|tag| {
            let id = extract_attribute(tag, "id")?;
            let href = extract_attribute(tag, "href")?;
            Some(ManifestItem { id, href })
        })
        .collect()
}

fn extract_spine_ids(xml: &str) -> Vec<String> {
    collect_start_tags(xml, "itemref")
        .into_iter()
        .filter_map(|tag| extract_attribute(tag, "idref"))
        .collect()
}

fn find_attribute_on_tag(xml: &str, tag_name: &str, attribute: &str) -> Option<String> {
    collect_start_tags(xml, tag_name)
        .into_iter()
        .find_map(|tag| extract_attribute(tag, attribute))
}

fn collect_start_tags<'a>(xml: &'a str, tag_name: &str) -> Vec<&'a str> {
    let mut tags = Vec::new();
    let mut cursor = 0;
    while let Some(relative_start) = xml[cursor..].find('<') {
        let start = cursor + relative_start;
        let Some(relative_end) = xml[start..].find('>') else {
            break;
        };
        let end = start + relative_end;
        let tag = &xml[start + 1..end];
        let normalized = tag.trim_start();
        let local = normalized
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if local == tag_name || local.rsplit(':').next() == Some(tag_name) {
            tags.push(tag);
        }
        cursor = end + 1;
    }
    tags
}

fn extract_attribute(tag: &str, name: &str) -> Option<String> {
    let pattern = format!("{name}=");
    let start = tag.find(&pattern)? + pattern.len();
    let quote = tag.as_bytes().get(start).copied()? as char;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let value_start = start + 1;
    let value_end = tag[value_start..].find(quote)? + value_start;
    Some(decode_entities(&tag[value_start..value_end]))
}

fn extract_element_text(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let start = xml.find(&open)?;
    let body_start = xml[start..].find('>')? + start + 1;
    let close = format!("</{name}>");
    let body_end = xml[body_start..].find(&close)? + body_start;
    Some(decode_entities(xml[body_start..body_end].trim()))
}

fn normalize_archive_path(base: &Path, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let mut parts: Vec<String> = Vec::new();
    for component in base.join(href).components() {
        match component {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(part) => {
                parts.push(part.to_string_lossy().into_owned());
            }
            _ => {}
        }
    }
    parts.join("/")
}

pub(crate) fn extract_html_text(html: &str) -> String {
    let mut output = String::new();
    let mut in_tag = false;
    let mut tag = String::new();
    let mut text = String::new();

    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                let normalized = tag.trim().trim_start_matches('/').to_ascii_lowercase();
                let name = normalized
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('/');
                if matches!(
                    name,
                    "p" | "div" | "br" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li"
                ) {
                    flush_text(&mut output, &mut text);
                    if !output.ends_with('\n') {
                        output.push('\n');
                    }
                }
                tag.clear();
                in_tag = false;
            } else {
                tag.push(ch);
            }
        } else if ch == '<' {
            flush_text(&mut output, &mut text);
            in_tag = true;
        } else {
            text.push(ch);
        }
    }
    flush_text(&mut output, &mut text);

    let mut cleaned = String::new();
    let mut previous_blank = false;
    for line in output.lines() {
        let line = collapse_whitespace(&decode_entities(line))
            .trim()
            .to_string();
        if line.is_empty() {
            if !previous_blank && !cleaned.is_empty() {
                cleaned.push('\n');
                previous_blank = true;
            }
        } else {
            if !cleaned.is_empty() {
                cleaned.push('\n');
            }
            cleaned.push_str(&line);
            previous_blank = false;
        }
    }
    cleaned.trim().to_string()
}

fn flush_text(output: &mut String, text: &mut String) {
    if !text.is_empty() {
        output.push_str(text);
        text.clear();
    }
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(input: &str) -> String {
    input
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn file_stem_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("Untitled")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "bookforge-epub")]
    #[test]
    fn publication_credit_reassembles_xml_text_without_using_unrelated_namespaces() {
        let xml = r#"<package xmlns="http://www.idpf.org/2007/opf"
          xmlns:p="http://purl.org/dc/elements/1.1/" xmlns:other="urn:other">
          <metadata><other:title>Wrong</other:title><p:title> </p:title>
          <p:title>رمان &amp; <![CDATA[<فصل>]]> &#x6F2;</p:title>
          <p:creator> شیرین &amp; همکاران </p:creator>
          <p:creator>Secondary author</p:creator></metadata></package>"#;
        assert_eq!(
            parse_publication_credit(xml),
            Some((
                Some("رمان & <فصل> ۲".into()),
                Some("شیرین & همکاران".into())
            ))
        );
        assert!(parse_publication_credit("<!DOCTYPE package><package />").is_none());
    }

    #[test]
    fn extracts_rootfile_path() {
        let xml = r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
        assert_eq!(
            extract_rootfile_path(xml).as_deref(),
            Some("OEBPS/content.opf")
        );
    }

    #[test]
    fn preserves_local_ao3_epub_provenance_without_network_access() {
        let xml = r#"
            <package xmlns:dc="http://purl.org/dc/elements/1.1/">
              <metadata>
                <dc:identifier>https://archiveofourown.org/works/0012345</dc:identifier>
                <dc:publisher>Archive of Our Own</dc:publisher>
                <dc:description>A  summary &amp; note.</dc:description>
                <dc:subject>Fandom A</dc:subject>
                <dc:subject>Relationship A/B</dc:subject>
              </metadata>
            </package>
        "#;
        let mut metadata = std::collections::BTreeMap::new();

        merge_package_metadata(&mut metadata, xml);

        assert_eq!(
            metadata.get("ao3_work_id").map(String::as_str),
            Some("12345")
        );
        assert_eq!(
            metadata.get("source_url").map(String::as_str),
            Some("https://archiveofourown.org/works/12345")
        );
        assert_eq!(
            metadata.get("source_site").map(String::as_str),
            Some("archiveofourown.org")
        );
        assert_eq!(
            metadata.get("epub_description").map(String::as_str),
            Some("A summary & note.")
        );
        assert_eq!(
            metadata.get("epub_subjects").map(String::as_str),
            Some("Fandom A | Relationship A/B")
        );
    }

    #[test]
    fn ao3_provenance_normalizes_known_download_aliases_only() {
        assert_eq!(
            extract_ao3_work_id("https://download.archiveofourown.org/works/987654/file.epub")
                .as_deref(),
            Some("987654")
        );
        assert_eq!(
            extract_ao3_work_id("https://ao3.org/works/42/chapters/99").as_deref(),
            Some("42")
        );
        assert_eq!(
            extract_ao3_work_id("https://www.archiveofourown.org/works/77").as_deref(),
            Some("77")
        );
        assert_eq!(
            extract_ao3_work_id("https://evilarchiveofourown.org/works/42"),
            None
        );
        assert_eq!(extract_ao3_work_id("https://example.com/works/42"), None);
    }

    #[test]
    fn ao3_provenance_uses_identity_fields_and_bounds_subject_metadata() {
        let description_only = r#"
            <package xmlns:dc="http://purl.org/dc/elements/1.1/">
              <metadata>
                <dc:description>Inspired by https://archiveofourown.org/works/42</dc:description>
              </metadata>
            </package>
        "#;
        let mut metadata = std::collections::BTreeMap::new();

        merge_package_metadata(&mut metadata, description_only);

        assert!(!metadata.contains_key("source_url"));
        assert!(!metadata.contains_key("ao3_work_id"));

        let subjects = (0..(MAX_IMPORTED_SUBJECTS + 10))
            .map(|index| format!("<dc:subject>subject-{index:03}</dc:subject>"))
            .collect::<String>();
        let xml = format!(
            r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata>
                <dc:source>https://archiveofourown.org/works/42</dc:source>
                {subjects}
            </metadata></package>"#
        );
        merge_package_metadata(&mut metadata, &xml);

        assert_eq!(
            metadata.get("source_url").map(String::as_str),
            Some("https://archiveofourown.org/works/42")
        );
        let imported_subjects = metadata
            .get("epub_subjects")
            .expect("bounded subjects should be imported");
        assert!(imported_subjects.chars().count() <= MAX_IMPORTED_METADATA_CHARS);
        assert_eq!(
            imported_subjects.split(" | ").count(),
            MAX_IMPORTED_SUBJECTS
        );
        assert!(!imported_subjects.contains("subject-256"));
    }

    #[test]
    fn extracts_manifest_and_spine() {
        let xml = r#"<package><manifest><item id="c1" href="chapter1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/></spine></package>"#;
        assert_eq!(
            extract_manifest_items(xml),
            vec![ManifestItem {
                id: "c1".into(),
                href: "chapter1.xhtml".into(),
            }]
        );
        assert_eq!(extract_spine_ids(xml), vec!["c1"]);
    }

    #[test]
    fn extracts_html_as_readable_text() {
        let html = r#"<html><body><h1>Chapter 1</h1><p>Hello <em>world</em> &amp; friends.</p><p>Second paragraph.</p></body></html>"#;
        assert_eq!(
            extract_html_text(html),
            "Chapter 1\nHello world & friends.\nSecond paragraph."
        );
    }

    #[test]
    fn normalizes_relative_archive_paths() {
        assert_eq!(
            normalize_archive_path(Path::new("OEBPS/text"), "../chapter1.xhtml"),
            "OEBPS/chapter1.xhtml"
        );
    }

    #[cfg(feature = "bookforge-epub")]
    #[test]
    fn bookforge_page_furniture_and_code_are_not_translation_units() {
        assert_eq!(
            map_bookforge_block_kind(&BookForgeBlockKind::PageFurniture),
            None
        );
        assert_eq!(map_bookforge_block_kind(&BookForgeBlockKind::Code), None);
        assert_eq!(
            map_bookforge_block_kind(&BookForgeBlockKind::Footnote),
            Some(BlockKind::Paragraph)
        );
    }
}
