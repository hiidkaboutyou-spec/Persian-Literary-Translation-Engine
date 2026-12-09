//! Translation lifecycle through the application boundary.
//!
//! One application call orchestrates: source ingestion, canon/context
//! loading, provider execution through `translation-core`, the deterministic
//! quality gate, per-chapter artifacts + checkpoints, durable progress, and
//! safe pause/resume. The future desktop app never assembles these steps
//! itself.

use super::analysis::{load_deterministic_artifact, load_manuscript};
use super::error::ApplicationError;
use super::models::{
    content_fingerprint, content_fingerprint_reader, ChapterTitleRevision, ProjectEvent,
    ProjectEventSink, TranslatedChapter, TranslatedParagraph, TranslationProgress,
    TranslationRevision, TranslationState,
};
use super::project::{emit_and_history, ProjectLayout};
use super::review::load_canon;
use chrono::Utc;
use document_engine::{
    Chapter as ManuscriptChapter, DocumentFormat, InlineSpan, SourceLocation, StrongSpan,
};
use human_review_workflow::ReviewKind;
use literary_intelligence_engine::{
    build_chapter_context_packet_with_semantic, ChapterContextPacketInput, NeighborContext,
};
use memory_engine::{ContextPacketConfig, SemanticSidecar, TranslationMemory};
use quality_engine::{evaluate_translation, TerminologyRule};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use translation_core::{
    EchoProvider, OpenAIProvider, PipelineInput, TranslationPipeline, TranslationProvider,
    TranslationStyleProfile,
};

pub const TRANSLATION_PROGRESS_SCHEMA_VERSION: u32 = 1;
pub const CHAPTER_ARTIFACT_SCHEMA_VERSION: u32 = 1;
pub const TRANSLATION_PLAN_FINGERPRINT_VERSION: u32 = 1;
const PAUSE_FLAG: &str = "pause-requested";
const CANCEL_FLAG: &str = "cancel-requested";

/// Application-facing translation configuration (bounded knobs only).
#[derive(Debug, Clone)]
pub struct TranslationConfig {
    /// `auto` (openai when OPENAI_API_KEY is set, else echo), `echo`, `openai`.
    pub provider: String,
    pub model: Option<String>,
    pub target_language: String,
    /// Optional style contract. `literary` preserves the pre-Phase-20 behavior.
    pub style_profile: String,
    /// Required opt-in acknowledgement before the adult-intimacy fidelity
    /// profile may be used. This profile is never inferred automatically.
    pub adult_content_confirmed: bool,
    /// Optional bound: translate at most this many chapters this run (used by
    /// the CLI/UI to chunk work; resume continues from checkpoints).
    pub max_chapters: Option<usize>,
}

impl Default for TranslationConfig {
    fn default() -> Self {
        Self {
            provider: "auto".to_string(),
            model: None,
            target_language: "fa".to_string(),
            style_profile: "literary".to_string(),
            adult_content_confirmed: false,
            max_chapters: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Progress persistence
// ---------------------------------------------------------------------------

fn load_progress(layout: &ProjectLayout) -> Result<Option<TranslationProgress>, ApplicationError> {
    if !layout.progress_file.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&layout.progress_file).map_err(|error| {
        ApplicationError::PersistenceFailure(format!(
            "failed to read progress {}: {error}",
            layout.progress_file.display()
        ))
    })?;
    serde_json::from_slice(&bytes).map(Some).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("invalid progress file: {error}"))
    })
}

fn save_progress(
    layout: &ProjectLayout,
    progress: &TranslationProgress,
) -> Result<(), ApplicationError> {
    super::project::atomic_write_json(&layout.progress_file, progress)
}

fn chapter_stem(title: &str, index: usize) -> String {
    let mut stem: String = title
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    stem = stem.trim_matches('_').to_string();
    if stem.is_empty() {
        stem = format!("chapter-{}", index + 1);
    }
    format!("{:03}-{}", index + 1, stem)
}

// ---------------------------------------------------------------------------
// Provider resolution (translation)
// ---------------------------------------------------------------------------

fn resolved_openai_model(configured: Option<&str>, env_model: Option<&str>) -> String {
    configured
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .or_else(|| env_model.map(str::trim).filter(|model| !model.is_empty()))
        .unwrap_or("gpt-5.6")
        .to_string()
}

fn configured_openai_provider(
    config: &TranslationConfig,
) -> Result<Box<dyn TranslationProvider>, ApplicationError> {
    let api_key = std::env::var("OPENAI_API_KEY").map_err(|_| {
        ApplicationError::ProviderNotConfigured("OPENAI_API_KEY is not configured".to_string())
    })?;
    let env_model = std::env::var("OPENAI_MODEL").ok();
    let model = resolved_openai_model(config.model.as_deref(), env_model.as_deref());
    OpenAIProvider::new(api_key, model)
        .map(|provider| Box::new(provider) as Box<dyn TranslationProvider>)
        .map_err(|error| ApplicationError::ProviderAuthenticationFailed(error.to_string()))
}

fn configured_translation_provider(
    config: &TranslationConfig,
) -> Result<Box<dyn TranslationProvider>, ApplicationError> {
    let has_openai_key = std::env::var_os("OPENAI_API_KEY").is_some();
    match config.provider.as_str() {
        "echo" => Ok(Box::new(EchoProvider)),
        "openai" => configured_openai_provider(config),
        "auto" if has_openai_key => configured_openai_provider(config),
        "auto" => Ok(Box::new(EchoProvider)),
        other => Err(ApplicationError::ProviderNotConfigured(format!(
            "unsupported translation provider '{other}'; expected auto, echo, or openai"
        ))),
    }
}

fn effective_model(config: &TranslationConfig, provider_name: &str) -> Option<String> {
    match provider_name {
        "echo" => None,
        "openai" => {
            let env_model = std::env::var("OPENAI_MODEL").ok();
            Some(resolved_openai_model(
                config.model.as_deref(),
                env_model.as_deref(),
            ))
        }
        _ => config
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(ToString::to_string),
    }
}

fn translation_plan_fingerprint(
    provider_name: &str,
    model: Option<&str>,
    target_language: &str,
    style_profile: &TranslationStyleProfile,
) -> String {
    let material = format!(
        "translation-plan-v{}\0provider={}\0model={}\0target={}\0style={}\0pipeline=default-literary-v1",
        TRANSLATION_PLAN_FINGERPRINT_VERSION,
        provider_name.trim(),
        model.unwrap_or(""),
        target_language.trim(),
        style_profile.id(),
    );
    content_fingerprint(material.as_bytes())
}

// ---------------------------------------------------------------------------
// Context assembly: both CLI and ApplicationService consume the same shared
// Context Packet v2 builder. Semantic retrieval is explicitly opt-in.
// ---------------------------------------------------------------------------

fn configured_semantic_sidecar() -> Option<SemanticSidecar> {
    std::env::var("LITERARY_ENGINE_SEMANTIC_RETRIEVAL_TOOL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(SemanticSidecar::new)
}

fn terminology_rules(
    glossary: &memory_engine::glossary::Glossary,
    source_text: &str,
) -> Vec<TerminologyRule> {
    glossary
        .relevant_to_text(source_text)
        .into_iter()
        .map(|entry| {
            TerminologyRule::new(
                entry.source_term.clone(),
                entry.preferred_translation.clone(),
            )
        })
        .collect()
}

/// Load approved/edited literary findings from the review ledger, scoped to
/// their evidence chapters (same behavior the CLI uses).
fn reviewed_literary_lines(layout: &ProjectLayout, chapter_id: &str) -> Vec<String> {
    if !layout.review_file.exists() {
        return Vec::new();
    }
    let Ok(ledger) = super::review::load_ledger(layout) else {
        return Vec::new();
    };
    ledger
        .items
        .iter()
        .filter(|item| item.kind == ReviewKind::Literary)
        .filter(|item| {
            matches!(
                item.status,
                human_review_workflow::ReviewStatus::Approved
                    | human_review_workflow::ReviewStatus::Edited
            )
        })
        .filter_map(|item| {
            let human_review_workflow::ReviewedValue::Literary(value) =
                item.reviewed_value.as_ref()?
            else {
                return None;
            };
            let evidence_chapters = item
                .latest_proposal
                .evidence()
                .iter()
                .map(|evidence| evidence.chapter_id.as_str())
                .collect::<Vec<_>>();
            if !evidence_chapters.contains(&chapter_id) {
                return None;
            }
            Some(format!(
                "[{}] {} ({}) — {}",
                value.finding_category, value.subject, value.scope_label, value.claim
            ))
        })
        .collect()
}

/// Return the stored translated text when the chapter's checkpoint matches the
/// current source and context fingerprints (same contract as the CLI resume).
fn resumable_chapter(
    layout: &ProjectLayout,
    stem: &str,
    expected_source: &str,
    expected_context: &str,
    expected_plan: &str,
) -> Result<Option<String>, ApplicationError> {
    let txt_path = layout.chapters_dir.join(format!("{stem}.txt"));
    let source_fp_path = layout
        .chapters_dir
        .join(format!("{stem}.source-fingerprint"));
    let context_fp_path = layout
        .chapters_dir
        .join(format!("{stem}.context-fingerprint"));
    let plan_fp_path = layout.chapters_dir.join(format!("{stem}.plan-fingerprint"));
    if !txt_path.is_file()
        || !source_fp_path.is_file()
        || !context_fp_path.is_file()
        || !plan_fp_path.is_file()
    {
        return Ok(None);
    }
    let stored_source = fs::read_to_string(&source_fp_path).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("failed to read checkpoint: {error}"))
    })?;
    let stored_context = fs::read_to_string(&context_fp_path).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("failed to read checkpoint: {error}"))
    })?;
    let stored_plan = fs::read_to_string(&plan_fp_path).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("failed to read checkpoint: {error}"))
    })?;
    if stored_source.trim() != expected_source
        || stored_context.trim() != expected_context
        || stored_plan.trim() != expected_plan
    {
        return Ok(None);
    }
    let translated = fs::read_to_string(&txt_path).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("failed to read chapter text: {error}"))
    })?;
    Ok(Some(translated))
}

fn source_paragraph_count(chapter: &ManuscriptChapter) -> usize {
    chapter
        .scenes
        .iter()
        .map(|scene| scene.paragraphs.len())
        .sum()
}

// ---------------------------------------------------------------------------
// Chapter artifacts
// ---------------------------------------------------------------------------

fn chapter_artifact_path(layout: &ProjectLayout, stem: &str) -> PathBuf {
    layout.chapters_dir.join(format!("{stem}.chapter.json"))
}

fn write_chapter_artifact(
    layout: &ProjectLayout,
    artifact: &TranslatedChapter,
    stem: &str,
) -> Result<(), ApplicationError> {
    // The caller already holds the project's translation/edit lock. Stale
    // must reach disk before the chapter changes, so an interrupted save
    // never leaves an older publication marked as current.
    let mut manifest = super::project::load_manifest(layout)?;
    let previous = if manifest.has_current_publication() {
        let previous = manifest.clone();
        manifest.mark_publications_stale();
        manifest.updated_at = Utc::now();
        super::project::save_manifest(layout, &manifest)?;
        Some(previous)
    } else {
        None
    };
    let written = super::project::atomic_write_json(&chapter_artifact_path(layout, stem), artifact);
    if written.is_err() {
        // A failed staged write/rename cannot have replaced the chapter.
        // If even rollback fails, conservatively keep the export marked old.
        if let Some(previous) = previous {
            let _ = super::project::save_manifest(layout, &previous);
        }
    }
    written
}

fn load_chapter_artifact(
    layout: &ProjectLayout,
    stem: &str,
) -> Result<Option<TranslatedChapter>, ApplicationError> {
    let path = chapter_artifact_path(layout, stem);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&path).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("failed to read {path:?}: {error}"))
    })?;
    serde_json::from_slice(&bytes).map(Some).map_err(|error| {
        ApplicationError::PersistenceFailure(format!("invalid chapter artifact: {error}"))
    })
}

/// Split translated chapter text into paragraph records aligned with source
/// paragraphs where counts match; otherwise fall back to a single record so
/// the artifact stays bounded and honest.
fn align_paragraphs(chapter: &ManuscriptChapter, translated: &str) -> Vec<TranslatedParagraph> {
    let source_paragraphs = chapter
        .scenes
        .iter()
        .flat_map(|scene| scene.paragraphs.iter())
        .map(|paragraph| {
            (
                paragraph.id.clone(),
                paragraph.original_text.clone(),
                paragraph.source.block_id.clone(),
            )
        })
        .collect::<Vec<_>>();
    let translated_parts = translated
        .split("\n\n")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        // Scene-break sentinels are structural separators, not translation
        // paragraphs. Ignoring them here preserves one-to-one block provenance.
        .filter(|part| !matches!(*part, "***" | "---" | "* * *"))
        .map(ToString::to_string)
        .collect::<Vec<_>>();

    if source_paragraphs.len() == translated_parts.len() && !source_paragraphs.is_empty() {
        source_paragraphs
            .iter()
            .zip(translated_parts.iter())
            .map(|((id, source, block_id), translated)| TranslatedParagraph {
                paragraph_id: id.clone(),
                source: source.clone(),
                source_block_id: block_id.clone(),
                translated: translated.clone(),
                publication_split: false,
                origin: "provider".to_string(),
                revisions: Vec::new(),
            })
            .collect()
    } else {
        vec![TranslatedParagraph {
            paragraph_id: format!("chapter-{}", chapter.index + 1),
            source: source_paragraphs
                .iter()
                .map(|(_, text, _)| text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
            source_block_id: None,
            translated: translated.to_string(),
            publication_split: false,
            origin: "provider".to_string(),
            revisions: Vec::new(),
        }]
    }
}

fn recovered_multiline_endnotes(
    chapter: &ManuscriptChapter,
) -> Option<Vec<&document_engine::Paragraph>> {
    if chapter.source.format != DocumentFormat::Docx
        || chapter.source.block_id.as_deref() != Some("word-endnotes-section")
    {
        return None;
    }
    let notes = chapter
        .scenes
        .iter()
        .flat_map(|scene| &scene.paragraphs)
        .collect::<Vec<_>>();
    (notes.iter().any(|note| note.original_text.contains("\n\n"))
        && notes.iter().all(|note| {
            note.source.docx_endnote
                && note.source.resource.as_deref() == Some("word/endnotes.xml")
                && note.source.block_id.is_some()
        }))
    .then_some(notes)
}

fn note_break_signature(text: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut groups = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\n' {
            let at = i;
            while i < b.len() && b[i] == b'\n' {
                i += 1;
            }
            groups.push(i - at);
        } else {
            i += 1;
        }
    }
    groups
}

