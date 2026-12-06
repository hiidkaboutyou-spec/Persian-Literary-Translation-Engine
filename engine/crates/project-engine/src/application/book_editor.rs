//! Offline browser editing transport. The project remains the only manuscript authority.

use super::error::ApplicationError;
use super::models::{content_fingerprint, ProjectFile, TranslatedChapter, TranslatedParagraph};
use super::project::ProjectLayout;
use super::translation;
use crate::artifact_integrity::{is_sha256_hex, sha256_hex};
use document_engine::{Chapter, DocumentFormat, Manuscript};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const VERSION: u32 = 1;
const MAX_PARAGRAPH_BYTES: usize = 256 * 1024;

#[derive(Debug, Serialize)]
pub struct BookEditorChapter {
    pub version: u32,
    pub project_id: String,
    pub project_name: String,
    pub chapter_index: usize,
    pub title: String,
    pub paragraphs: Vec<BookEditorParagraph>,
}

#[derive(Debug, Serialize)]
pub struct BookEditorParagraph {
    pub paragraph_id: String,
    pub source: String,
    pub translated: String,
    pub basis: String,
    pub publication_split: bool,
    pub can_change_publication_split: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineBookEdit {
    pub version: u32,
    pub project_id: String,
    pub chapter_index: usize,
    pub paragraph_id: String,
    pub basis: String,
    pub new_text: String,
}

/// The chapter artifact is authoritative. A failed derived-text refresh
/// is reported separately after the revisions have committed.
#[derive(Debug)]
pub struct OfflineBookEditCommit {
    pub revisions: Vec<super::models::TranslationRevision>,
    pub plain_text_refreshed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineBookEditBundle {
    pub version: u32,
    pub project_id: String,
    pub chapter_index: usize,
    pub edits: Vec<OfflineParagraphEdit>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineParagraphEdit {
    pub paragraph_id: String,
    pub basis: String,
    pub new_text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OfflineLayoutEditBundle {
    pub version: u32,
    pub project_id: String,
    pub chapter_index: usize,
    pub edits: Vec<OfflineLayoutEdit>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OfflineLayoutEdit {
    pub paragraph_id: String,
    pub basis: String,
    pub new_text: String,
    pub publication_split: Option<bool>,
}

pub(super) struct BookEditDraft<'a> {
    pub paragraph_id: &'a str,
    pub basis: &'a str,
    pub new_text: &'a str,
    pub publication_split: Option<bool>,
}

impl<'a> From<&'a OfflineParagraphEdit> for BookEditDraft<'a> {
    fn from(edit: &'a OfflineParagraphEdit) -> Self {
        Self {
            paragraph_id: &edit.paragraph_id,
            basis: &edit.basis,
            new_text: &edit.new_text,
            publication_split: None,
        }
    }
}

impl OfflineLayoutEditBundle {
    pub(super) fn validated_edits(&self) -> Result<Vec<BookEditDraft<'_>>, ApplicationError> {
        validate_header(self.version, 3, &self.project_id)?;
        if !self
            .edits
            .iter()
            .any(|edit| edit.publication_split.is_some())
        {
            return Err(ApplicationError::InvalidProject(
                "a layout packet must include at least one explicit paragraph split change".into(),
            ));
        }
        let drafts = self
            .edits
            .iter()
            .map(|edit| BookEditDraft {
                paragraph_id: &edit.paragraph_id,
                basis: &edit.basis,
                new_text: &edit.new_text,
                publication_split: edit.publication_split,
            })
            .collect::<Vec<_>>();
        validate_bundle(&drafts)?;
        Ok(drafts)
    }
}

impl OfflineBookEdit {
    pub(super) fn validate(&self) -> Result<(), ApplicationError> {
        validate_header(self.version, VERSION, &self.project_id)?;
        validate_entry(&self.paragraph_id, &self.basis, &self.new_text)
    }
}

impl OfflineBookEditBundle {
    pub(super) fn validated_edits(&self) -> Result<Vec<BookEditDraft<'_>>, ApplicationError> {
        validate_header(self.version, 2, &self.project_id)?;
        let drafts = self
            .edits
            .iter()
            .map(BookEditDraft::from)
            .collect::<Vec<_>>();
        validate_bundle(&drafts)?;
        Ok(drafts)
    }
}

fn validate_bundle(drafts: &[BookEditDraft<'_>]) -> Result<(), ApplicationError> {
    const MAX_BUNDLE_BYTES: usize = 2 * 1024 * 1024;
    const MAX_EDITS: usize = 64;
    if drafts.is_empty() || drafts.len() > MAX_EDITS {
        return Err(ApplicationError::InvalidProject(
            "a chapter packet must contain between 1 and 64 paragraph edits".into(),
        ));
    }
    let mut ids = BTreeSet::new();
    let mut total = 0usize;
    for edit in drafts {
        validate_entry(edit.paragraph_id, edit.basis, edit.new_text)?;
        if !ids.insert(edit.paragraph_id) {
            return Err(ApplicationError::InvalidProject(
                "a chapter packet cannot edit the same paragraph twice".into(),
            ));
        }
        total += edit.new_text.len();
        if total > MAX_BUNDLE_BYTES {
            return Err(ApplicationError::InvalidProject(
                "a chapter packet is limited to 2 MiB of text".into(),
            ));
        }
    }
    Ok(())
}

fn validate_header(version: u32, expected: u32, project_id: &str) -> Result<(), ApplicationError> {
    if version != expected || project_id.is_empty() || project_id.len() > 256 {
        return Err(ApplicationError::InvalidProject(
            "invalid or unsupported offline edit packet".into(),
        ));
    }
    Ok(())
}

fn validate_entry(paragraph_id: &str, basis: &str, new_text: &str) -> Result<(), ApplicationError> {
    if paragraph_id.is_empty() || paragraph_id.len() > 256 || !is_sha256_hex(basis) {
        return Err(ApplicationError::InvalidProject(
            "invalid paragraph identity or baseline in offline edit".into(),
        ));
    }
    if !valid_publication_text(new_text) {
        return Err(ApplicationError::InvalidProject(
            "offline edit must be nonempty publication text of at most 256 KiB".into(),
        ));
    }
    Ok(())
}

pub(super) fn valid_publication_text(text: &str) -> bool {
    // Keep new revisions valid in XML-based publication formats.
    text.len() <= MAX_PARAGRAPH_BYTES
        && !text.trim().is_empty()
        && text.chars().all(|c| {
            matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
        })
}

pub(super) fn read_chapter(
    layout: &ProjectLayout,
    manifest: &ProjectFile,
    chapter_index: usize,
) -> Result<(Manuscript, TranslatedChapter), ApplicationError> {
    // Match the exact persisted source/plan eligibility used by preview and export.
    let manuscript = translation::load_publication_manuscript(layout, manifest)?;
    let chapter = translation::get_translated_chapter(layout, chapter_index)?;
    let mut ids = std::collections::BTreeSet::new();
    if chapter.chapter_index != chapter_index
        || !chapter.paragraphs.iter().all(|paragraph| {
            !paragraph.paragraph_id.is_empty() && ids.insert(&paragraph.paragraph_id)
        })
    {
        return Err(ApplicationError::InvalidProject(
            "saved chapter identities do not match the offline editor target".into(),
        ));
    }
    if manuscript.chapters.get(chapter_index).is_none() {
        return Err(ApplicationError::EditConflict);
    }
    Ok((manuscript, chapter))
}

// Browser layout editing deliberately admits only plain, exactly mapped
// prose. A Word note, its citation, captions and styled block quotes have
// their own identities and must not silently become two ordinary blocks.
pub(super) fn split_eligible<'a>(
    source: &'a Chapter,
    translated: &TranslatedChapter,
) -> BTreeSet<&'a str> {
    if !matches!(
        source.source.format,
        DocumentFormat::Txt | DocumentFormat::Markdown | DocumentFormat::Docx
    ) || source.id != translated.chapter_id
        || content_fingerprint(source.content.as_bytes()) != translated.source_fingerprint
    {
        return BTreeSet::new();
    }
    let source_units = source
        .scenes
        .iter()
        .flat_map(|scene| &scene.paragraphs)
        .collect::<Vec<_>>();
    let source_ids = source_units
        .iter()
        .map(|p| p.id.as_str())
        .collect::<BTreeSet<_>>();
    let saved_ids = translated
        .paragraphs
        .iter()
        .map(|p| p.paragraph_id.as_str())
        .collect::<BTreeSet<_>>();
    if source_ids != saved_ids || source_ids.len() != source_units.len() {
        return BTreeSet::new();
    }
    source_units
        .into_iter()
        .filter(|p| {
            let loc = &p.source;
            loc.heading_level.is_none()
                && !loc.publication_quote
                && !loc.docx_figure_caption
                && !loc.docx_footnote
                && !loc.docx_endnote
                && loc.docx_local_note_anchors.is_empty()
                && loc.docx_native_footnote_marks.is_empty()
                && loc.docx_native_endnote_marks.is_empty()
        })
        .map(|p| p.id.as_str())
        .collect()
}

