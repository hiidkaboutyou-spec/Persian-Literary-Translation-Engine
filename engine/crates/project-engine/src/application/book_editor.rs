//! Offline browser editing transport. The project remains the only manuscript authority.

use super::error::ApplicationError;
use super::models::{ProjectFile, TranslatedChapter, TranslatedParagraph};
use super::project::ProjectLayout;
use super::translation;
use crate::artifact_integrity::{is_sha256_hex, sha256_hex};
use serde::{Deserialize, Serialize};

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

/// A private live-editor view built from one verified chapter read.
#[derive(Debug, Serialize)]
pub struct BookEditorLiveChapter {
    #[serde(flatten)]
    pub chapter: BookEditorChapter,
    pub title_basis: BookEditorTitleBasis,
}

#[derive(Debug, Serialize)]
pub struct BookEditorTitleBasis {
    pub chapter_id: String,
    pub source_fingerprint: String,
    pub context_fingerprint: String,
    pub translation_plan_fingerprint: String,
    pub expected_revision_count: usize,
}

#[derive(Debug, Serialize)]
pub struct BookEditorParagraph {
    pub paragraph_id: String,
    pub source: String,
    pub translated: String,
    pub basis: String,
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

impl OfflineBookEdit {
    pub(super) fn validate(&self) -> Result<(), ApplicationError> {
        validate_header(self.version, VERSION, &self.project_id)?;
        validate_entry(&self.paragraph_id, &self.basis, &self.new_text)
    }
}

impl OfflineBookEditBundle {
    pub(super) fn validate(&self) -> Result<(), ApplicationError> {
        const MAX_BUNDLE_BYTES: usize = 2 * 1024 * 1024;
        const MAX_EDITS: usize = 64;
        validate_header(self.version, 2, &self.project_id)?;
        if self.edits.is_empty() || self.edits.len() > MAX_EDITS {
            return Err(ApplicationError::InvalidProject(
                "a chapter packet must contain between 1 and 64 paragraph edits".into(),
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut total = 0usize;
        for edit in &self.edits {
            validate_entry(&edit.paragraph_id, &edit.basis, &edit.new_text)?;
            if !ids.insert(&edit.paragraph_id) {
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
) -> Result<TranslatedChapter, ApplicationError> {
    // Match the exact persisted source/plan eligibility used by preview and export.
    translation::load_publication_manuscript(layout, manifest)?;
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
    Ok(chapter)
}

pub(super) fn snapshot(
    manifest: &ProjectFile,
    chapter: TranslatedChapter,
) -> Result<BookEditorChapter, ApplicationError> {
    let paragraphs = chapter
        .paragraphs
        .iter()
        .map(|paragraph| {
            Ok(BookEditorParagraph {
                paragraph_id: paragraph.paragraph_id.clone(),
                source: paragraph.source.clone(),
                translated: paragraph.translated.clone(),
                basis: basis(manifest, &chapter, paragraph)?,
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

pub(super) fn live_snapshot(
    manifest: &ProjectFile,
    chapter: TranslatedChapter,
) -> Result<BookEditorLiveChapter, ApplicationError> {
    let title_basis = BookEditorTitleBasis {
        chapter_id: chapter.chapter_id.clone(),
        source_fingerprint: chapter.source_fingerprint.clone(),
        context_fingerprint: chapter.context_fingerprint.clone(),
        translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
        expected_revision_count: chapter.title_revisions.len(),
    };
    Ok(BookEditorLiveChapter {
        chapter: snapshot(manifest, chapter)?,
        title_basis,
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