fn epub_artifact_has_provenance(chapter: &ManuscriptChapter, artifact: &TranslatedChapter) -> bool {
    if chapter.source.format != DocumentFormat::Epub {
        return true;
    }
    if let Some(title_block_id) = chapter.source.block_id.as_deref() {
        if artifact.title_source_block_id.as_deref() != Some(title_block_id)
            || artifact
                .translated_title
                .as_deref()
                .is_none_or(|title| title.trim().is_empty())
        {
            return false;
        }
    }
    let source_paragraphs = chapter
        .scenes
        .iter()
        .flat_map(|scene| scene.paragraphs.iter())
        .collect::<Vec<_>>();
    if source_paragraphs.len() != artifact.paragraphs.len() {
        return false;
    }
    source_paragraphs.iter().all(|source| {
        let Some(block_id) = source.source.block_id.as_deref() else {
            return false;
        };
        artifact.paragraphs.iter().any(|translated| {
            translated.paragraph_id == source.id
                && translated.source_block_id.as_deref() == Some(block_id)
        })
    })
}

fn join_translated(paragraphs: &[TranslatedParagraph]) -> String {
    paragraphs
        .iter()
        .map(|paragraph| paragraph.translated.clone())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn publication_parts(text: &str) -> Option<(&str, &str)> {
    let (left, right) = text.split_once("\n\n")?;
    // The UTF-8 bytes of the two parts belong to the user. Do not trim or
    // canonicalize their contents; exclude ambiguous empty/further parts.
    (left == left.trim()
        && right == right.trim()
        && !left.is_empty()
        && !right.is_empty()
        && !right.contains("\n\n")
        && !text.contains('\r'))
    .then_some((left, right))
}

fn is_bookforge_block(location: &SourceLocation) -> bool {
    location.format == DocumentFormat::Epub && location.block_id.is_some()
}

fn epub_book_ir_text<'a>(
    location: &SourceLocation,
    original: &str,
    translated: &'a str,
    chapter_index: usize,
) -> Result<Cow<'a, str>, ApplicationError> {
    epub_book_ir_roles(location, original, translated, chapter_index).map(|(text, _)| text)
}

fn epub_book_ir_roles<'a>(
    location: &SourceLocation,
    original: &str,
    translated: &'a str,
    chapter_index: usize,
) -> Result<(Cow<'a, str>, document_engine::EpubEmphasisRanges), ApplicationError> {
    if !is_bookforge_block(location) {
        return Ok((Cow::Borrowed(translated), Default::default()));
    }
    document_engine::visible_epub_publication_with_scripts(
        original,
        translated,
        &location.epub_strong_marker_ids,
        &location.epub_em_marker_ids,
        &location.epub_break_marker_ids,
        &location.epub_sup_marker_ids,
        &location.epub_sub_marker_ids,
    )
    .ok_or_else(|| conflicting_epub_style_markers(chapter_index))
}

fn record_publication_roles(
    id: &str,
    roles: document_engine::EpubEmphasisRanges,
    maps: [&mut BTreeMap<String, Vec<InlineSpan>>; 4],
) {
    for (spans, map) in [roles.strong, roles.em, roles.sup, roles.sub]
        .into_iter()
        .zip(maps)
    {
        if !spans.is_empty() {
            map.insert(id.to_owned(), spans);
        }
    }
}

fn unverified_word_note_links() -> ApplicationError {
    ApplicationError::ExportUnavailable("The generated Word notes no longer have verified citation and return markers. Restore the original markers or retranslate this chapter before publishing.".into())
}

fn conflicting_epub_style_markers(chapter_index: usize) -> ApplicationError {
    ApplicationError::ExportUnavailable(format!(
        "chapter {} has conflicting EPUB inline markers; restore the source markers before publishing",
        chapter_index + 1
    ))
}

fn missing_book_ir_epub_provenance(chapter_index: usize) -> ApplicationError {
    ApplicationError::ExportUnavailable(format!(
        "chapter {} lacks EPUB block provenance; resume or retranslate it before publishing",
        chapter_index + 1
    ))
}

#[derive(Debug)]
struct TranslatedPublication {
    manuscript: document_engine::Manuscript,
    strong_spans: BTreeMap<String, Vec<StrongSpan>>,
    em_spans: BTreeMap<String, Vec<InlineSpan>>,
    sup_spans: BTreeMap<String, Vec<InlineSpan>>,
    sub_spans: BTreeMap<String, Vec<InlineSpan>>,
    note_references: Vec<document_engine::BookNoteReference>,
}