pub(super) fn snapshot(
    manifest: &ProjectFile,
    source: &Chapter,
    chapter: TranslatedChapter,
) -> Result<BookEditorChapter, ApplicationError> {
    let eligible = split_eligible(source, &chapter);
    let paragraphs = chapter
        .paragraphs
        .iter()
        .map(|paragraph| {
            Ok(BookEditorParagraph {
                paragraph_id: paragraph.paragraph_id.clone(),
                source: paragraph.source.clone(),
                translated: paragraph.translated.clone(),
                basis: basis(manifest, &chapter, paragraph)?,
                publication_split: paragraph.publication_split,
                can_change_publication_split: eligible.contains(paragraph.paragraph_id.as_str()),
            })
        })
        .collect::<Result<_, ApplicationError>>()?;
    Ok(BookEditorChapter {
        version: VERSION,
        project_id: manifest.project_id.clone(),
        project_name: manifest.name.clone(),
        chapter_index: chapter.chapter_index,
        title: chapter.translated_title.unwrap_or(chapter.title),
        paragraphs,
    })
}

/// A compare-and-save guard, not a signature or a way to authenticate a patch.
/// Domain separation and structured encoding keep field boundaries unambiguous.
pub(super) fn basis(
    manifest: &ProjectFile,
    chapter: &TranslatedChapter,
    paragraph: &TranslatedParagraph,
) -> Result<String, ApplicationError> {
    let state = (
        "offline-book-edit/v1",
        &manifest.project_id,
        manifest.source.as_ref().map(|record| &record.fingerprint),
        chapter.chapter_index,
        &chapter.chapter_id,
        &chapter.source_fingerprint,
        &chapter.context_fingerprint,
        &chapter.translation_plan_fingerprint,
        paragraph,
    );
    let bytes = serde_json::to_vec(&state)
        .map_err(|_| ApplicationError::Internal("could not encode editor baseline".into()))?;
    Ok(sha256_hex(&bytes))
}