/// Rebuild the imported manuscript with the persisted translated text while
/// retaining parser-owned structure whenever the chapter artifact still has
/// an exact paragraph-ID mapping.
///
/// Older or provider-collapsed artifacts may contain one aggregate paragraph.
/// Those chapters take an explicit flattened compatibility path so export does
/// not drop text or pretend that paragraph provenance survived. The canonical
/// Book IR adapter will assign deterministic structural IDs to that content.
fn translated_manuscript_for_book_ir(
    manuscript: &document_engine::Manuscript,
    artifacts: &[TranslatedChapter],
    title: &str,
) -> Result<TranslatedPublication, ApplicationError> {
    if manuscript.chapters.len() != artifacts.len() {
        return Err(ApplicationError::ExportUnavailable(format!(
            "publication expected {} translated chapter artifacts but found {}",
            manuscript.chapters.len(),
            artifacts.len()
        )));
    }

    let mut translated = manuscript.clone();
    let mut strong_spans = BTreeMap::new();
    let mut em_spans = BTreeMap::new();
    let mut sup_spans = BTreeMap::new();
    let mut sub_spans = BTreeMap::new();
    let mut note_references = Vec::new();
    #[derive(Default)]
    struct WordPair {
        citation: Option<(String, InlineSpan, String, bool)>,
        backlink: Option<(String, InlineSpan, bool)>,
    }
    let mut word_pairs = BTreeMap::<u16, WordPair>::new();
    let mut native_word_notes = Vec::new();
    let mut native_word_targets = BTreeMap::<&str, Option<&str>>::new();
    let mut word_note_bodies_split = BTreeSet::new();
    for unit in manuscript.translation_units().filter(|u| {
        u.source.format == DocumentFormat::Docx
            && u.source.docx_footnote
            && u.source.resource.as_deref() == Some("word/footnotes.xml")
    }) {
        if let Some(id) = unit.source.block_id.as_deref() {
            native_word_targets
                .entry(id)
                .and_modify(|previous| *previous = None)
                .or_insert(Some(unit.id.as_str()));
        }
    }
    let mut note_targets = BTreeMap::new();
    let mut duplicate_notes = BTreeSet::new();
    let backlinks = manuscript
        .translation_units()
        .flat_map(|u| &u.source.epub_note_references)
        .filter_map(|r| {
            Some((
                (r.target_resource.as_deref(), r.target_block_id.as_str()),
                r.return_marker_id.as_deref()?,
            ))
        })
        .collect::<BTreeMap<_, _>>();
    let mut reverse_spans = BTreeMap::new();
    let endnote_targets = manuscript
        .translation_units()
        .flat_map(|u| &u.source.epub_note_references)
        .filter(|r| r.endnote)
        .filter_map(|r| {
            Some((
                Some(r.target_resource.as_deref()?),
                r.target_block_id.as_str(),
            ))
        })
        .collect::<BTreeSet<_>>();
    for unit in manuscript
        .translation_units()
        .filter(|u| u.source.format == DocumentFormat::Epub)
    {
        if let Some(id) = unit.source.block_id.as_deref() {
            let key = (unit.source.resource.as_deref(), id);
            if (unit.source.epub_footnote || endnote_targets.contains(&key))
                && note_targets
                    .insert(key, (unit.id.as_str(), unit.source.epub_footnote))
                    .is_some()
            {
                duplicate_notes.insert(key);
            }
        }
    }
    translated.book.title = title.to_string();
    translated.book.language = Some("fa-IR".to_string());

    for (chapter, artifact) in translated.chapters.iter_mut().zip(artifacts) {
        if artifact.chapter_index != chapter.index || artifact.chapter_id != chapter.id {
            return Err(ApplicationError::ExportUnavailable(format!(
                "chapter {} translation identity does not match the imported manuscript",
                chapter.index + 1
            )));
        }

        let (visible_title, title_roles) = epub_book_ir_roles(
            &chapter.source,
            &chapter.title,
            artifact
                .translated_title
                .as_deref()
                .unwrap_or(&chapter.title),
            chapter.index,
        )?;
        if matches!(visible_title, Cow::Owned(_))
            && artifact.translated_title.is_some()
            && artifact.title_source_block_id != chapter.source.block_id
        {
            return Err(missing_book_ir_epub_provenance(chapter.index));
        }
        record_publication_roles(
            &document_engine::primary_heading_block_id(&chapter.id),
            title_roles,
            [
                &mut strong_spans,
                &mut em_spans,
                &mut sup_spans,
                &mut sub_spans,
            ],
        );
        chapter.title = visible_title.into_owned();

        let source_paragraph_count = chapter
            .scenes
            .iter()
            .map(|scene| scene.paragraphs.len())
            .sum::<usize>();
        let by_id = artifact
            .paragraphs
            .iter()
            .map(|paragraph| (paragraph.paragraph_id.as_str(), paragraph))
            .collect::<BTreeMap<_, _>>();
        let exact_mapping = source_paragraph_count > 0
            && source_paragraph_count == artifact.paragraphs.len()
            && by_id.len() == artifact.paragraphs.len()
            && chapter
                .scenes
                .iter()
                .flat_map(|scene| &scene.paragraphs)
                .all(|paragraph| {
                    by_id.get(paragraph.id.as_str()).is_some_and(|saved| {
                        !is_bookforge_block(&paragraph.source)
                            || saved.source_block_id == paragraph.source.block_id
                    })
                });

        if exact_mapping {
            for scene in &mut chapter.scenes {
                let mut split_after = Vec::new();
                for (offset, paragraph) in scene.paragraphs.iter_mut().enumerate() {
                    let record = by_id[paragraph.id.as_str()];
                    let saved = &record.translated;
                    if record.publication_split {
                        if paragraph.source.docx_footnote {
                            word_note_bodies_split.insert(paragraph.id.clone());
                        }
                        if !matches!(
                            paragraph.source.format,
                            DocumentFormat::Txt | DocumentFormat::Markdown | DocumentFormat::Docx
                        ) || paragraph.source.heading_level.is_some()
                        {
                            return Err(ApplicationError::ExportUnavailable(
                                "this source block cannot be split for publication".into(),
                            ));
                        }
                        let (first, second) = publication_parts(saved).ok_or_else(|| {
                            ApplicationError::ExportUnavailable(
                                "a saved paragraph split no longer has two valid parts".into(),
                            )
                        })?;
                        paragraph.original_text = first.to_owned();
                        let mut continuation = paragraph.clone();
                        // The source paragraph ID and location remain untouched.
                        // Target-only address is independent of the text and adjacent edits.
                        continuation.id = format!("{}:publication-part-2", paragraph.id);
                        continuation.original_text = second.to_owned();
                        split_after.push((offset + 1, continuation));
                        continue;
                    }
                    let word_anchors = &paragraph.source.docx_local_note_anchors;
                    if !word_anchors.is_empty() {
                        let (text, ranges) =
                            document_engine::project_docx_local_note_markers(saved, word_anchors)
                                .ok_or_else(unverified_word_note_links)?;
                        for anchor in word_anchors {
                            let range = *ranges
                                .get(&anchor.id)
                                .ok_or_else(unverified_word_note_links)?;
                            let pair = word_pairs.entry(anchor.id).or_default();
                            let previous = if let Some(label) = anchor.citation_label.as_deref() {
                                pair.citation
                                    .replace((
                                        paragraph.id.clone(),
                                        range,
                                        label.to_owned(),
                                        anchor.endnote,
                                    ))
                                    .is_some()
                            } else {
                                pair.backlink
                                    .replace((paragraph.id.clone(), range, anchor.endnote))
                                    .is_some()
                            };
                            if previous {
                                return Err(unverified_word_note_links());
                            }
                        }
                        paragraph.original_text = text;
                        continue;
                    }
                    // No inference from numerals or nearby text. Only the exact
                    // unchanged citation can carry its checked original span.
                    if paragraph.source.format == DocumentFormat::Docx
                        && paragraph.source.resource.as_deref() == Some("word/document.xml")
                        && saved == &paragraph.original_text
                        && record.source == paragraph.original_text
                    {
                        for mark in &paragraph.source.docx_native_footnote_marks {
                            if saved.get(mark.start..mark.end) != Some(mark.label.as_str()) {
                                continue;
                            }
                            let key = format!("word-footnote-{}", mark.id);
                            if let Some(Some(target)) = native_word_targets.get(key.as_str()) {
                                native_word_notes.push(document_engine::BookNoteReference {
                                    source_block_id: paragraph.id.clone(),
                                    target_block_id: (*target).to_owned(),
                                    span: InlineSpan {
                                        start: mark.start,
                                        end: mark.end,
                                    },
                                    label: mark.label.clone(),
                                    endnote: false,
                                    separate_resource: false,
                                    return_span: None,
                                });
                            }
                        }
                    }
                    let (text, roles) = epub_book_ir_roles(
                        &paragraph.source,
                        &paragraph.original_text,
                        saved,
                        chapter.index,
                    )?;
                    if let Some(marker) =
                        paragraph.source.block_id.as_deref().and_then(|id| {
                            backlinks.get(&(paragraph.source.resource.as_deref(), id))
                        })
                    {
                        if let Some(span) = document_engine::visible_epub_flat_marker_span(
                            saved,
                            &paragraph.source,
                            marker,
                        ) {
                            if text.get(span.start..span.end).is_some() {
                                reverse_spans.insert(paragraph.id.clone(), span);
                            }
                        }
                    }
                    for (reference, span) in
                        document_engine::visible_epub_note_spans(saved, &paragraph.source)
                    {
                        let key = (
                            reference
                                .target_resource
                                .as_deref()
                                .or(paragraph.source.resource.as_deref()),
                            reference.target_block_id.as_str(),
                        );
                        if let Some((target, _)) =
                            note_targets.get(&key).filter(|(_, is_footnote)| {
                                *is_footnote != reference.endnote && !duplicate_notes.contains(&key)
                            })
                        {
                            if text.get(span.start..span.end) == Some(reference.label.as_str()) {
                                note_references.push(document_engine::BookNoteReference {
                                    source_block_id: paragraph.id.clone(),
                                    target_block_id: (*target).to_owned(),
                                    span,
                                    label: reference.label.clone(),
                                    endnote: reference.endnote,
                                    separate_resource: reference
                                        .target_resource
                                        .as_deref()
                                        .is_some_and(|target| {
                                            paragraph
                                                .source
                                                .resource
                                                .as_deref()
                                                .is_some_and(|source| source != target)
                                        }),
                                    return_span: None,
                                });
                            }
                        }
                    }
                    record_publication_roles(
                        &paragraph.id,
                        roles,
                        [
                            &mut strong_spans,
                            &mut em_spans,
                            &mut sup_spans,
                            &mut sub_spans,
                        ],
                    );
                    paragraph.original_text = text.into_owned();
                }
                for (after, continuation) in split_after.into_iter().rev() {
                    scene.paragraphs.insert(after, continuation);
                }
                scene.text = scene
                    .paragraphs
                    .iter()
                    .map(|paragraph| paragraph.original_text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
            }
            chapter.content = chapter
                .scenes
                .iter()
                .map(|scene| scene.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n***\n\n");
        } else {
            if artifact
                .paragraphs
                .iter()
                .any(|paragraph| paragraph.publication_split)
            {
                return Err(ApplicationError::ExportUnavailable(
                    "a paragraph split is missing its exact source identity".into(),
                ));
            }
            let paragraphs = chapter.scenes.iter().flat_map(|scene| &scene.paragraphs);
            let mut epub_location = is_bookforge_block(&chapter.source).then_some(&chapter.source);
            for paragraph in paragraphs {
                if !paragraph.source.docx_local_note_anchors.is_empty() {
                    return Err(unverified_word_note_links());
                }
                if is_bookforge_block(&paragraph.source) {
                    epub_location = Some(&paragraph.source);
                }
                if matches!(
                    epub_book_ir_text(
                        &paragraph.source,
                        &paragraph.original_text,
                        &paragraph.original_text,
                        chapter.index,
                    )?,
                    Cow::Owned(_)
                ) {
                    return Err(missing_book_ir_epub_provenance(chapter.index));
                }
            }
            chapter.content = join_translated(&artifact.paragraphs);
            if let Some(location) = epub_location {
                epub_book_ir_text(location, "", &chapter.content, chapter.index)?;
            }
            chapter.scenes.clear();
        }
    }

    // Do not change the opened project's chapters, IDs, artifacts or EPUB
    // package. Only omit an independently verified redundant head title from
    // this derivative. Authored prose, divergent translations and all manual
    // title/paragraph revisions still publish in their original place.
    let mut omit = BTreeSet::new();
    for (chapters, saved) in manuscript.chapters.windows(2).zip(artifacts.windows(2)) {
        let [head, body] = chapters else { continue };
        let [head_saved, body_saved] = saved else {
            continue;
        };
        let mut paragraphs = head.scenes.iter().flat_map(|scene| &scene.paragraphs);
        let Some(p) = paragraphs.next().filter(|_| paragraphs.next().is_none()) else {
            continue;
        };
        let [record] = head_saved.paragraphs.as_slice() else {
            continue;
        };
        let Some(verified) = p.source.epub_head_title_duplicates.as_deref() else {
            continue;
        };
        let visible = body_saved
            .translated_title
            .as_deref()
            .unwrap_or(&body.title);
        if head.source.block_id.is_none()
            && head.scenes.len() == 1
            && head.content == p.original_text
            && body.source.block_id.as_deref() == Some(verified)
            && head.source.resource.is_some()
            && head.source.resource == p.source.resource
            && head.source.resource == body.source.resource
            && head.title == p.original_text
            && head.title == body.title
            && record.paragraph_id == p.id
            && record.source_block_id == p.source.block_id
            && record.source == p.original_text
            && record.origin == "provider"
            && record.revisions.is_empty()
            && !record.publication_split
            && head_saved.title_source_block_id.is_none()
            && head_saved.title_revisions.is_empty()
            && head_saved
                .translated_title
                .as_deref()
                .is_none_or(|t| t == head.title || t == visible)
            && (record.translated == p.original_text || record.translated == visible)
            && !visible.trim().is_empty()
            && !visible.contains(['<', '>', '\n', '\r'])
        {
            omit.insert(head.id.as_str());
        }
    }
    translated
        .chapters
        .retain(|chapter| !omit.contains(chapter.id.as_str()));
    for note in note_references
        .iter_mut()
        .filter(|r| r.endnote || r.separate_resource)
    {
        note.return_span = reverse_spans.remove(&note.target_block_id);
    }
    // Only assemble a native story when every original body is uniquely
    // supported. A split or edited citation falls back to visible text.
    let native_targets = native_word_notes
        .iter()
        .map(|r| r.target_block_id.as_str())
        .collect::<BTreeSet<_>>();
    // Recovered custom labels can double when another editor paints them.
    // Re-emit only a complete exact sequence the modeled Word writer will
    // represent automatically, never relabel custom or discontinuous marks.
    let native_count_matches = native_word_notes
        .first()
        .and_then(|r| r.label.parse::<u32>().ok())
        .filter(|start| (1..=9999).contains(start))
        .is_some_and(|start| {
            native_word_notes
                .iter()
                .zip(start..)
                .all(|(note, count)| count <= 9999 && note.label == count.to_string())
        });
    if word_pairs.is_empty()
        && native_count_matches
        && native_word_notes.len() == native_word_targets.len()
        && native_targets.len() == native_word_targets.len()
        && word_note_bodies_split.is_empty()
    {
        note_references.extend(native_word_notes);
    }
    for (_, pair) in word_pairs {
        let ((origin, span, label, endnote), (target, return_span, back_endnote)) = pair
            .citation
            .zip(pair.backlink)
            .ok_or_else(unverified_word_note_links)?;
        if endnote != back_endnote || origin == target {
            return Err(unverified_word_note_links());
        }
        note_references.push(document_engine::BookNoteReference {
            source_block_id: origin,
            target_block_id: target,
            span,
            label,
            endnote,
            separate_resource: true,
            return_span: Some(return_span),
        });
    }
    Ok(TranslatedPublication {
        manuscript: translated,
        strong_spans,
        em_spans,
        sup_spans,
        sub_spans,
        note_references,
    })
}

// ---------------------------------------------------------------------------
// Translation run
// ---------------------------------------------------------------------------

/// Preserve the prior run as one directory, only on an explicit new start
/// while the project lock is held. Never overwrite another archived run.
fn archive_translation_for_new_source(layout: &ProjectLayout) -> Result<(), ApplicationError> {
    let archive_root = layout.root.join("translation-archive");
    super::project::ensure_real_storage_directory(&archive_root)?;
    let timestamp = Utc::now().timestamp_micros();
    for suffix in 0..32 {
        let slot = archive_root.join(format!("snapshot-{timestamp}-{suffix}"));
        match fs::create_dir(&slot) {
            Ok(()) => {
                if let Err(error) = fs::rename(&layout.translation_dir, slot.join("run")) {
                    let _ = fs::remove_dir(&slot);
                    return Err(error.into());
                }
                // The next atomic progress write creates the new directory.
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(ApplicationError::PersistenceFailure(
        "Could not reserve a place to preserve the previous translation run.".into(),
    ))
}

/// Orchestrated translation over all (or a bounded subset of) chapters.
/// Pause/cancel flags are checked at chapter boundaries — the safest resume
/// point — and persisted progress is updated after every chapter.
pub fn run_translation(
    layout: &ProjectLayout,
    config: &TranslationConfig,
    sink: &mut dyn ProjectEventSink,
    resume: bool,
) -> Result<TranslationProgress, ApplicationError> {
    let manifest = super::project::load_manifest(layout)?;
    let project_id = manifest.project_id.clone();
    let source_record = manifest.source.as_ref().ok_or_else(|| {
        ApplicationError::InvalidProject("project has no imported source".to_string())
    })?;

    // A previous analysis may still be on disk after an explicit re-import.
    if manifest
        .analysis
        .as_ref()
        .is_none_or(|analysis| analysis.source_fingerprint != source_record.fingerprint)
    {
        return Err(ApplicationError::AnalysisFailed(
            "run analysis for the currently imported source before starting translation".into(),
        ));
    }
    // Translation requires deterministic intelligence for chapter context.
    let intelligence = load_deterministic_artifact(layout)?.ok_or_else(|| {
        ApplicationError::AnalysisFailed("run analysis before starting translation".to_string())
    })?;

    let manuscript = load_manuscript(layout)?;
    let style_profile = TranslationStyleProfile::from_str(&config.style_profile)
        .map_err(|error| ApplicationError::InvalidTranslationConfig(error.to_string()))?;
    if style_profile.requires_adult_confirmation() && !config.adult_content_confirmed {
        return Err(ApplicationError::InvalidTranslationConfig(
            "adult-intimacy requires explicit confirmation that every participant in sexual content is an adult; pass the confirmation only after verifying the source".into(),
        ));
    }
    let style_context = style_profile.context_block();
    let (characters, glossary) = load_canon(layout)?;
    let translation_memory = load_translation_memory()?;
    let semantic_sidecar = configured_semantic_sidecar();
    let pipeline = TranslationPipeline::default_literary_pipeline();
    let provider = configured_translation_provider(config)?;
    let provider_name = provider.name().to_string();
    let effective_model = effective_model(config, &provider_name);
    let plan_fingerprint = translation_plan_fingerprint(
        &provider_name,
        effective_model.as_deref(),
        &config.target_language,
        &style_profile,
    );

    let mut previous_progress = load_progress(layout)?;
    if !resume
        && previous_progress
            .as_ref()
            .is_some_and(|previous| previous.source_fingerprint != source_record.fingerprint)
    {
        if fs::File::open(&manuscript.source.path).and_then(content_fingerprint_reader)?
            != source_record.fingerprint
        {
            return Err(ApplicationError::InvalidProject(
                "the stored source changed; restore the imported copy before starting a new run"
                    .into(),
            ));
        }
        archive_translation_for_new_source(layout)?;
        previous_progress = None;
    }

    let mut progress = match (resume, previous_progress) {
        (true, Some(existing)) => {
            if existing.source_fingerprint == source_record.fingerprint {
                existing
            } else {
                return Err(ApplicationError::ResumeIncompatible(
                    "progress belongs to a different source fingerprint".to_string(),
                ));
            }
        }
        (false, Some(_)) => return Err(ApplicationError::TranslationAlreadyRunning),
        (_, None) => {
            let total_paragraphs: usize = manuscript
                .chapters
                .iter()
                .flat_map(|chapter| chapter.scenes.iter())
                .map(|scene| scene.paragraphs.len())
                .sum();
            TranslationProgress {
                schema_version: TRANSLATION_PROGRESS_SCHEMA_VERSION,
                project_id: project_id.clone(),
                source_fingerprint: source_record.fingerprint.clone(),
                run_id: format!("run-{:x}", chrono::Utc::now().timestamp_millis() as u128),
                state: TranslationState::Running,
                provider: provider_name.clone(),
                model: effective_model.clone(),
                target_language: config.target_language.clone(),
                translation_plan_fingerprint: plan_fingerprint.clone(),
                total_chapters: manuscript.chapters.len(),
                completed_chapters: 0,
                current_chapter: None,
                completed_paragraphs: 0,
                total_paragraphs,
                percent: 0.0,
                last_checkpoint: None,
                warnings: Vec::new(),
                started_at: Utc::now(),
                updated_at: Utc::now(),
            }
        }
    };
    let previous_plan = progress.translation_plan_fingerprint.clone();
    progress.state = TranslationState::Running;
    progress.provider = provider_name.clone();
    progress.model = effective_model.clone();
    progress.target_language = config.target_language.clone();
    progress.translation_plan_fingerprint = plan_fingerprint.clone();
    progress.completed_chapters = 0;
    progress.current_chapter = None;
    progress.completed_paragraphs = 0;
    progress.percent = 0.0;
    progress.last_checkpoint = None;
    if resume && previous_plan != plan_fingerprint {
        let warning = if previous_plan.is_empty() {
            "legacy checkpoints have no translation-plan fingerprint; they will be regenerated"
                .to_string()
        } else {
            "translation plan changed; checkpoints from the previous provider/model/target/style plan will be regenerated"
                .to_string()
        };
        if !progress.warnings.contains(&warning) {
            progress.warnings.push(warning);
        }
    }
    progress.updated_at = Utc::now();
    save_progress(layout, &progress)?;

    emit_and_history(
        layout,
        &project_id,
        sink,
        None,
        ProjectEvent::TranslationStarted {
            project_id: project_id.clone(),
            run_id: progress.run_id.clone(),
        },
    );

    let canon_fp = super::snapshot::canon_fingerprint(layout)?;
    let max_chapters = config.max_chapters.unwrap_or(usize::MAX);
    let mut completed_this_run = 0usize;

    for (chapter_position, chapter) in manuscript.chapters.iter().enumerate() {
        if pause_requested(layout) || cancel_requested(layout) {
            break;
        }

        let stem = chapter_stem(&chapter.title, chapter.index);
        let source_text = chapter.content.clone();
        let literary_lines = reviewed_literary_lines(layout, &chapter.id);
        let previous = chapter_position.checked_sub(1).and_then(|index| {
            manuscript
                .chapters
                .get(index)
                .map(|neighbor| NeighborContext {
                    id: &neighbor.id,
                    title: &neighbor.title,
                    text: &neighbor.content,
                })
        });
        let next = manuscript
            .chapters
            .get(chapter_position + 1)
            .map(|neighbor| NeighborContext {
                id: &neighbor.id,
                title: &neighbor.title,
                text: &neighbor.content,
            });
        let context_build = build_chapter_context_packet_with_semantic(
            ChapterContextPacketInput {
                document_title: &manuscript.book.title,
                chapter_id: &chapter.id,
                chapter_title: &chapter.title,
                source_text: &source_text,
                previous,
                next,
                characters: &characters,
                glossary: &glossary,
                translation_memory: &translation_memory,
                intelligence: &intelligence,
                reviewed_literary_lines: &literary_lines,
            },
            &ContextPacketConfig::default(),
            semantic_sidecar.as_ref(),
        );
        if let Some(error) = &context_build.semantic.error {
            let warning = format!(
                "semantic retrieval for {} fell back to deterministic retrieval: {}",
                chapter.title, error
            );
            if !progress.warnings.contains(&warning) {
                progress.warnings.push(warning);
            }
        }
        let context_packet = context_build.packet;
        let source_fingerprint = content_fingerprint(source_text.as_bytes());
        let (context, context_fingerprint) = if style_context.is_empty() {
            (
                context_packet.rendered_context.clone(),
                context_packet.packet_fingerprint.clone(),
            )
        } else {
            let rendered = if context_packet.rendered_context.trim().is_empty() {
                style_context.to_string()
            } else {
                format!("{}\n\n{}", context_packet.rendered_context, style_context)
            };
            let fingerprint_material = format!(
                "{}\0{}\0{}",
                context_packet.packet_fingerprint,
                style_profile.id(),
                style_context
            );
            (
                rendered,
                content_fingerprint(fingerprint_material.as_bytes()),
            )
        };

        // Resume: reuse only chapters whose checkpoints match the source,
        // assembled context, and semantic translation plan. Canon/provider/model/
        // target/style changes therefore invalidate reuse.
        let recovered_notes = recovered_multiline_endnotes(chapter);
        if resume {
            if let Some(existing) = resumable_chapter(
                layout,
                &stem,
                &source_fingerprint,
                &context_fingerprint,
                &plan_fingerprint,
            )? {
                let artifact = load_chapter_artifact(layout, &stem)?;
                let structured_reuse_ok =
                    artifact.as_ref().is_some_and(|artifact| {
                        artifact.chapter_index == chapter.index
                            && artifact.chapter_id == chapter.id
                            && artifact.source_fingerprint == source_fingerprint
                            && artifact.context_fingerprint == context_fingerprint
                            && artifact.translation_plan_fingerprint == plan_fingerprint
                            && (chapter.source.format != DocumentFormat::Epub
                                || epub_artifact_has_provenance(chapter, artifact))
                            && recovered_notes.as_ref().is_none_or(|notes| {
                                artifact.paragraphs.len() == notes.len()
                                    && artifact.paragraphs.iter().zip(notes).all(
                                        |(stored, source)| {
                                            stored.paragraph_id == source.id
                                                && stored.source_block_id == source.source.block_id
                                                && stored.source == source.original_text
                                        },
                                    )
                            })
                    });
                if structured_reuse_ok {
                    progress.completed_chapters += 1;
                    progress.completed_paragraphs += source_paragraph_count(chapter);
                    progress.percent = if progress.total_chapters == 0 {
                        1.0
                    } else {
                        progress.completed_chapters as f32 / progress.total_chapters as f32
                    };
                    progress.last_checkpoint = Some(format!("{stem}.txt"));
                    progress.updated_at = Utc::now();
                    save_progress(layout, &progress)?;
                    let _ = existing;
                    continue;
                }
                let warning = format!(
                    "checkpoint for {} lacks a matching structured artifact or required provenance; translating again",
                    chapter.title
                );
                if !progress.warnings.contains(&warning) {
                    progress.warnings.push(warning);
                }
            }
        }

        if completed_this_run >= max_chapters {
            break;
        }

        emit_and_history(
            layout,
            &project_id,
            sink,
            None,
            ProjectEvent::ChapterStarted {
                project_id: project_id.clone(),
                chapter_index: chapter.index,
            },
        );
        progress.current_chapter = Some(chapter.index);
        progress.updated_at = Utc::now();
        save_progress(layout, &progress)?;

        let translated_title = if chapter.source.block_id.is_some() {
            let title_output = pipeline
                .execute(
                    provider.as_ref(),
                    PipelineInput {
                        source_text: chapter.title.clone(),
                        target_language: config.target_language.clone(),
                        context: context.clone(),
                    },
                )
                .map_err(|error| {
                    ApplicationError::Internal(format!(
                        "pipeline failed for heading {}: {error}",
                        chapter.title
                    ))
                })?;
            let title_rules = terminology_rules(&glossary, &chapter.title);
            let title_quality =
                evaluate_translation(&chapter.title, &title_output.quality_review, &title_rules);
            if !title_quality.passes() {
                return Err(ApplicationError::Internal(format!(
                    "quality gate blocked heading {}: {}",
                    chapter.title,
                    title_quality.blocking_errors.join("; ")
                )));
            }
            Some(title_output.quality_review)
        } else {
            None
        };

        let (reviewed, paragraphs) = if let Some(notes) = recovered_notes.as_ref() {
            // A blank line inside a note is not a boundary between notes.
            // Keep each verified note tied to its source ID, not to an inferred
            // split in the provider's chapter-wide string.
            let mut paragraphs = Vec::with_capacity(notes.len());
            let note_context = format!("{context}\n\nTranslate only this endnote's body. Preserve all single line breaks and blank lines in their existing order.");
            for note in notes {
                let (label, body) = note.original_text.split_once(". ").ok_or_else(|| {
                    ApplicationError::InvalidProject(
                        "The recovered Word endnote has no checked label.".into(),
                    )
                })?;
                let output = pipeline
                    .execute(
                        provider.as_ref(),
                        PipelineInput {
                            source_text: body.to_owned(),
                            target_language: config.target_language.clone(),
                            context: note_context.clone(),
                        },
                    )
                    .map_err(|error| {
                        ApplicationError::Internal(format!(
                            "pipeline failed for a recovered Word endnote: {error}"
                        ))
                    })?;
                if output.quality_review.trim().is_empty()
                    || note_break_signature(body) != note_break_signature(&output.quality_review)
                    || output.quality_review.contains(['\r', '\0'])
                {
                    return Err(ApplicationError::InvalidProject(
                        "The translated Word endnote did not preserve its original line and paragraph breaks.".into()
                    ));
                }
                paragraphs.push(TranslatedParagraph {
                    paragraph_id: note.id.clone(),
                    source: note.original_text.clone(),
                    source_block_id: note.source.block_id.clone(),
                    translated: format!("{label}. {}", output.quality_review),
                    publication_split: false,
                    origin: "provider".to_owned(),
                    revisions: Vec::new(),
                });
            }
            (join_translated(&paragraphs), paragraphs)
        } else {
            let output = pipeline
                .execute(
                    provider.as_ref(),
                    PipelineInput {
                        source_text: source_text.clone(),
                        target_language: config.target_language.clone(),
                        context,
                    },
                )
                .map_err(|error| {
                    ApplicationError::Internal(format!(
                        "pipeline failed for {}: {error}",
                        chapter.title
                    ))
                })?;
            let paragraphs = align_paragraphs(chapter, &output.quality_review);
            (output.quality_review, paragraphs)
        };

        let rules = terminology_rules(&glossary, &source_text);
        let quality = evaluate_translation(&source_text, &reviewed, &rules);
        if !quality.passes() {
            return Err(ApplicationError::Internal(format!(
                "quality gate blocked {}: {}",
                chapter.title,
                quality.blocking_errors.join("; ")
            )));
        }

        // Persist artifacts: translated text + fingerprint checkpoints +
        // paragraph-structured chapter artifact (for the future editor).
        let txt_path = layout.chapters_dir.join(format!("{stem}.txt"));
        super::project::atomic_write_bytes(&txt_path, reviewed.as_bytes())?;
        let source_fp_path = layout
            .chapters_dir
            .join(format!("{stem}.source-fingerprint"));
        super::project::atomic_write_bytes(&source_fp_path, source_fingerprint.as_bytes())?;
        let context_fp_path = layout
            .chapters_dir
            .join(format!("{stem}.context-fingerprint"));
        super::project::atomic_write_bytes(&context_fp_path, context_fingerprint.as_bytes())?;
        let plan_fp_path = layout.chapters_dir.join(format!("{stem}.plan-fingerprint"));
        super::project::atomic_write_bytes(&plan_fp_path, plan_fingerprint.as_bytes())?;
        let artifact = TranslatedChapter {
            schema_version: CHAPTER_ARTIFACT_SCHEMA_VERSION,
            chapter_index: chapter.index,
            chapter_id: chapter.id.clone(),
            title: chapter.title.clone(),
            source_fingerprint,
            context_fingerprint,
            translation_plan_fingerprint: plan_fingerprint.clone(),
            style_profile: style_profile.id().to_string(),
            title_source_block_id: chapter.source.block_id.clone(),
            translated_title,
            title_revisions: Vec::new(),
            paragraphs,
            quality_stale: false,
        };
        write_chapter_artifact(layout, &artifact, &stem)?;

        progress.completed_chapters += 1;
        progress.completed_paragraphs += source_paragraph_count(chapter);
        progress.percent = if progress.total_chapters == 0 {
            1.0
        } else {
            progress.completed_chapters as f32 / progress.total_chapters as f32
        };
        progress.last_checkpoint = Some(format!("{stem}.txt"));
        progress.updated_at = Utc::now();
        save_progress(layout, &progress)?;
        completed_this_run += 1;

        emit_and_history(
            layout,
            &project_id,
            sink,
            None,
            ProjectEvent::ChapterCompleted {
                project_id: project_id.clone(),
                chapter_index: chapter.index,
                quality_score: quality.score,
            },
        );
        emit_and_history(
            layout,
            &project_id,
            sink,
            None,
            ProjectEvent::CheckpointSaved {
                project_id: project_id.clone(),
                chapter_index: chapter.index,
            },
        );
    }

    // Update project manifest translation record.
    let mut manifest = super::project::load_manifest(layout)?;
    let state = if cancel_requested(layout) || pause_requested(layout) {
        TranslationState::Paused
    } else if progress.completed_chapters >= progress.total_chapters {
        TranslationState::Completed
    } else {
        TranslationState::Paused
    };
    progress.state = state;
    progress.updated_at = Utc::now();
    save_progress(layout, &progress)?;

    manifest.translation = Some(super::models::TranslationRecord {
        run_id: progress.run_id.clone(),
        state,
        provider: provider_name.clone(),
        model: effective_model.clone(),
        target_language: config.target_language.clone(),
        translation_plan_fingerprint: plan_fingerprint.clone(),
        total_chapters: progress.total_chapters,
        completed_chapters: progress.completed_chapters,
        percent: progress.percent,
        started_at: progress.started_at,
        updated_at: progress.updated_at,
        canon_fingerprint_at_start: canon_fp,
    });
    manifest.updated_at = Utc::now();
    super::project::save_manifest(layout, &manifest)?;

    match state {
        TranslationState::Completed => {
            emit_and_history(
                layout,
                &project_id,
                sink,
                None,
                ProjectEvent::TranslationCompleted {
                    project_id: project_id.clone(),
                    run_id: progress.run_id.clone(),
                    chapters: progress.completed_chapters,
                },
            );
        }
        TranslationState::Paused => {
            emit_and_history(
                layout,
                &project_id,
                sink,
                None,
                ProjectEvent::TranslationPaused {
                    project_id: project_id.clone(),
                    run_id: progress.run_id.clone(),
                },
            );
        }
        _ => {}
    }

    Ok(progress)
}

fn pause_requested(layout: &ProjectLayout) -> bool {
    layout.translation_dir.join(PAUSE_FLAG).exists()
}

fn cancel_requested(layout: &ProjectLayout) -> bool {
    layout.translation_dir.join(CANCEL_FLAG).exists()
}

/// Request a pause at the next safe boundary (between chapters).
pub fn request_pause(layout: &ProjectLayout) -> Result<(), ApplicationError> {
    fs::write(layout.translation_dir.join(PAUSE_FLAG), b"requested").map_err(|error| {
        ApplicationError::PersistenceFailure(format!("failed to write pause flag: {error}"))
    })
}

/// Clear pause/cancel flags so a resumed run can proceed.
pub fn clear_pause(layout: &ProjectLayout) -> Result<(), ApplicationError> {
    let _ = fs::remove_file(layout.translation_dir.join(PAUSE_FLAG));
    let _ = fs::remove_file(layout.translation_dir.join(CANCEL_FLAG));
    Ok(())
}

pub fn get_progress(layout: &ProjectLayout) -> Result<TranslationProgress, ApplicationError> {
    load_progress(layout)?.ok_or(ApplicationError::NoCheckpoint)
}

pub fn translation_state(layout: &ProjectLayout) -> Option<TranslationState> {
    load_progress(layout)
        .ok()
        .flatten()
        .map(|progress| progress.state)
}

pub fn get_translated_chapter(
    layout: &ProjectLayout,
    chapter_index: usize,
) -> Result<TranslatedChapter, ApplicationError> {
    let manuscript = load_manuscript(layout)?;
    let chapter = manuscript
        .chapters
        .get(chapter_index)
        .ok_or_else(|| ApplicationError::Internal("chapter index out of range".to_string()))?;
    get_translated_chapter_for_source(layout, chapter)
}

pub(super) fn get_translated_chapter_for_source(
    layout: &ProjectLayout,
    chapter: &ManuscriptChapter,
) -> Result<TranslatedChapter, ApplicationError> {
    let stem = chapter_stem(&chapter.title, chapter.index);
    load_chapter_artifact(layout, &stem)?.ok_or(ApplicationError::NoCheckpoint)
}

/// Read the translated text of a chapter from its artifact (editor access).
pub fn get_translated_text(
    layout: &ProjectLayout,
    chapter_index: usize,
) -> Result<String, ApplicationError> {
    Ok(join_translated(
        &get_translated_chapter(layout, chapter_index)?.paragraphs,
    ))
}

/// Apply a manual translation edit to one paragraph: preserves the source,
/// records the previous value + a revision, invalidates the stored quality
/// result, and rewrites the chapter artifact + text.
pub fn apply_manual_translation_edit(
    layout: &ProjectLayout,
    chapter_index: usize,
    paragraph_id: &str,
    new_text: &str,
    reviewer: Option<&str>,
    sink: &mut dyn ProjectEventSink,
) -> Result<TranslationRevision, ApplicationError> {
    apply_manual_translation_edit_with_expected(
        layout,
        chapter_index,
        paragraph_id,
        new_text,
        reviewer,
        None,
        sink,
    )
}

// Caller holds the project lock when saving a checked manual edit.
pub(super) fn apply_manual_translation_edit_with_expected(
    layout: &ProjectLayout,
    chapter_index: usize,
    paragraph_id: &str,
    new_text: &str,
    reviewer: Option<&str>,
    expected_baseline: Option<(&str, usize)>,
    sink: &mut dyn ProjectEventSink,
) -> Result<TranslationRevision, ApplicationError> {
    let drafts = [ManualTranslationDraft {
        paragraph_id,
        new_text,
        reviewer,
        expected_baseline,
        publication_split: None,
    }];
    let mut commit =
        apply_manual_translation_edits_with_expected(layout, chapter_index, &drafts, sink)?;
    if !commit.plain_text_refreshed {
        return Err(ApplicationError::PersistenceFailure(
            "the project saved the chapter revision, but could not refresh its plain-text copy; reopen the chapter before retrying".into(),
        ));
    }
    commit
        .revisions
        .pop()
        .ok_or_else(|| ApplicationError::Internal("manual edit produced no revision".into()))
}

/// A compare-and-save token, not a credential. Changes to source import,
/// active run or plan invalidate old windows even when chapter prose is equal.
pub(super) fn editor_generation(
    layout: &ProjectLayout,
    chapter_index: usize,
) -> Result<String, ApplicationError> {
    let manifest = super::project::load_manifest(layout)?;
    let source = manifest
        .source
        .as_ref()
        .ok_or(ApplicationError::NoCheckpoint)?;
    let progress = load_progress(layout)?.ok_or(ApplicationError::NoCheckpoint)?;
    if progress.project_id != manifest.project_id
        || progress.source_fingerprint != source.fingerprint
        || progress.translation_plan_fingerprint.is_empty()
    {
        return Err(ApplicationError::EditBasisConflict(
            "Translate the chapter for the current source before editing it.",
        ));
    }
    let bytes = serde_json::to_vec(&(
        "desktop-editor-generation/v1",
        &manifest.project_id,
        &source.fingerprint,
        &source.imported_at,
        &progress.run_id,
        &progress.translation_plan_fingerprint,
        chapter_index,
    ))
    .map_err(|error| {
        ApplicationError::Internal(format!("could not encode editor generation: {error}"))
    })?;
    Ok(crate::artifact_integrity::sha256_hex(&bytes))
}

pub(super) fn check_editor_generation(
    layout: &ProjectLayout,
    chapter_index: usize,
    expected: Option<&str>,
) -> Result<(), ApplicationError> {
    if let Some(expected) = expected {
        if expected != editor_generation(layout, chapter_index)? {
            return Err(ApplicationError::EditBasisConflict(
                "This chapter was reopened under a different source or translation run. Keep your draft and reload the chapter before saving.",
            ));
        }
    }
    Ok(())
}

/// A chapter-local ID and prose fingerprint alone cannot distinguish an
/// old import (e.g. unchanged chapters with a different byline) or a
/// superseded translation plan. Verify the complete stored source at save.
fn validate_editor_save_basis(
    layout: &ProjectLayout,
    manifest: &super::models::ProjectFile,
    manuscript: &document_engine::Manuscript,
    chapter: &ManuscriptChapter,
    artifact: &TranslatedChapter,
) -> Result<(), ApplicationError> {
    let source = manifest
        .source
        .as_ref()
        .ok_or(ApplicationError::NoCheckpoint)?;
    let progress = load_progress(layout)?.ok_or(ApplicationError::NoCheckpoint)?;
    if progress.project_id != manifest.project_id
        || progress.source_fingerprint != source.fingerprint
        || progress.translation_plan_fingerprint.is_empty()
        || progress.translation_plan_fingerprint != artifact.translation_plan_fingerprint
        || artifact.chapter_index != chapter.index
        || artifact.chapter_id != chapter.id
        || artifact.source_fingerprint != content_fingerprint(chapter.content.as_bytes())
    {
        return Err(ApplicationError::EditBasisConflict(
            "This chapter belongs to an older source or translation run. Keep your draft and reload a chapter translated for the current source.",
        ));
    }
    let current = fs::File::open(&manuscript.source.path)
        .and_then(content_fingerprint_reader)
        .map_err(|_| ApplicationError::EditBasisConflict(
            "The stored source could not be verified. Keep your draft and restore the imported source before saving.",
        ))?;
    if current != source.fingerprint {
        return Err(ApplicationError::EditBasisConflict(
            "The stored source changed. Keep your draft and restore the imported copy, or re-import and translate the new source.",
        ));
    }
    Ok(())
}

/// The caller already owns the project's manual-edit lock.
pub(super) fn apply_chapter_title(
    layout: &ProjectLayout,
    input: &super::service::CheckedChapterTitle,
    sink: &mut dyn ProjectEventSink,
) -> Result<usize, ApplicationError> {
    let manifest = super::project::load_manifest(layout)?;
    if manifest.project_id != input.project_id {
        return Err(ApplicationError::EditConflict);
    }
    let manuscript = load_manuscript(layout)?;
    let chapter = manuscript
        .chapters
        .get(input.chapter_index)
        .filter(|chapter| chapter.id == input.chapter_id)
        .ok_or(ApplicationError::EditConflict)?;
    let stem = chapter_stem(&chapter.title, chapter.index);
    let mut artifact =
        load_chapter_artifact(layout, &stem)?.ok_or(ApplicationError::NoCheckpoint)?;
    validate_editor_save_basis(layout, &manifest, &manuscript, chapter, &artifact)?;

    let revision_id = prepare_chapter_title(chapter, &mut artifact, input)?;
    write_chapter_artifact(layout, &artifact, &stem)?;
    emit_and_history(
        layout,
        &manifest.project_id,
        sink,
        None,
        ProjectEvent::ManualChapterTitleEdit {
            project_id: manifest.project_id.clone(),
            chapter_index: input.chapter_index,
            revision_id,
        },
    );
    Ok(artifact.title_revisions.len())
}

fn validate_chapter_title(
    chapter: &ManuscriptChapter,
    artifact: &TranslatedChapter,
    input: &super::service::CheckedChapterTitle,
) -> Result<(), ApplicationError> {
    if chapter.index != input.chapter_index
        || chapter.id != input.chapter_id
        || artifact.chapter_index != input.chapter_index
        || artifact.chapter_id != input.chapter_id
        || artifact.source_fingerprint != input.source_fingerprint
        || artifact.source_fingerprint != content_fingerprint(chapter.content.as_bytes())
        || artifact.context_fingerprint != input.context_fingerprint
        || artifact.translation_plan_fingerprint != input.translation_plan_fingerprint
        || artifact.title_revisions.len() != input.expected_revision_count
    {
        return Err(ApplicationError::EditConflict);
    }
    let previous = artifact
        .translated_title
        .as_deref()
        .unwrap_or(&artifact.title);
    if previous != input.expected_title {
        return Err(ApplicationError::EditConflict);
    }
    if previous == input.new_title {
        return Err(ApplicationError::InvalidProject(
            "the chapter title has not changed".into(),
        ));
    }
    // Source-aware EPUB changes may only target its real source heading,
    // with the exact existing marker tree still present.
    if chapter.source.format == DocumentFormat::Epub
        && (chapter.source.block_id.is_none()
            || chapter.source.block_id != artifact.title_source_block_id
            || !document_engine::preserves_epub_paragraph_markers(&chapter.title, &input.new_title)
            || !document_engine::preserves_epub_note_reference_labels(
                &input.new_title,
                &chapter.source.epub_note_references,
            ))
    {
        return Err(ApplicationError::EditStructureConflict);
    }
    Ok(())
}

fn prepare_chapter_title(
    chapter: &ManuscriptChapter,
    artifact: &mut TranslatedChapter,
    input: &super::service::CheckedChapterTitle,
) -> Result<String, ApplicationError> {
    validate_chapter_title(chapter, artifact, input)?;
    let previous = artifact
        .translated_title
        .as_deref()
        .unwrap_or(&artifact.title);
    let revision_id = content_fingerprint(
        format!(
            "chapter-title\0{}\0{}\0{}\0{}",
            chapter.id, input.expected_revision_count, previous, input.new_title
        )
        .as_bytes(),
    );
    artifact.title_revisions.push(ChapterTitleRevision {
        revision_id: revision_id.clone(),
        previous: previous.to_owned(),
        new: input.new_title.clone(),
        reviewer: input.reviewer.clone(),
        timestamp: Utc::now(),
    });
    artifact.translated_title = Some(input.new_title.clone());
    artifact.quality_stale = true;
    Ok(revision_id)
}

pub(super) struct ManualTranslationDraft<'a> {
    pub paragraph_id: &'a str,
    pub new_text: &'a str,
    pub reviewer: Option<&'a str>,
    pub expected_baseline: Option<(&'a str, usize)>,
    pub publication_split: Option<bool>,
}

/// Validate paragraph drafts together and write the canonical chapter once.
pub(super) fn apply_manual_translation_edits_with_expected(
    layout: &ProjectLayout,
    chapter_index: usize,
    drafts: &[ManualTranslationDraft<'_>],
    sink: &mut dyn ProjectEventSink,
) -> Result<super::book_editor::OfflineBookEditCommit, ApplicationError> {
    Ok(apply_manual_chapter_edits(layout, chapter_index, None, drafts, sink)?.1)
}

/// Build the exact in-memory chapter revision plan. Neither this helper nor
/// its title/prose preparers write files or emit events.
pub(super) fn rehearse_manual_chapter_edits(
    chapter: &ManuscriptChapter,
    artifact: &mut TranslatedChapter,
    title: Option<&super::service::CheckedChapterTitle>,
    drafts: &[ManualTranslationDraft<'_>],
) -> Result<(Option<String>, Vec<TranslationRevision>), ApplicationError> {
    let title_revision = title
        .map(|input| prepare_chapter_title(chapter, artifact, input))
        .transpose()?;
    let revisions = drafts
        .iter()
        .map(|draft| prepare_manual_revision(chapter, artifact, chapter.index, draft))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((title_revision, revisions))
}

/// Apply a checked title and checked prose to the same in-memory artifact,
/// then commit once. The caller has already checked the payload pairing and
/// holds the project lock. Any rejection precedes all writes and events.
pub(super) fn apply_manual_chapter_edits(
    layout: &ProjectLayout,
    chapter_index: usize,
    title: Option<&super::service::CheckedChapterTitle>,
    drafts: &[ManualTranslationDraft<'_>],
    sink: &mut dyn ProjectEventSink,
) -> Result<(Option<usize>, super::book_editor::OfflineBookEditCommit), ApplicationError> {
    if drafts.is_empty() && title.is_none() {
        return Err(ApplicationError::Internal(
            "no manual edits requested".into(),
        ));
    }
    let manifest = super::project::load_manifest(layout)?;
    if title.is_some_and(|input| {
        input.project_id != manifest.project_id || input.chapter_index != chapter_index
    }) {
        return Err(ApplicationError::EditConflict);
    }
    let project_id = manifest.project_id.clone();
    let manuscript = load_manuscript(layout)?;
    let chapter = manuscript
        .chapters
        .get(chapter_index)
        .ok_or_else(|| ApplicationError::Internal("chapter index out of range".to_string()))?;
    let stem = chapter_stem(&chapter.title, chapter.index);
    let mut artifact =
        load_chapter_artifact(layout, &stem)?.ok_or(ApplicationError::NoCheckpoint)?;

    validate_editor_save_basis(layout, &manifest, &manuscript, chapter, &artifact)?;

    let (title_revision, revisions) =
        rehearse_manual_chapter_edits(chapter, &mut artifact, title, drafts)?;
    artifact.quality_stale = true;
    write_chapter_artifact(layout, &artifact, &stem)?;
    let txt_path = layout.chapters_dir.join(format!("{stem}.txt"));
    let plain_text_refreshed = drafts.is_empty()
        || super::project::atomic_write_bytes(
            &txt_path,
            join_translated(&artifact.paragraphs).as_bytes(),
        )
        .is_ok();
    let title_count = title_revision.map(|revision_id| {
        emit_and_history(
            layout,
            &project_id,
            sink,
            None,
            ProjectEvent::ManualChapterTitleEdit {
                project_id: project_id.clone(),
                chapter_index,
                revision_id,
            },
        );
        artifact.title_revisions.len()
    });
    for revision in &revisions {
        emit_and_history(
            layout,
            &project_id,
            sink,
            None,
            ProjectEvent::ManualEdit {
                project_id: project_id.clone(),
                chapter_index,
                revision_id: revision.revision_id.clone(),
            },
        );
    }
    Ok((
        title_count,
        super::book_editor::OfflineBookEditCommit {
            revisions,
            plain_text_refreshed,
        },
    ))
}

fn prepare_manual_revision(
    chapter: &ManuscriptChapter,
    artifact: &mut TranslatedChapter,
    chapter_index: usize,
    draft: &ManualTranslationDraft<'_>,
) -> Result<TranslationRevision, ApplicationError> {
    let ManualTranslationDraft {
        paragraph_id,
        new_text,
        reviewer,
        expected_baseline,
        publication_split,
    } = *draft;
    let index = artifact
        .paragraphs
        .iter()
        .position(|paragraph| paragraph.paragraph_id == paragraph_id)
        .ok_or_else(|| {
            ApplicationError::Internal(format!(
                "paragraph '{paragraph_id}' not found in chapter {}",
                chapter_index + 1
            ))
        })?;
    let paragraph = &artifact.paragraphs[index];
    if expected_baseline.is_some_and(|(text, count)| {
        paragraph.translated != text || paragraph.revisions.len() != count
    }) {
        return Err(ApplicationError::EditConflict);
    }
    if chapter.source.format == DocumentFormat::Epub {
        let source = chapter
            .scenes
            .iter()
            .flat_map(|scene| &scene.paragraphs)
            .find(|source| source.id == paragraph_id)
            .filter(|source| {
                source.source.block_id.is_some()
                    && source.source.block_id == paragraph.source_block_id
            })
            .ok_or(ApplicationError::EditStructureConflict)?;
        if !document_engine::preserves_epub_paragraph_markers(&source.original_text, new_text)
            || !document_engine::preserves_epub_note_reference_labels(
                new_text,
                &source.source.epub_note_references,
            )
        {
            return Err(ApplicationError::EditStructureConflict);
        }
    }
    if chapter.source.format == DocumentFormat::Docx {
        if let Some(source) = chapter
            .scenes
            .iter()
            .flat_map(|scene| &scene.paragraphs)
            .find(|source| source.id == paragraph_id)
            .filter(|source| !source.source.docx_local_note_anchors.is_empty())
        {
            if publication_split.unwrap_or(paragraph.publication_split)
                || document_engine::project_docx_local_note_markers(
                    new_text,
                    &source.source.docx_local_note_anchors,
                )
                .is_none()
            {
                return Err(ApplicationError::WordNoteStructureConflict);
            }
        }
    }
    if (publication_split.is_some() || paragraph.publication_split)
        && (artifact.chapter_id != chapter.id
            || artifact.source_fingerprint != content_fingerprint(chapter.content.as_bytes()))
    {
        return Err(ApplicationError::EditConflict);
    }
    let split = publication_split.unwrap_or(paragraph.publication_split);
    if split {
        let ids = artifact
            .paragraphs
            .iter()
            .map(|p| p.paragraph_id.as_str())
            .collect::<BTreeSet<_>>();
        let source = chapter
            .scenes
            .iter()
            .flat_map(|scene| &scene.paragraphs)
            .filter(|p| p.id == paragraph_id && p.source.heading_level.is_none())
            .count();
        let same_source = chapter
            .scenes
            .iter()
            .flat_map(|scene| &scene.paragraphs)
            .map(|p| p.id.as_str())
            .collect::<BTreeSet<_>>()
            == ids
            && ids.len() == artifact.paragraphs.len();
        if !matches!(
            chapter.source.format,
            DocumentFormat::Txt | DocumentFormat::Markdown | DocumentFormat::Docx
        ) || source != 1
            || !same_source
        {
            return Err(ApplicationError::InvalidProject(
                "only a source-mapped prose paragraph from text, Markdown or Word can be split"
                    .into(),
            ));
        }
        if publication_parts(new_text).is_none() {
            return Err(ApplicationError::InvalidProject(
                "use exactly one blank line between two nonempty parts, or turn off split output"
                    .into(),
            ));
        }
    }
    let previous = paragraph.translated.clone();
    let split_change =
        (split != paragraph.publication_split).then_some(super::models::PublicationSplitChange {
            previous: paragraph.publication_split,
            new: split,
        });
    if previous == new_text && split_change.is_none() {
        return Err(ApplicationError::Internal(
            "new text is identical to the current translation".to_string(),
        ));
    }
    let revision_id = if split_change.is_some() {
        content_fingerprint(format!(
            "publication-split\0{chapter_index}\0{paragraph_id}\0{}\0{split}\0{previous}\0{new_text}",
            paragraph.revisions.len()
        ).as_bytes())
    } else {
        content_fingerprint(
            format!("{chapter_index}\0{paragraph_id}\0{previous}\0{new_text}").as_bytes(),
        )
    };
    let revision = TranslationRevision {
        revision_id,
        paragraph_id: paragraph_id.to_string(),
        previous: previous.clone(),
        new: new_text.to_string(),
        publication_split_change: split_change,
        origin: "manual".to_string(),
        reviewer: reviewer.map(ToString::to_string),
        timestamp: Utc::now(),
    };
    let paragraph = &mut artifact.paragraphs[index];
    paragraph.publication_split = split;
    paragraph.translated = new_text.to_string();
    paragraph.origin = "manual".to_string();
    paragraph.revisions.push(revision.clone());
    Ok(revision)
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

pub fn export_translation(
    layout: &ProjectLayout,
    sink: &mut dyn ProjectEventSink,
) -> Result<super::models::ExportRecord, ApplicationError> {
    export_translation_as(layout, "docx", sink)
}

fn validate_export_readiness(
    layout: &ProjectLayout,
    manifest: &super::models::ProjectFile,
    manuscript: &document_engine::Manuscript,
) -> Result<(), ApplicationError> {
    let source = manifest.source.as_ref().ok_or_else(|| {
        ApplicationError::ExportUnavailable("project has no imported source".to_string())
    })?;
    let progress = load_progress(layout)?.ok_or_else(|| {
        ApplicationError::ExportUnavailable(
            "translation has no persisted progress; complete the current translation plan before export"
                .to_string(),
        )
    })?;
    if progress.state != TranslationState::Completed
        || progress.completed_chapters != manuscript.chapters.len()
        || progress.completed_chapters != progress.total_chapters
        || progress.completed_paragraphs != progress.total_paragraphs
    {
        return Err(ApplicationError::ExportUnavailable(
            "translation is not complete for the current plan; resume translation before export"
                .to_string(),
        ));
    }
    if progress.source_fingerprint != source.fingerprint {
        return Err(ApplicationError::ExportUnavailable(
            "translation progress belongs to a different source fingerprint; reimport/retranslate before export"
                .to_string(),
        ));
    }
    if progress.translation_plan_fingerprint.trim().is_empty() {
        return Err(ApplicationError::ExportUnavailable(
            "translation progress predates plan-safe checkpoints; resume/retranslate before export"
                .to_string(),
        ));
    }

    for chapter in &manuscript.chapters {
        let stem = chapter_stem(&chapter.title, chapter.index);
        let artifact = load_chapter_artifact(layout, &stem)?.ok_or_else(|| {
            ApplicationError::ExportUnavailable(format!(
                "chapter {} is not translated yet",
                chapter.index + 1
            ))
        })?;
        let expected_source = content_fingerprint(chapter.content.as_bytes());
        if artifact.source_fingerprint != expected_source {
            return Err(ApplicationError::ExportUnavailable(format!(
                "chapter {} translation belongs to stale source text; resume/retranslate it before export",
                chapter.index + 1
            )));
        }
        if artifact.translation_plan_fingerprint != progress.translation_plan_fingerprint {
            return Err(ApplicationError::ExportUnavailable(format!(
                "chapter {} belongs to a different or legacy translation plan; resume/retranslate it before export",
                chapter.index + 1
            )));
        }
    }

    Ok(())
}

pub(super) fn load_publication_manuscript(
    layout: &ProjectLayout,
    manifest: &super::models::ProjectFile,
) -> Result<document_engine::Manuscript, ApplicationError> {
    let manuscript = load_manuscript(layout)?;
    if manuscript.chapters.is_empty() {
        return Err(ApplicationError::ExportUnavailable(
            "no chapters to export".to_string(),
        ));
    }
    validate_export_readiness(layout, manifest, &manuscript)?;
    // Metadata, inline roles, and publication structure can change without
    // changing any translated chapter's text fingerprint. The actual source
    // copy is part of the publication basis for every format.
    let stored = if manuscript.source.format == DocumentFormat::Epub {
        "EPUB"
    } else {
        "source file"
    };
    let expected = manifest
        .source
        .as_ref()
        .map(|record| record.fingerprint.as_str());
    let fingerprint = fs::File::open(&manuscript.source.path)
        .and_then(content_fingerprint_reader)
        .map_err(|error| {
            ApplicationError::ExportUnavailable(format!(
                "could not verify the stored {stored}: {error}"
            ))
        })?;
    if expected != Some(fingerprint.as_str()) {
        return Err(ApplicationError::ExportUnavailable(format!(
            "the stored {stored} no longer matches the imported copy; restore its original copy or reimport before publishing"
        )));
    }
    Ok(manuscript)
}

pub fn render_book_preview_html(
    layout: &ProjectLayout,
    profile: Option<document_engine::BookPrintProfile>,
) -> Result<String, ApplicationError> {
    render_book_preview_html_with_chapter_layout(
        layout,
        profile,
        document_engine::BookChapterLayout::Continuous,
    )
}

pub fn render_book_preview_html_with_chapter_layout(
    layout: &ProjectLayout,
    profile: Option<document_engine::BookPrintProfile>,
    chapter_layout: document_engine::BookChapterLayout,
) -> Result<String, ApplicationError> {
    render_book_preview_html_with_options(
        layout,
        document_engine::BookHtmlOptions {
            print_profile: profile,
            chapter_layout,
            ..document_engine::BookHtmlOptions::default()
        },
    )
}

pub(super) fn render_book_preview_html_with_options(
    layout: &ProjectLayout,
    options: document_engine::BookHtmlOptions,
) -> Result<String, ApplicationError> {
    let manifest = super::project::load_manifest(layout)?;
    let manuscript = load_publication_manuscript(layout, &manifest)?;
    let mut book = load_translated_book_ir(layout, &manuscript, &manifest)?;
    let mut prelabelled = BTreeSet::new();
    if options.print_profile.is_none() && manuscript.source.format == DocumentFormat::Docx {
        prelabelled = bind_recovered_word_endnotes(&mut book, &manuscript, false);
    }
    let figures = read_verified_publication_figures(&manuscript, &manifest)?;
    document_engine::book_html::render_persian_book_html_with_prelabelled_endnotes(
        &book,
        options,
        &figures.figures,
        &prelabelled,
    )
    .map_err(|error| ApplicationError::ExportUnavailable(format!("HTML preview failed: {error:?}")))
}

/// Derive navigation only from the positively identified Word ID pair. Never
/// infer association from adjacent text, repeated ordinals, or a button title.
fn bind_recovered_word_endnotes(
    book: &mut document_engine::BookIr,
    manuscript: &document_engine::Manuscript,
    automatic_only: bool,
) -> BTreeSet<String> {
    use document_engine::{BookBlock, BookNoteReference};
    let mut targets = BTreeMap::<&str, Option<&str>>::new();
    for p in manuscript.translation_units().filter(|p| {
        p.source.docx_endnote && p.source.resource.as_deref() == Some("word/endnotes.xml")
    }) {
        if let Some(id) = p.source.block_id.as_deref() {
            targets
                .entry(id)
                .and_modify(|p| *p = None)
                .or_insert(Some(&p.id));
        }
    }
    if targets.is_empty() {
        return BTreeSet::new();
    }
    let paragraphs = book
        .blocks
        .iter()
        .filter_map(|block| match block {
            BookBlock::Paragraph(p) => Some((p.id.as_str(), p)),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let mut proposed = Vec::new();
    for p in manuscript.translation_units().filter(|p| {
        p.source.resource.as_deref() == Some("word/document.xml")
            && !p.source.docx_native_endnote_marks.is_empty()
    }) {
        let Some(rendered) = paragraphs.get(p.id.as_str()) else {
            continue;
        };
        let text = rendered
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect::<String>();
        if text != p.original_text
            || paragraphs.contains_key(format!("{}:publication-part-2", p.id).as_str())
        {
            continue;
        }
        for mark in &p.source.docx_native_endnote_marks {
            if !mark.automatic_endnote
                && (automatic_only
                    || text
                        .get(mark.end..)
                        .is_some_and(|tail| tail.starts_with(&mark.label)))
            {
                // Some Word-compatible apps repeat a custom mark after
                // resave. An authored identical number is also possible:
                // leave words alone and do not manufacture a link.
                continue;
            }
            let key = format!("word-endnote-{}", mark.id);
            let Some(Some(target)) = targets.get(key.as_str()) else {
                continue;
            };
            let Some(body) = paragraphs.get(target) else {
                continue;
            };
            let text_body = body
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>();
            if paragraphs.contains_key(format!("{target}:publication-part-2").as_str())
                || text.get(mark.start..mark.end) != Some(mark.label.as_str())
                || !text_body
                    .strip_prefix(&format!("{}. ", mark.label))
                    .is_some_and(|body| !body.trim().is_empty())
            {
                continue;
            }
            proposed.push(BookNoteReference {
                source_block_id: p.id.clone(),
                target_block_id: (*target).to_owned(),
                span: InlineSpan {
                    start: mark.start,
                    end: mark.end,
                },
                label: mark.label.clone(),
                endnote: true,
                separate_resource: true,
                return_span: None,
            });
        }
    }
    if proposed.is_empty() {
        return BTreeSet::new();
    }
    let previous = book.note_references.clone();
    if book
        .set_verified_note_references(previous.iter().chain(&proposed).cloned().collect())
        .is_err()
        || !previous
            .iter()
            .all(|note| book.note_references.contains(note))
    {
        book.note_references = previous;
        return BTreeSet::new();
    }
    proposed
        .into_iter()
        .filter(|note| book.note_references.contains(note))
        .map(|note| note.target_block_id)
        .collect()
}

fn read_verified_publication_figures(
    manuscript: &document_engine::Manuscript,
    manifest: &super::models::ProjectFile,
) -> Result<document_engine::epub_figures::FigureReadReport, ApplicationError> {
    use document_engine::epub_figures::{
        read_preview_figure_report, FigureCaption, FigureReadReport, MAX_PREVIEW_EPUB_BYTES,
    };
    use std::io::Read as _;
    const MAX_SOURCE: u64 = MAX_PREVIEW_EPUB_BYTES as u64;
    let mut captions = Vec::new();
    let mut word_captions = Vec::new();
    match manuscript.source.format {
        DocumentFormat::Epub => {
            captions = manuscript
                .translation_units()
                .filter_map(|unit| {
                    if unit.source.epub_caption_dom_path.is_empty() {
                        return None;
                    }
                    Some(FigureCaption {
                        id: &unit.id,
                        resource: unit.source.resource.as_deref()?,
                        dom_path: &unit.source.epub_caption_dom_path,
                        marked_source: &unit.original_text,
                    })
                })
                .take(256)
                .collect();
        }
        DocumentFormat::Docx => {
            word_captions = manuscript
                .translation_units()
                .filter(|unit| unit.source.docx_figure_caption)
                .filter_map(|u| Some((u.source.paragraph?, u.id.as_str())))
                .take(24)
                .collect();
        }
        _ => return Ok(FigureReadReport::default()),
    }
    if captions.is_empty() && word_captions.is_empty() {
        return Ok(FigureReadReport::default());
    }
    let file = fs::File::open(&manuscript.source.path)?;
    if file.metadata()?.len() > MAX_SOURCE {
        return Ok(FigureReadReport::default());
    }
    let mut snapshot = Vec::new();
    file.take(MAX_SOURCE + 1).read_to_end(&mut snapshot)?;
    if snapshot.len() as u64 > MAX_SOURCE {
        return Ok(FigureReadReport::default());
    }
    // Parse the same bytes whose fingerprint was verified, not a second
    // path lookup. Companion assets are never loaded outside this EPUB.
    let expected = manifest
        .source
        .as_ref()
        .map(|record| record.fingerprint.as_str());
    if expected != Some(content_fingerprint(&snapshot).as_str()) {
        return Err(ApplicationError::ExportUnavailable(
            "the stored source no longer matches the imported copy; restore its original copy or reimport before publishing".into(),
        ));
    }
    if manuscript.source.format == DocumentFormat::Epub {
        Ok(read_preview_figure_report(&snapshot, &captions))
    } else {
        Ok(FigureReadReport {
            figures: document_engine::docx::read_preview_figures(&snapshot, &word_captions),
            ..FigureReadReport::default()
        })
    }
}

pub fn export_translation_as(
    layout: &ProjectLayout,
    format: &str,
    sink: &mut dyn ProjectEventSink,
) -> Result<super::models::ExportRecord, ApplicationError> {
    export_publication(layout, format, false, sink)
}

pub(crate) fn export_translation_with_word_contents(
    layout: &ProjectLayout,
    sink: &mut dyn ProjectEventSink,
) -> Result<super::models::ExportRecord, ApplicationError> {
    export_publication(layout, "docx", true, sink)
}

fn export_publication(
    layout: &ProjectLayout,
    format: &str,
    with_word_contents: bool,
    sink: &mut dyn ProjectEventSink,
) -> Result<super::models::ExportRecord, ApplicationError> {
    let manifest = super::project::load_manifest(layout)?;
    let project_id = manifest.project_id.clone();
    let manuscript = load_publication_manuscript(layout, &manifest)?;

    emit_and_history(
        layout,
        &project_id,
        sink,
        None,
        ProjectEvent::ExportStarted {
            project_id: project_id.clone(),
        },
    );

    let normalized = format.trim().to_ascii_lowercase();
    let basename = match (normalized.as_str(), with_word_contents) {
        ("docx", false) => "manuscript.docx",
        ("docx", true) => "manuscript-with-contents.docx",
        ("epub", _) => "manuscript.epub",
        ("epub-vazirmatn", _) => "manuscript-vazirmatn.epub",
        (other, _) => {
            return Err(ApplicationError::ExportUnavailable(format!(
                "unsupported export format '{other}'; expected docx, epub, or epub-vazirmatn"
            )))
        }
    };
    let mut native_word_notes = false;
    let mut native_word_endnotes = false;
    let mut epub_figures_omitted = 0;
    let (relative_path, content) = super::publication_file::write_publication_file(
        &layout.export_dir,
        basename,
        |candidate| match normalized.as_str() {
            "docx" => {
                (
                    native_word_notes,
                    native_word_endnotes,
                    epub_figures_omitted,
                ) = export_docx(
                    layout,
                    &manifest,
                    &manuscript,
                    with_word_contents,
                    candidate,
                )?;
                Ok(())
            }
            _ => export_epub(
                layout,
                &manifest,
                &manuscript,
                if normalized == "epub-vazirmatn" {
                    document_engine::BookFontProfile::Vazirmatn
                } else {
                    document_engine::BookFontProfile::System
                },
                candidate,
            ),
        },
    )?;
    let record = super::models::ExportRecord {
        format: if normalized == "docx" { "docx" } else { "epub" }.to_owned(),
        default_path: (relative_path != basename).then(|| basename.to_owned()),
        content: Some(content),
        relative_path,
        chapters: manuscript.chapters.len(),
        created_at: Utc::now(),
        stale: false,
        epub_figures_omitted,
        docx_footnotes_as_text: normalized == "docx"
            && !native_word_notes
            && manuscript
                .translation_units()
                .any(|unit| unit.source.docx_footnote),
        docx_endnotes_as_text: normalized == "docx"
            && !native_word_endnotes
            && manuscript
                .translation_units()
                .any(|unit| unit.source.docx_endnote),
        epub_footnotes_as_text: normalized == "docx"
            && !native_word_notes
            && manuscript
                .translation_units()
                .any(|unit| unit.source.epub_footnote),
    };

    let mut manifest = super::project::load_manifest(layout)?;
    manifest.set_publication(record.clone());
    manifest.updated_at = Utc::now();
    super::project::save_manifest(layout, &manifest)?;

    emit_and_history(
        layout,
        &project_id,
        sink,
        None,
        ProjectEvent::ExportCompleted {
            project_id: project_id.clone(),
            format: record.format.clone(),
        },
    );
    Ok(record)
}

fn load_translated_book_ir(
    layout: &ProjectLayout,
    manuscript: &document_engine::Manuscript,
    manifest: &super::models::ProjectFile,
) -> Result<document_engine::BookIr, ApplicationError> {
    load_translated_book_ir_for_publication(layout, manuscript, manifest, false)
        .map(|(book, _)| book)
}

fn load_translated_book_ir_for_publication(
    layout: &ProjectLayout,
    manuscript: &document_engine::Manuscript,
    manifest: &super::models::ProjectFile,
    require_exact_prose: bool,
) -> Result<(document_engine::BookIr, Option<chrono::DateTime<Utc>>), ApplicationError> {
    let mut latest_revision = None;
    let mut artifacts = Vec::new();
    for chapter in &manuscript.chapters {
        let stem = chapter_stem(&chapter.title, chapter.index);
        let artifact = load_chapter_artifact(layout, &stem)?.ok_or_else(|| {
            ApplicationError::ExportUnavailable(format!(
                "chapter {} is not translated yet",
                chapter.index + 1
            ))
        })?;
        if require_exact_prose {
            let ids = artifact
                .paragraphs
                .iter()
                .map(|p| p.paragraph_id.as_str())
                .collect::<BTreeSet<_>>();
            let source = chapter.scenes.iter().flat_map(|scene| &scene.paragraphs);
            if ids.is_empty()
                || ids.len() != artifact.paragraphs.len()
                || source.clone().count() != ids.len()
                || !source.into_iter().all(|p| ids.contains(p.id.as_str()))
            {
                return Err(ApplicationError::ExportUnavailable(format!(
                    "chapter {} lacks exact source paragraph identities for authored EPUB",
                    chapter.index + 1
                )));
            }
            let revision = artifact
                .title_revisions
                .iter()
                .map(|r| r.timestamp)
                .chain(
                    artifact
                        .paragraphs
                        .iter()
                        .flat_map(|p| p.revisions.iter().map(|r| r.timestamp)),
                )
                .max();
            latest_revision = latest_revision.max(revision);
        }
        artifacts.push(artifact);
    }
    let metadata = manifest
        .publication_metadata
        .as_ref()
        .filter(|_| manuscript.source.format != DocumentFormat::Epub);
    let (source_title, source_author) = if manuscript.source.format == DocumentFormat::Epub {
        document_engine::epub::publication_credit(Path::new(&manuscript.source.path))
    } else {
        (None, None)
    };
    let title = if manuscript.source.format == DocumentFormat::Epub {
        // Presentation matches the complete original package credit without
        // changing parser identity or moving existing translation checkpoints.
        source_title.as_deref().unwrap_or(&manuscript.book.title)
    } else {
        metadata
            .and_then(|m| m.title.as_deref())
            .unwrap_or(&manifest.name)
    };
    let mut translated = translated_manuscript_for_book_ir(manuscript, &artifacts, title)?;
    if let Some(author) = source_author.or_else(|| metadata.and_then(|m| m.author.clone())) {
        translated.manuscript.book.author = Some(author);
    }
    latest_revision = latest_revision.max(metadata.map(|m| m.edited_at));
    document_engine::manuscript_to_book_ir_with_script_spans(
        &translated.manuscript,
        &translated.strong_spans,
        &translated.em_spans,
        &translated.sup_spans,
        &translated.sub_spans,
    )
    .map_err(|error| {
        ApplicationError::ExportUnavailable(format!("could not build canonical Book IR: {error:?}"))
    })
    .and_then(|mut book| {
        let expected = translated
            .note_references
            .iter()
            .filter(|r| r.separate_resource)
            .count();
        book.set_verified_note_references(translated.note_references)
            .map_err(|error| {
                ApplicationError::ExportUnavailable(format!("could not bind book notes: {error:?}"))
            })?;
        if manuscript.source.format == DocumentFormat::Docx
            && book
                .note_references
                .iter()
                .filter(|r| r.separate_resource)
                .count()
                != expected
        {
            return Err(unverified_word_note_links());
        }
        if manuscript.source.format == DocumentFormat::Docx {
            // Require a complete collection of source-owned placements before
            // carrying a non-default position into a regenerated Word story.
            let original = manuscript
                .translation_units()
                .flat_map(|p| &p.source.docx_native_footnote_marks)
                .collect::<Vec<_>>();
            let bound = book
                .note_references
                .iter()
                .filter(|r| !r.endnote && !r.separate_resource)
                .count();
            book.docx_footnote_placement = original
                .first()
                .and_then(|m| m.footnote_placement)
                .filter(|&position| {
                    original.len() == bound
                        && original
                            .iter()
                            .all(|m| m.footnote_placement == Some(position))
                });
        }
        Ok((book, latest_revision))
    })
}

fn export_docx(
    layout: &ProjectLayout,
    manifest: &super::models::ProjectFile,
    manuscript: &document_engine::Manuscript,
    with_contents: bool,
    output: &Path,
) -> Result<(bool, bool, usize), ApplicationError> {
    let book = load_translated_book_ir(layout, manuscript, manifest)?;
    let total = manuscript
        .translation_units()
        .filter(|p| p.source.epub_footnote || p.source.docx_footnote)
        .count();
    // A verified separate Notes chapter stays intact. Only omit its exact
    // resolved note bodies from the native candidate count. An unverified
    // remaining footnote still prevents a partially verified native story.
    let separate = book
        .note_references
        .iter()
        .filter(|note| !note.endnote && note.separate_resource)
        .count();
    let expected = total.checked_sub(separate).unwrap_or(total);
    let images = read_verified_publication_figures(manuscript, manifest)?;
    if manuscript.source.format == DocumentFormat::Docx
        && total == expected
        && book
            .note_references
            .iter()
            .all(|note| !note.endnote && !note.separate_resource)
        && images.figures.is_empty()
        && try_export_native_word_endnotes(output, &book, manuscript, with_contents, total)?
    {
        return Ok((total > 0, true, images.omitted_local_images));
    }
    let safe_navigation = if total == 0 {
        bind_custom_word_endnote_fallback(&book, manuscript)
    } else {
        None
    };
    let native = document_engine::export_book_ir_persian_docx_with_verified_assets(
        output,
        safe_navigation.as_ref().unwrap_or(&book),
        with_contents,
        expected,
        &images.figures,
    )
    .map_err(|error| ApplicationError::ExportUnavailable(format!("DOCX export failed: {error}")))?;
    let in_flow_count = book
        .note_references
        .iter()
        .filter(|r| r.separate_resource)
        .count();
    if manuscript.source.format == DocumentFormat::Docx && in_flow_count > 0 {
        // Output is a private staged file. Refuse rather than publish an
        // edition that cannot reopen with every promised reciprocal link.
        let reopened =
            document_engine::ingest_file(output).map_err(|_| unverified_word_note_links())?;
        let verified = reopened
            .translation_units()
            .flat_map(|p| &p.source.docx_local_note_anchors)
            .count();
        if verified != in_flow_count * 2 {
            return Err(unverified_word_note_links());
        }
    }
    Ok((native && separate == 0, false, images.omitted_local_images))
}

/// Custom native marks can duplicate when a writing app reopens DOCX.
/// Keep the text in its existing section and add only verified forward
/// links. Do not mix this one-way view with any previous local link graph.
fn bind_custom_word_endnote_fallback(
    book: &document_engine::BookIr,
    manuscript: &document_engine::Manuscript,
) -> Option<document_engine::BookIr> {
    if manuscript.source.format != DocumentFormat::Docx
        || !book.note_references.is_empty()
        || !manuscript
            .translation_units()
            .flat_map(|p| &p.source.docx_native_endnote_marks)
            .any(|mark| !mark.automatic_endnote)
    {
        return None;
    }
    let count = manuscript
        .translation_units()
        .filter(|p| p.source.docx_endnote)
        .count();
    let mut edition = book.clone();
    let verified = bind_recovered_word_endnotes(&mut edition, manuscript, false);
    (count > 0 && verified.len() == count).then_some(edition)
}

/// Only a complete, unchanged auto-numbered source story may switch from
/// the visible fallback into native Word endnotes.
fn try_export_native_word_endnotes(
    output: &Path,
    book: &document_engine::BookIr,
    manuscript: &document_engine::Manuscript,
    with_contents: bool,
    footnotes: usize,
) -> Result<bool, ApplicationError> {
    let Some(chapter) = manuscript.chapters.last().filter(|chapter| {
        chapter.source.resource.as_deref() == Some("word/endnotes.xml")
            && chapter.source.block_id.as_deref() == Some("word-endnotes-section")
    }) else {
        return Ok(false);
    };
    let count = manuscript
        .translation_units()
        .filter(|p| p.source.docx_endnote)
        .count();
    let mut edition = book.clone();
    let verified = bind_recovered_word_endnotes(&mut edition, manuscript, true);
    if count == 0 || verified.len() != count {
        return Ok(false);
    }
    let rendered = edition
        .blocks
        .iter()
        .filter_map(|block| match block {
            document_engine::BookBlock::Paragraph(p) if verified.contains(p.id.as_str()) => Some((
                p.id.as_str(),
                p.runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            )),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let mut layouts = BTreeMap::new();
    for source in manuscript
        .translation_units()
        .filter(|p| p.source.docx_endnote)
    {
        let Some(target) = rendered.get(source.id.as_str()) else {
            return Ok(false);
        };
        if source.original_text.contains("\n\n") || target.contains("\n\n") {
            let Some(layout) = &source.source.docx_native_endnote_paragraph_breaks else {
                // An older projection did not distinguish true paragraphs
                // from adjacent soft breaks. Keep this note visible.
                return Ok(false);
            };
            if note_break_signature(&source.original_text) != note_break_signature(target) {
                return Ok(false);
            }
            layouts.insert(source.id.clone(), layout.clone());
        }
    }
    if !document_engine::export::export_recovered_word_note_stories(
        output,
        &edition,
        with_contents,
        &document_engine::primary_heading_block_id(&chapter.id),
        footnotes,
        &layouts,
    )
    .map_err(|error| ApplicationError::ExportUnavailable(format!("DOCX export failed: {error}")))?
    {
        return Ok(false);
    }
    let reopen_error = || {
        ApplicationError::ExportUnavailable(
            "The staged Word copy could not reopen with all native endnotes.".into(),
        )
    };
    let reopened = document_engine::ingest_file(output).map_err(|_| reopen_error())?;
    if reopened
        .translation_units()
        .filter(|p| p.source.docx_endnote)
        .count()
        != count
        || reopened
            .translation_units()
            .flat_map(|p| &p.source.docx_native_endnote_marks)
            .filter(|note| note.automatic_endnote)
            .count()
            != count
        || reopened
            .translation_units()
            .filter(|p| p.source.docx_footnote)
            .count()
            != footnotes
        || reopened
            .translation_units()
            .map(|p| p.source.docx_native_footnote_marks.len())
            .sum::<usize>()
            != footnotes
    {
        return Err(reopen_error());
    }
    Ok(true)
}

fn export_epub(
    layout: &ProjectLayout,
    manifest: &super::models::ProjectFile,
    manuscript: &document_engine::Manuscript,
    font_profile: document_engine::BookFontProfile,
    output: &Path,
) -> Result<(), ApplicationError> {
    let source = manifest.source.as_ref().ok_or_else(|| {
        ApplicationError::ExportUnavailable("project has no imported source".to_string())
    })?;
    if source.format.eq_ignore_ascii_case("txt") && manuscript.source.format == DocumentFormat::Txt
    {
        return export_authored_text_epub(layout, manifest, manuscript, font_profile, output);
    }
    if (source.format.eq_ignore_ascii_case("md") || source.format.eq_ignore_ascii_case("markdown"))
        && manuscript.source.format == DocumentFormat::Markdown
    {
        use std::io::Read as _;
        const MAX_MARKDOWN_BYTES: u64 = 8 * 1024 * 1024;
        let mut bytes = Vec::new();
        fs::File::open(&manuscript.source.path)?
            .take(MAX_MARKDOWN_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MARKDOWN_BYTES {
            return Err(ApplicationError::ExportUnavailable(
                "the Markdown prose edition supports sources up to 8 MiB".into(),
            ));
        }
        if content_fingerprint(&bytes) != source.fingerprint {
            return Err(ApplicationError::ExportUnavailable(
                "the stored Markdown no longer matches the imported copy; restore it or reimport before publishing".into(),
            ));
        }
        document_engine::verify_markdown_prose_for_epub(&bytes, manuscript)
            .map_err(|error| ApplicationError::ExportUnavailable(error.to_string()))?;
        return export_authored_text_epub(layout, manifest, manuscript, font_profile, output);
    }
    if font_profile != document_engine::BookFontProfile::System {
        return Err(ApplicationError::ExportUnavailable(
            "the Vazirmatn EPUB edition requires plain TXT or verified prose Markdown; use plain EPUB export to preserve an imported package"
                .into(),
        ));
    }
    if !source.format.eq_ignore_ascii_case("epub") {
        return Err(ApplicationError::ExportUnavailable(
            "EPUB export requires an EPUB source for structure-preserving round trip or TXT or verified Markdown for authored Persian prose"
                .to_string(),
        ));
    }

    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut revised_headings = Vec::new();
    for chapter in &manuscript.chapters {
        let stem = chapter_stem(&chapter.title, chapter.index);
        let artifact = load_chapter_artifact(layout, &stem)?.ok_or_else(|| {
            ApplicationError::ExportUnavailable(format!(
                "chapter {} is not translated yet",
                chapter.index + 1
            ))
        })?;
        if !epub_artifact_has_provenance(chapter, &artifact) {
            return Err(ApplicationError::ExportUnavailable(format!(
                "chapter {} lacks exact EPUB block provenance; resume/retranslate it before EPUB export",
                chapter.index + 1
            )));
        }
        if let Some(block_id) = chapter.source.block_id.as_ref() {
            let translated_title = artifact.translated_title.as_ref().ok_or_else(|| {
                ApplicationError::ExportUnavailable(format!(
                    "chapter {} has a source heading block but no translated heading",
                    chapter.index + 1
                ))
            })?;
            grouped
                .entry(block_id.clone())
                .or_default()
                .push(translated_title.clone());
            if !artifact.title_revisions.is_empty() {
                revised_headings.push(block_id.clone());
            }
        }
        for source_paragraph in chapter
            .scenes
            .iter()
            .flat_map(|scene| scene.paragraphs.iter())
        {
            let block_id = source_paragraph.source.block_id.as_ref().ok_or_else(|| {
                ApplicationError::ExportUnavailable(format!(
                    "paragraph '{}' has no EPUB block provenance",
                    source_paragraph.id
                ))
            })?;
            let translated = artifact
                .paragraphs
                .iter()
                .find(|paragraph| paragraph.paragraph_id == source_paragraph.id)
                .ok_or_else(|| {
                    ApplicationError::ExportUnavailable(format!(
                        "translated paragraph '{}' is missing",
                        source_paragraph.id
                    ))
                })?;
            if translated.source_block_id.as_ref() != Some(block_id) {
                return Err(ApplicationError::ExportUnavailable(format!(
                    "paragraph '{}' EPUB block provenance does not match its source",
                    source_paragraph.id
                )));
            }
            grouped
                .entry(block_id.clone())
                .or_default()
                .push(translated.translated.clone());
        }
    }

    let translations = grouped
        .into_iter()
        .map(|(block_id, parts)| {
            document_engine::EpubBlockTranslation::new(block_id, parts.join("\n\n"))
        })
        .collect::<Vec<_>>();
    let source_path = layout.root.join(&source.stored_relative_path);
    document_engine::export_translated_epub_with_chapter_labels(
        &source_path,
        output,
        &manifest.target_language,
        &translations,
        &revised_headings,
    )
    .map_err(|error| {
        ApplicationError::ExportUnavailable(format!("EPUB round-trip export failed: {error}"))
    })?;

    Ok(())
}

/// Author the EPUB only after source-specific publication verification.
/// Word layouts and structure-preserving EPUB sources never take this path.
fn export_authored_text_epub(
    layout: &ProjectLayout,
    manifest: &super::models::ProjectFile,
    manuscript: &document_engine::Manuscript,
    font_profile: document_engine::BookFontProfile,
    output: &Path,
) -> Result<(), ApplicationError> {
    let progress = load_progress(layout)?.ok_or_else(|| {
        ApplicationError::ExportUnavailable("authored EPUB needs complete saved translation".into())
    })?;
    if !progress
        .target_language
        .split('-')
        .next()
        .is_some_and(|lang| lang.eq_ignore_ascii_case("fa"))
    {
        return Err(ApplicationError::ExportUnavailable(
            "authored EPUB is only available for Persian translations".into(),
        ));
    }
    let (book, revision) =
        load_translated_book_ir_for_publication(layout, manuscript, manifest, true)?;
    let modified = revision.map_or(progress.updated_at, |date| date.max(progress.updated_at));
    let render = if manuscript.source.format == DocumentFormat::Markdown {
        document_engine::render_persian_prose_markdown_epub
    } else {
        document_engine::render_persian_book_epub_with_font
    };
    let bytes = render(
        &book,
        &modified.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        font_profile,
    )
    .map_err(|error| match error {
        document_engine::DocumentError::MarkdownEpubChapterTooLong => {
            ApplicationError::MarkdownEpubChapterTooLong
        }
        error => ApplicationError::ExportUnavailable(format!("authored EPUB failed: {error}")),
    })?;
    fs::write(output, bytes)?;
    if manuscript.source.format == DocumentFormat::Markdown {
        // This is the private staged file. Reject an unverified heading
        // projection before it becomes an edition or touches prior exports.
        let reopened = document_engine::ingest_file(output).map_err(|_| {
            ApplicationError::ExportUnavailable(
                "the staged Markdown EPUB could not be reopened".into(),
            )
        })?;
        let expected = book.blocks.iter().filter(|block| {
            matches!(block, document_engine::BookBlock::ChapterHeading(h) if h.level == 1)
        }).count();
        if reopened.chapter_count() != expected || reopened.book.title != book.title {
            return Err(ApplicationError::ExportUnavailable(
                "the staged Markdown EPUB did not reopen with the saved title and chapter count; no edition was published".into(),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn load_translation_memory() -> Result<TranslationMemory, ApplicationError> {
    match std::env::var("LITERARY_ENGINE_MEMORY_FILE") {
        Ok(path) if !path.trim().is_empty() => memory_engine::load_translation_memory(&path)
            .map_err(|error| {
                ApplicationError::PersistenceFailure(format!(
                    "failed to load translation memory {path}: {error}"
                ))
            }),
        _ => Ok(TranslationMemory::new()),
    }
}

#[cfg(test)]
mod phase22_provider_tests {
    use super::{
        resolved_openai_model, translated_manuscript_for_book_ir, CHAPTER_ARTIFACT_SCHEMA_VERSION,
    };
    use crate::application::models::{TranslatedChapter, TranslatedParagraph};
    use document_engine::{
        manuscript_to_book_ir, Book, BookBlock, Chapter, DocumentFormat, ImportanceMetadata,
        Manuscript, Paragraph, ProtectedKind, RunProtection, Scene, SourceLocation,
    };
    use std::collections::BTreeMap;

    fn structured_manuscript() -> Manuscript {
        let source = SourceLocation::new("source.md", DocumentFormat::Markdown);
        Manuscript {
            book: Book {
                id: "book-1".to_string(),
                title: "Source title".to_string(),
                author: Some("Author".to_string()),
                language: Some("en".to_string()),
                metadata: BTreeMap::new(),
            },
            chapters: vec![Chapter {
                id: "chapter-1".to_string(),
                title: "Chapter one".to_string(),
                order: 1,
                index: 0,
                content: "Source paragraph.".to_string(),
                scenes: vec![Scene {
                    id: "scene-1".to_string(),
                    chapter_id: "chapter-1".to_string(),
                    order: 1,
                    text: "Source paragraph.".to_string(),
                    importance: ImportanceMetadata::default(),
                    paragraphs: vec![Paragraph {
                        id: "paragraph-1".to_string(),
                        scene_id: "scene-1".to_string(),
                        original_text: "Source paragraph.".to_string(),
                        position: 0,
                        source: source.clone(),
                    }],
                    source: source.clone(),
                }],
                source: source.clone(),
            }],
            source,
        }
    }

    fn artifact(paragraphs: Vec<TranslatedParagraph>) -> TranslatedChapter {
        TranslatedChapter {
            schema_version: CHAPTER_ARTIFACT_SCHEMA_VERSION,
            chapter_index: 0,
            chapter_id: "chapter-1".to_string(),
            title: "Chapter one".to_string(),
            source_fingerprint: "source".to_string(),
            context_fingerprint: "context".to_string(),
            translation_plan_fingerprint: "plan".to_string(),
            style_profile: "literary".to_string(),
            title_source_block_id: None,
            translated_title: Some("فصل یک".to_string()),
            title_revisions: Vec::new(),
            paragraphs,
            quality_stale: false,
        }
    }

    #[test]
    fn explicit_model_overrides_environment_model() {
        assert_eq!(
            resolved_openai_model(Some("gpt-explicit"), Some("gpt-environment")),
            "gpt-explicit"
        );
    }

    #[test]
    fn environment_model_is_fallback_only() {
        assert_eq!(
            resolved_openai_model(None, Some("gpt-environment")),
            "gpt-environment"
        );
        assert_eq!(resolved_openai_model(Some("   "), None), "gpt-5.6");
    }

    #[test]
    fn docx_boundary_preserves_stable_ids_and_protected_translated_tokens() {
        let translated_text = "او به https://OpenAI.com رفت\u{200c}وآمد کرد.";
        let artifacts = vec![artifact(vec![TranslatedParagraph {
            paragraph_id: "paragraph-1".to_string(),
            source: "Source paragraph.".to_string(),
            source_block_id: None,
            translated: translated_text.to_string(),
            publication_split: false,
            origin: "provider".to_string(),
            revisions: Vec::new(),
        }])];

        let translated =
            translated_manuscript_for_book_ir(&structured_manuscript(), &artifacts, "کتاب")
                .unwrap()
                .manuscript;
        assert_eq!(translated.book.language.as_deref(), Some("fa-IR"));
        assert_eq!(
            translated.chapters[0].scenes[0].paragraphs[0].id,
            "paragraph-1"
        );
        assert_eq!(
            translated.chapters[0].scenes[0].paragraphs[0].original_text,
            translated_text
        );

        let book = manuscript_to_book_ir(&translated).unwrap();
        let paragraph = book
            .blocks
            .iter()
            .find_map(|block| match block {
                BookBlock::Paragraph(paragraph) if paragraph.id == "paragraph-1" => Some(paragraph),
                _ => None,
            })
            .expect("translated paragraph should retain its stable ID");
        assert_eq!(
            paragraph
                .runs
                .iter()
                .map(|run| run.text.as_str())
                .collect::<String>(),
            translated_text
        );
        assert!(paragraph.runs.iter().any(|run| {
            run.text == "https://OpenAI.com"
                && run.protection == RunProtection::Protected(ProtectedKind::Url)
        }));
    }

    #[test]
    fn marked_epub_cannot_publish_with_bad_tokens_or_lost_provenance() {
        let mut manuscript = structured_manuscript();
        let chapter = &mut manuscript.chapters[0];
        let paragraph = &mut chapter.scenes[0].paragraphs[0];
        paragraph.source.format = DocumentFormat::Epub;
        paragraph.source.block_id = Some("epub-paragraph".to_owned());
        paragraph.original_text = "A <m1>source emphasis</m1>.".to_owned();

        let mut artifacts = vec![artifact(vec![TranslatedParagraph {
            paragraph_id: paragraph.id.clone(),
            source: paragraph.original_text.clone(),
            source_block_id: paragraph.source.block_id.clone(),
            translated: "متن بدون نشانگر.".to_owned(),
            publication_split: false,
            origin: "provider".to_owned(),
            revisions: Vec::new(),
        }])];
        let project_book = |artifacts: &[TranslatedChapter]| {
            translated_manuscript_for_book_ir(&manuscript, artifacts, "کتاب")
        };
        assert!(project_book(&artifacts)
            .unwrap_err()
            .to_string()
            .contains("conflicting EPUB inline markers"));
        artifacts[0].paragraphs[0].translated = "متن <m1>تأکیدی</m1>.".to_owned();
        assert_eq!(
            project_book(&artifacts).unwrap().manuscript.chapters[0].content,
            "متن تأکیدی."
        );
        artifacts[0].paragraphs[0].source_block_id = None;
        assert!(project_book(&artifacts)
            .unwrap_err()
            .to_string()
            .contains("lacks EPUB block provenance"));
    }

    #[test]
    fn docx_boundary_flattens_unaligned_artifacts_without_dropping_text() {
        let artifacts = vec![artifact(vec![
            TranslatedParagraph {
                paragraph_id: "aggregate-a".to_string(),
                source: "Source paragraph.".to_string(),
                source_block_id: None,
                translated: "بند اول".to_string(),
                publication_split: false,
                origin: "provider".to_string(),
                revisions: Vec::new(),
            },
            TranslatedParagraph {
                paragraph_id: "aggregate-b".to_string(),
                source: String::new(),
                source_block_id: None,
                translated: "بند دوم".to_string(),
                publication_split: false,
                origin: "manual".to_string(),
                revisions: Vec::new(),
            },
        ])];

        let translated =
            translated_manuscript_for_book_ir(&structured_manuscript(), &artifacts, "کتاب")
                .unwrap()
                .manuscript;
        assert!(translated.chapters[0].scenes.is_empty());
        assert_eq!(translated.chapters[0].content, "بند اول\n\nبند دوم");

        let book = manuscript_to_book_ir(&translated).unwrap();
        let text = book
            .blocks
            .iter()
            .filter_map(|block| match block {
                BookBlock::Paragraph(paragraph) => Some(
                    paragraph
                        .runs
                        .iter()
                        .map(|run| run.text.as_str())
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(text, vec!["بند اول", "بند دوم"]);
    }
}

#[cfg(test)]
mod custom_word_endnote_fallback_tests {
    use super::*;

    #[test]
    fn exact_custom_word_fallback_links_without_changing_text_or_guessing_at_duplicate() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("source.docx");
        std::fs::write(
            &file,
            include_bytes!("../../tests/fixtures/cycle14-word-custom-endnote-fallback.docx"),
        )
        .unwrap();
        let mut source = document_engine::ingest_file(&file).unwrap();
        let book = document_engine::manuscript_to_book_ir(&source).unwrap();
        let linked = bind_custom_word_endnote_fallback(&book, &source).unwrap();
        assert_eq!(book.blocks, linked.blocks);
        assert!(book.note_references.is_empty());
        assert_eq!(linked.note_references.len(), 3);
        let custom = linked
            .note_references
            .iter()
            .find(|r| r.label == "۱۲")
            .unwrap();
        let anchor = source
            .translation_units()
            .find(|p| p.id == custom.source_block_id)
            .unwrap();
        assert!(anchor.original_text[..custom.span.start].contains("شمارهٔ ۱۲ صرفاً در نثر"));
        assert_eq!(
            &anchor.original_text[custom.span.start..custom.span.end],
            "۱۲"
        );
        assert!(linked
            .note_references
            .iter()
            .all(|note| note.return_span.is_none()));
        let same = source
            .chapters
            .iter_mut()
            .flat_map(|c| &mut c.scenes)
            .flat_map(|s| &mut s.paragraphs)
            .find(|p| p.id == custom.source_block_id)
            .unwrap();
        same.original_text.insert_str(custom.span.end, "۱۲");
        let duplicated = document_engine::manuscript_to_book_ir(&source).unwrap();
        assert!(bind_custom_word_endnote_fallback(&duplicated, &source).is_none());
        assert!(duplicated.note_references.is_empty());
    }
}
