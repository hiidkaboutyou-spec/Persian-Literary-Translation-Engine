//! `ApplicationService` — one coherent facade over the application layer.
//!
//! CLI and the future desktop app call this service; they never orchestrate
//! engine crates themselves. Operations are synchronous and file-based; the
//! service holds no mutable shared state, so concurrent callers (tests, a
//! future Tauri backend) are safe as long as they respect project locking.

use super::analysis::{analyze_book, run_advanced_analysis, AdvancedAnalysisSettings};
use super::book_editor::{
    self, BookEditDraft, BookEditorChapter, OfflineBookEdit, OfflineBookEditBundle,
    OfflineBookEditCommit,
};
use super::error::{ApplicationError, ApplicationErrorPayload};
use super::literary_review as literary_review_ops;
use super::models::{
    ApplicationCapabilities, ArtifactState, ExportCopyCheck, HistoryEvent, NextAction,
    ProjectEvent, ProjectEventSink, ProjectSnapshot, ReviewItemSummary, TranslatedChapter,
    TranslationProgress, TranslationRevision, VecEventSink,
};
use super::pilot_audit as pilot_audit_ops;
use super::pilot_review as pilot_review_ops;
use super::project::{
    create_project, load_history, load_manifest, open_project, save_manifest, HistorySink,
    ProjectLayout, ProjectLock,
};
use super::review as review_ops;
use super::snapshot as snapshot_ops;
use super::translation as translation_ops;
use chrono::Utc;
use human_review_workflow::{
    CanonPromotionPlan, ConflictResolution, DecisionAction, ReviewedValue,
};
use std::path::Path;

/// A single opened project: resolved layout. The manifest is re-read from disk
/// on each operation so concurrent processes never see stale in-memory state.
#[derive(Debug, Clone)]
pub struct Project {
    pub layout: ProjectLayout,
}

/// The desktop editor receives the persisted chapter and its source/run
/// generation together, under the same project lock.
#[derive(Debug, serde::Serialize)]
pub struct EditorChapterSnapshot {
    #[serde(flatten)]
    pub chapter: TranslatedChapter,
    pub generation: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub protected_word_note_paragraph_ids: Vec<String>,
}

/// A manual edit based on the text and revision history rendered by an editor.
pub struct CheckedManualEdit<'a> {
    pub chapter_index: usize,
    pub paragraph_id: &'a str,
    pub expected_text: &'a str,
    pub expected_revision_count: usize,
    pub new_text: &'a str,
    pub reviewer: Option<&'a str>,
}

/// Direct chapter save from the current desktop chapter snapshot.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedChapterRevision {
    pub project_id: String,
    pub chapter_index: usize,
    pub chapter_id: String,
    pub source_fingerprint: String,
    pub context_fingerprint: String,
    pub translation_plan_fingerprint: String,
    pub reviewer: Option<String>,
    pub edits: Vec<CheckedChapterParagraph>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedChapterParagraph {
    pub paragraph_id: String,
    pub expected_text: String,
    pub expected_revision_count: usize,
    pub new_text: String,
    /// Absent means keep the existing presentation layout.
    #[serde(default)]
    pub publication_split: Option<bool>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedChapterTitle {
    pub project_id: String,
    pub chapter_index: usize,
    pub chapter_id: String,
    pub source_fingerprint: String,
    pub context_fingerprint: String,
    pub translation_plan_fingerprint: String,
    pub expected_title: String,
    pub expected_revision_count: usize,
    pub new_title: String,
    pub reviewer: Option<String>,
}

/// A mixed chapter save from one rendered snapshot. Both the changed title
/// and changed paragraphs commit together, or neither does.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckedChapterSave {
    pub title: CheckedChapterTitle,
    pub prose: CheckedChapterRevision,
}

#[derive(Debug, serde::Serialize)]
pub struct CheckedChapterSaveCommit {
    pub title_revision_count: usize,
    pub saved_paragraphs: usize,
    pub plain_text_refreshed: bool,
}

impl CheckedChapterTitle {
    fn validate(&self) -> Result<(), ApplicationError> {
        if self.expected_title.len() > 8 * 1024
            || !book_editor::valid_publication_title(&self.new_title)
            || [
                &self.project_id,
                &self.chapter_id,
                &self.source_fingerprint,
                &self.context_fingerprint,
                &self.translation_plan_fingerprint,
            ]
            .iter()
            .any(|field| field.len() > 256)
            || self
                .reviewer
                .as_ref()
                .is_some_and(|name| name.len() > 256 || name.chars().any(char::is_control))
        {
            return Err(ApplicationError::InvalidProject(
                "a title edit must be a nonempty single line of at most 2 KiB with a valid snapshot".into(),
            ));
        }
        Ok(())
    }
}

impl CheckedChapterRevision {
    fn validate(&self) -> Result<(), ApplicationError> {
        const MAX_DRAFT_BYTES: usize = 2 * 1024 * 1024;
        const MAX_PARAGRAPH_BYTES: usize = 256 * 1024;
        let invalid = || {
            ApplicationError::InvalidProject(
                "save between 1 and 64 unique, nonempty paragraphs; each is limited to 256 KiB and the whole request to 2 MiB".into(),
            )
        };
        if self.edits.is_empty()
            || self.edits.len() > 64
            || self.project_id.is_empty()
            || self.chapter_id.is_empty()
            || [
                &self.project_id,
                &self.chapter_id,
                &self.source_fingerprint,
                &self.context_fingerprint,
                &self.translation_plan_fingerprint,
            ]
            .iter()
            .any(|field| field.len() > 256)
            || self
                .reviewer
                .as_ref()
                .is_some_and(|name| name.len() > 256 || name.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut total = 0usize;
        for edit in &self.edits {
            let bytes = edit.new_text.len();
            if edit.paragraph_id.is_empty()
                || edit.paragraph_id.len() > 256
                || !ids.insert(&edit.paragraph_id)
                || edit.expected_text.len() > MAX_PARAGRAPH_BYTES
                || !book_editor::valid_publication_text(&edit.new_text)
            {
                return Err(invalid());
            }
            total += bytes + edit.expected_text.len();
            if total > MAX_DRAFT_BYTES {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

/// Sink that writes every event to project history and forwards to the
/// caller's sink (CLI prints, tests collect).
struct HistoryForwardingSink<'a> {
    history: HistorySink<'a>,
    inner: &'a mut dyn ProjectEventSink,
}

impl ProjectEventSink for HistoryForwardingSink<'_> {
    fn emit(&mut self, event: ProjectEvent) {
        self.history.emit(event.clone());
        self.inner.emit(event);
    }
}

pub struct ApplicationService;

impl ApplicationService {
    pub fn capabilities() -> ApplicationCapabilities {
        ApplicationCapabilities::current()
    }

    pub fn list_supported_providers() -> (Vec<String>, Vec<String>) {
        (
            vec!["auto".to_string(), "echo".to_string(), "openai".to_string()],
            vec!["mock".to_string(), "openai".to_string()],
        )
    }

    /// Validate a provider configuration without exposing secrets. `openai`
    /// requires `OPENAI_API_KEY` in the environment; `echo`/`mock`/`auto`
    /// never require credentials.
    pub fn test_provider_configuration(
        translation_provider: &str,
        analysis_provider: &str,
    ) -> Result<(), ApplicationError> {
        let has_openai_key = std::env::var_os("OPENAI_API_KEY").is_some();
        match translation_provider {
            "echo" | "auto" => {}
            "openai" if has_openai_key => {}
            "openai" => {
                return Err(ApplicationError::ProviderNotConfigured(
                    "OPENAI_API_KEY is not configured".to_string(),
                ))
            }
            other => {
                return Err(ApplicationError::ProviderNotConfigured(format!(
                    "unsupported translation provider '{other}'"
                )))
            }
        }
        match analysis_provider {
            "mock" => {}
            "openai" if has_openai_key => {}
            "openai" => {
                return Err(ApplicationError::ProviderNotConfigured(
                    "OPENAI_API_KEY is not configured".to_string(),
                ))
            }
            other => {
                return Err(ApplicationError::ProviderNotConfigured(format!(
                    "unsupported analysis provider '{other}'"
                )))
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Project lifecycle
    // ------------------------------------------------------------------

    pub fn create_project(
        root: impl Into<std::path::PathBuf>,
        name: impl Into<String>,
        source: Option<&Path>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<Project, ApplicationError> {
        let layout = create_project(root, name, source, sink)?;
        Ok(Project { layout })
    }

    /// Desktop folder pickers select an existing destination. Validate it
    /// before writing project files, without changing CLI create behavior.
    pub fn create_project_in_selected_folder(
        root: impl Into<std::path::PathBuf>,
        name: impl Into<String>,
        source: Option<&Path>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<Project, ApplicationError> {
        let root = root.into();
        if std::fs::read_dir(&root)?.next().transpose()?.is_some() {
            return Err(ApplicationError::ProjectCreateFolderNotEmpty);
        }
        Self::create_project(root, name, source, sink)
    }

    pub fn open_project(root: impl Into<std::path::PathBuf>) -> Result<Project, ApplicationError> {
        let (layout, _manifest) = open_project(root)?;
        Ok(Project { layout })
    }

    pub fn import_book(
        &self,
        project: &Project,
        source_path: &Path,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::SourceRecord, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "import")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        let manuscript = document_engine::ingest_file(source_path).map_err(|error| {
            ApplicationError::ImportFailed(
                source_path.to_path_buf(),
                format!("ingestion failed: {error}"),
            )
        })?;
        let record = super::project::import_source_record(
            &project.layout,
            source_path,
            &manuscript,
            Utc::now(),
        )?;
        let mut manifest = load_manifest(&project.layout)?;
        if manifest
            .source
            .as_ref()
            .is_some_and(|previous| previous.fingerprint != record.fingerprint)
        {
            // Previous files and run checkpoints stay on disk. They no longer
            // describe the newly imported source in the active workbench.
            manifest.translation = None;
            manifest.clear_publications();
        }
        manifest.source = Some(record.clone());
        if manifest.publication_metadata.take().is_some() {
            manifest.clear_publications();
        }
        manifest.updated_at = Utc::now();
        save_manifest(&project.layout, &manifest)?;
        // The history-forwarding sink records this as `source_imported`; no
        // separate append here (would double-record).
        sink.emit(ProjectEvent::ImportCompleted {
            project_id: project_id.clone(),
            chapters: manuscript.chapters.len(),
        });
        Ok(record)
    }

    pub fn snapshot(&self, project: &Project) -> Result<ProjectSnapshot, ApplicationError> {
        let manifest = load_manifest(&project.layout)?;
        snapshot_ops::snapshot(&project.layout, &manifest.project_id)
    }

    /// Explicit local byte comparison of the last copy of each export variant.
    /// This does not read the manuscript or mutate project/export state.
    pub fn verify_export_copies(
        &self,
        project: &Project,
    ) -> Result<Vec<ExportCopyCheck>, ApplicationError> {
        let layout = &project.layout;
        let manifest = load_manifest(layout)?;
        Ok(manifest
            .export
            .iter()
            .chain(manifest.other_exports.values())
            .map(|record| ExportCopyCheck {
                format: record.format.clone(),
                relative_path: record.relative_path.clone(),
                state: super::publication_file::inspect_copy(&layout.export_dir, record, true),
            })
            .collect())
    }

    /// Build a local, text-free whole-book pilot audit. The report contains
    /// only project/chapter/paragraph identifiers and workflow metadata; it
    /// performs no network or model calls.
    pub fn pilot_audit(
        &self,
        project: &Project,
        max_review_targets: Option<usize>,
    ) -> Result<pilot_audit_ops::BookPilotAudit, ApplicationError> {
        pilot_audit_ops::build_pilot_audit(
            &project.layout,
            max_review_targets.unwrap_or(pilot_audit_ops::DEFAULT_MAX_REVIEW_TARGETS),
        )
    }

    /// Summarize current human decisions for the Phase-28 review sample.
    ///
    /// Old records remain append-only audit history and automatically become
    /// stale when their source/translation/plan fingerprints no longer match.
    pub fn pilot_review_summary(
        &self,
        project: &Project,
        max_review_targets: Option<usize>,
    ) -> Result<pilot_review_ops::PilotReviewSummary, ApplicationError> {
        pilot_review_ops::review_summary(
            &project.layout,
            max_review_targets.unwrap_or(pilot_audit_ops::DEFAULT_MAX_REVIEW_TARGETS),
        )
    }

    pub fn record_pilot_review(
        &self,
        project: &Project,
        max_review_targets: Option<usize>,
        target_id: &str,
        submission: pilot_review_ops::PilotReviewSubmission,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<pilot_review_ops::PilotReviewRecord, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "pilot-review")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        let record = pilot_review_ops::record_review(
            &project.layout,
            max_review_targets.unwrap_or(pilot_audit_ops::DEFAULT_MAX_REVIEW_TARGETS),
            target_id,
            submission,
            Utc::now(),
        )?;
        sink.emit(ProjectEvent::PilotReviewRecorded {
            project_id: project_id.clone(),
            target_id: record.target_id.clone(),
            outcome: record.outcome.as_str().to_string(),
        });
        Ok(record)
    }

    // ------------------------------------------------------------------
    // Analysis
    // ------------------------------------------------------------------

    pub fn analyze_book(
        &self,
        project: &Project,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::AnalysisRecord, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "analyze")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        let (_, record) = analyze_book(&project.layout, &mut sink)?;
        Ok(record)
    }

    pub fn run_advanced_analysis(
        &self,
        project: &Project,
        settings: &AdvancedAnalysisSettings,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::AdvancedRecord, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "analyze-advanced")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        run_advanced_analysis(&project.layout, settings, &mut sink)?;
        // Reflect the persisted advanced record.
        let manifest = load_manifest(&project.layout)?;
        manifest.advanced.ok_or_else(|| {
            ApplicationError::AdvancedAnalysisFailed(
                "advanced analysis completed but no record was persisted".to_string(),
            )
        })
    }

    // ------------------------------------------------------------------
    // Review
    // ------------------------------------------------------------------

    pub fn list_review_items(
        &self,
        project: &Project,
        kind_filter: Option<&str>,
        status_filter: Option<&str>,
    ) -> Result<Vec<ReviewItemSummary>, ApplicationError> {
        review_ops::list_review_items(&project.layout, kind_filter, status_filter)
    }

    pub fn get_review_item(
        &self,
        project: &Project,
        id: &str,
    ) -> Result<ReviewItemSummary, ApplicationError> {
        review_ops::get_review_item(&project.layout, id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn decide_review_item(
        &self,
        project: &Project,
        id: &str,
        action: DecisionAction,
        replacement: Option<ReviewedValue>,
        reviewer: &str,
        reason: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<ReviewItemSummary, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "review")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        let summary = review_ops::decide_review_item(
            &project.layout,
            id,
            action,
            replacement,
            reviewer,
            reason,
            Utc::now(),
        )?;
        sink.emit(ProjectEvent::ReviewStateChanged {
            project_id: project_id.clone(),
            item_id: id.to_string(),
        });
        Ok(summary)
    }

    pub fn preview_promotion(
        &self,
        project: &Project,
        selected_ids: &[String],
        resolutions: &[ConflictResolution],
    ) -> Result<CanonPromotionPlan, ApplicationError> {
        review_ops::preview_promotion(&project.layout, selected_ids, resolutions)
    }

    pub fn apply_promotion(
        &self,
        project: &Project,
        plan: &CanonPromotionPlan,
        reviewer: &str,
        reason: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::review::store::PromotionApplyResult, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "promote")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        let result =
            review_ops::apply_promotion(&project.layout, plan, reviewer, reason, Utc::now())?;
        sink.emit(ProjectEvent::CanonPromoted {
            project_id: project_id.clone(),
            item_count: result.applied_item_ids.len(),
        });
        // Refresh the canon fingerprint so translation-staleness tracking is
        // accurate after promotion.
        let mut manifest = load_manifest(&project.layout)?;
        manifest.canon_fingerprint = snapshot_ops::canon_fingerprint(&project.layout)?;
        save_manifest(&project.layout, &manifest)?;
        Ok(result)
    }

    // ------------------------------------------------------------------
    // Character Bible / Glossary
    // ------------------------------------------------------------------

    pub fn list_characters(
        &self,
        project: &Project,
    ) -> Result<Vec<character_engine::CharacterProfile>, ApplicationError> {
        review_ops::list_characters(&project.layout)
    }

    pub fn get_character(
        &self,
        project: &Project,
        name: &str,
    ) -> Result<Option<character_engine::CharacterProfile>, ApplicationError> {
        review_ops::get_character(&project.layout, name)
    }

    pub fn upsert_character(
        &self,
        project: &Project,
        profile: character_engine::CharacterProfile,
        replace_existing: bool,
    ) -> Result<(), ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "canon-edit")?;
        review_ops::upsert_character(&project.layout, profile, replace_existing)?;
        let mut manifest = load_manifest(&project.layout)?;
        manifest.canon_fingerprint = snapshot_ops::canon_fingerprint(&project.layout)?;
        save_manifest(&project.layout, &manifest)
    }

    pub fn list_glossary_entries(
        &self,
        project: &Project,
    ) -> Result<Vec<memory_engine::glossary::GlossaryEntry>, ApplicationError> {
        review_ops::list_glossary_entries(&project.layout)
    }

    pub fn get_glossary_entry(
        &self,
        project: &Project,
        source_term: &str,
    ) -> Result<Option<memory_engine::glossary::GlossaryEntry>, ApplicationError> {
        review_ops::get_glossary_entry(&project.layout, source_term)
    }

    pub fn upsert_glossary_entry(
        &self,
        project: &Project,
        entry: memory_engine::glossary::GlossaryEntry,
        replace_existing: bool,
    ) -> Result<(), ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "canon-edit")?;
        review_ops::upsert_glossary_entry(&project.layout, entry, replace_existing)?;
        let mut manifest = load_manifest(&project.layout)?;
        manifest.canon_fingerprint = snapshot_ops::canon_fingerprint(&project.layout)?;
        save_manifest(&project.layout, &manifest)
    }

    // ------------------------------------------------------------------
    // Phase 19 literary translation review
    // ------------------------------------------------------------------

    pub fn review_translation(
        &self,
        project: &Project,
        settings: &literary_review_ops::LiteraryReviewSettings,
    ) -> Result<literary_review_ops::LiteraryReviewRunSummary, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "literary-review")?;
        literary_review_ops::run_literary_review(&project.layout, settings)
    }

    pub fn get_literary_review(
        &self,
        project: &Project,
        chapter_index: usize,
    ) -> Result<literary_review_ops::LiteraryReviewArtifactView, ApplicationError> {
        literary_review_ops::get_literary_review(&project.layout, chapter_index)
    }

    pub fn accept_literary_review_revision(
        &self,
        project: &Project,
        chapter_index: usize,
        finding_id: &str,
        reviewer: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationRevision, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "literary-review-revision")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        literary_review_ops::accept_literary_review_revision(
            &project.layout,
            chapter_index,
            finding_id,
            reviewer,
            &mut sink,
        )
    }

    // ------------------------------------------------------------------
    // Translation lifecycle
    // ------------------------------------------------------------------

    pub fn start_translation(
        &self,
        project: &Project,
        config: &translation_ops::TranslationConfig,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationProgress, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "translate")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        translation_ops::clear_pause(&project.layout)?;
        translation_ops::run_translation(&project.layout, config, &mut sink, false)
    }

    pub fn resume_translation(
        &self,
        project: &Project,
        config: &translation_ops::TranslationConfig,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationProgress, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "translate")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        translation_ops::clear_pause(&project.layout)?;
        translation_ops::run_translation(&project.layout, config, &mut sink, true)
    }

    pub fn request_pause(&self, project: &Project) -> Result<(), ApplicationError> {
        translation_ops::request_pause(&project.layout)
    }

    pub fn get_progress(&self, project: &Project) -> Result<TranslationProgress, ApplicationError> {
        translation_ops::get_progress(&project.layout)
    }

    pub fn get_translated_chapter(
        &self,
        project: &Project,
        chapter_index: usize,
    ) -> Result<TranslatedChapter, ApplicationError> {
        translation_ops::get_translated_chapter(&project.layout, chapter_index)
    }

    pub fn get_editor_chapter_snapshot(
        &self,
        project: &Project,
        chapter_index: usize,
    ) -> Result<EditorChapterSnapshot, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "operator-chapter-snapshot")?;
        let generation = translation_ops::editor_generation(&project.layout, chapter_index)?;
        let chapter = translation_ops::get_translated_chapter(&project.layout, chapter_index)?;
        let protected_word_note_paragraph_ids = super::analysis::load_manuscript(&project.layout)?
            .chapters
            .get(chapter_index)
            .into_iter()
            .flat_map(|c| &c.scenes)
            .flat_map(|scene| &scene.paragraphs)
            .filter(|p| !p.source.docx_local_note_anchors.is_empty())
            .map(|p| p.id.clone())
            .collect();
        Ok(EditorChapterSnapshot {
            chapter,
            generation,
            protected_word_note_paragraph_ids,
        })
    }

    pub fn get_translated_text(
        &self,
        project: &Project,
        chapter_index: usize,
    ) -> Result<String, ApplicationError> {
        translation_ops::get_translated_text(&project.layout, chapter_index)
    }

    pub fn apply_manual_translation_edit(
        &self,
        project: &Project,
        chapter_index: usize,
        paragraph_id: &str,
        new_text: &str,
        reviewer: Option<&str>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationRevision, ApplicationError> {
        Self::with_manual_edit_lock(project, sink, |sink| {
            translation_ops::apply_manual_translation_edit(
                &project.layout,
                chapter_index,
                paragraph_id,
                new_text,
                reviewer,
                sink,
            )
        })
    }

    /// Reject a stale editor save without changing the manuscript or history.
    pub fn apply_manual_translation_edit_checked(
        &self,
        project: &Project,
        edit: CheckedManualEdit<'_>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationRevision, ApplicationError> {
        self.apply_manual_translation_edit_checked_internal(project, edit, None, sink)
    }

    pub fn apply_manual_translation_edit_checked_from_generation(
        &self,
        project: &Project,
        edit: CheckedManualEdit<'_>,
        generation: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationRevision, ApplicationError> {
        self.apply_manual_translation_edit_checked_internal(project, edit, Some(generation), sink)
    }

    fn apply_manual_translation_edit_checked_internal(
        &self,
        project: &Project,
        edit: CheckedManualEdit<'_>,
        generation: Option<&str>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationRevision, ApplicationError> {
        Self::with_manual_edit_lock(project, sink, |sink| {
            translation_ops::check_editor_generation(
                &project.layout,
                edit.chapter_index,
                generation,
            )?;
            translation_ops::apply_manual_translation_edit_with_expected(
                &project.layout,
                edit.chapter_index,
                edit.paragraph_id,
                edit.new_text,
                edit.reviewer,
                Some((edit.expected_text, edit.expected_revision_count)),
                sink,
            )
        })
    }

    /// Validate the chapter snapshot and all changed paragraphs under one lock.
    /// Supports completed translation checkpoints, even when other chapters
    /// have not yet been translated.
    pub fn apply_checked_chapter_revision(
        &self,
        project: &Project,
        input: &CheckedChapterRevision,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<OfflineBookEditCommit, ApplicationError> {
        self.apply_checked_chapter_revision_internal(project, input, None, sink)
    }

    pub fn apply_checked_chapter_revision_from_generation(
        &self,
        project: &Project,
        input: &CheckedChapterRevision,
        generation: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<OfflineBookEditCommit, ApplicationError> {
        self.apply_checked_chapter_revision_internal(project, input, Some(generation), sink)
    }

    fn apply_checked_chapter_revision_internal(
        &self,
        project: &Project,
        input: &CheckedChapterRevision,
        generation: Option<&str>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<OfflineBookEditCommit, ApplicationError> {
        input.validate()?;
        Self::with_manual_edit_lock(project, sink, |sink| {
            translation_ops::check_editor_generation(
                &project.layout,
                input.chapter_index,
                generation,
            )?;
            let manifest = load_manifest(&project.layout)?;
            if manifest.project_id != input.project_id {
                return Err(ApplicationError::EditConflict);
            }
            let chapter =
                translation_ops::get_translated_chapter(&project.layout, input.chapter_index)?;
            if chapter.chapter_index != input.chapter_index
                || chapter.chapter_id != input.chapter_id
                || chapter.source_fingerprint != input.source_fingerprint
                || chapter.context_fingerprint != input.context_fingerprint
                || chapter.translation_plan_fingerprint != input.translation_plan_fingerprint
            {
                return Err(ApplicationError::EditConflict);
            }
            let drafts = input
                .edits
                .iter()
                .map(|edit| translation_ops::ManualTranslationDraft {
                    paragraph_id: &edit.paragraph_id,
                    new_text: &edit.new_text,
                    publication_split: edit.publication_split,
                    reviewer: input.reviewer.as_deref(),
                    expected_baseline: Some((&edit.expected_text, edit.expected_revision_count)),
                })
                .collect::<Vec<_>>();
            translation_ops::apply_manual_translation_edits_with_expected(
                &project.layout,
                input.chapter_index,
                &drafts,
                sink,
            )
        })
    }

    /// Save a published display title without renaming any source checkpoint.
    pub fn apply_checked_chapter_title(
        &self,
        project: &Project,
        input: &CheckedChapterTitle,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<usize, ApplicationError> {
        self.apply_checked_chapter_title_internal(project, input, None, sink)
    }

    pub fn apply_checked_chapter_title_from_generation(
        &self,
        project: &Project,
        input: &CheckedChapterTitle,
        generation: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<usize, ApplicationError> {
        self.apply_checked_chapter_title_internal(project, input, Some(generation), sink)
    }

    fn apply_checked_chapter_title_internal(
        &self,
        project: &Project,
        input: &CheckedChapterTitle,
        generation: Option<&str>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<usize, ApplicationError> {
        input.validate()?;
        Self::with_manual_edit_lock(project, sink, |sink| {
            translation_ops::check_editor_generation(
                &project.layout,
                input.chapter_index,
                generation,
            )?;
            translation_ops::apply_chapter_title(&project.layout, input, sink)
        })
    }

    /// Commit the changed title and prose against the same snapshot in one
    /// checkpoint. Derived text failure is reported after the canonical save.
    pub fn apply_checked_chapter_save(
        &self,
        project: &Project,
        input: &CheckedChapterSave,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<CheckedChapterSaveCommit, ApplicationError> {
        self.apply_checked_chapter_save_internal(project, input, None, sink)
    }

    pub fn apply_checked_chapter_save_from_generation(
        &self,
        project: &Project,
        input: &CheckedChapterSave,
        generation: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<CheckedChapterSaveCommit, ApplicationError> {
        self.apply_checked_chapter_save_internal(project, input, Some(generation), sink)
    }

    fn apply_checked_chapter_save_internal(
        &self,
        project: &Project,
        input: &CheckedChapterSave,
        generation: Option<&str>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<CheckedChapterSaveCommit, ApplicationError> {
        let title = &input.title;
        let prose = &input.prose;
        title.validate()?;
        prose.validate()?;
        if title.project_id != prose.project_id
            || title.chapter_index != prose.chapter_index
            || title.chapter_id != prose.chapter_id
            || title.source_fingerprint != prose.source_fingerprint
            || title.context_fingerprint != prose.context_fingerprint
            || title.translation_plan_fingerprint != prose.translation_plan_fingerprint
            || title.reviewer != prose.reviewer
        {
            return Err(ApplicationError::EditConflict);
        }
        let drafts = prose
            .edits
            .iter()
            .map(|edit| translation_ops::ManualTranslationDraft {
                paragraph_id: &edit.paragraph_id,
                new_text: &edit.new_text,
                publication_split: edit.publication_split,
                reviewer: prose.reviewer.as_deref(),
                expected_baseline: Some((&edit.expected_text, edit.expected_revision_count)),
            })
            .collect::<Vec<_>>();
        Self::with_manual_edit_lock(project, sink, |sink| {
            translation_ops::check_editor_generation(
                &project.layout,
                prose.chapter_index,
                generation,
            )?;
            let (title_count, commit) = translation_ops::apply_manual_chapter_edits(
                &project.layout,
                prose.chapter_index,
                Some(title),
                &drafts,
                sink,
            )?;
            let title_revision_count = title_count
                .ok_or_else(|| ApplicationError::Internal("missing title save receipt".into()))?;
            Ok(CheckedChapterSaveCommit {
                title_revision_count,
                saved_paragraphs: commit.revisions.len(),
                plain_text_refreshed: commit.plain_text_refreshed,
            })
        })
    }

    /// Capture one translated chapter without modifying canon or history.
    pub fn offline_book_editor_chapter(
        &self,
        project: &Project,
        chapter_index: usize,
    ) -> Result<BookEditorChapter, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "offline-book-editor")?;
        let manifest = load_manifest(&project.layout)?;
        let (source, chapter) =
            book_editor::read_chapter(&project.layout, &manifest, chapter_index)?;
        book_editor::snapshot(&manifest, &source.chapters[chapter_index], chapter)
    }

    /// Return the same private standalone editor for desktop and CLI callers.
    pub fn render_offline_book_editor_html(
        &self,
        project: &Project,
        chapter_index: usize,
    ) -> Result<String, ApplicationError> {
        self.render_offline_book_editor_html_with_language(
            project,
            chapter_index,
            super::OfflineEditorLanguage::Persian,
        )
    }

    /// The interface language does not change the stored text or edit packet.
    pub fn render_offline_book_editor_html_with_language(
        &self,
        project: &Project,
        chapter_index: usize,
        language: super::OfflineEditorLanguage,
    ) -> Result<String, ApplicationError> {
        let snapshot = self.offline_book_editor_chapter(project, chapter_index)?;
        super::offline_editor_html::render(&snapshot, language)
    }

    /// Capture one browser workspace from a coherent, saved book state.
    pub fn render_offline_book_workspace(
        &self,
        project: &Project,
    ) -> Result<super::OfflineBookWorkspace, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "offline-book-workspace")?;
        let manifest = load_manifest(&project.layout)?;
        super::offline_editor_html::render_workspace(&project.layout, &manifest)
    }

    /// Apply a locally selected file through the canonical checked save.
    /// The receipt carries only counts and freshness, never manuscript text.
    pub fn apply_offline_book_edit_file(
        &self,
        project: &Project,
        path: &std::path::Path,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::OfflineEditorImport, ApplicationError> {
        let packet = super::offline_editor_html::read_edit_packet(path)?;
        Self::apply_book_packet(project, &packet, sink)
    }

    /// Check the exact file and current saved bases without writing a
    /// translation. The project lock is released before returning the
    /// numeric summary for display or waiting for the editor's decision.
    pub fn prepare_offline_book_edit_file(
        &self,
        project: &Project,
        path: &Path,
    ) -> Result<super::PreparedOfflineEditorImport, ApplicationError> {
        let packet = super::offline_editor_html::read_edit_packet(path)?;
        let edits = packet.validated_edits()?;
        let (project_id, chapter_index) = packet.target();
        let _lock = ProjectLock::acquire(&project.layout, "review-offline-editor-edit")?;
        let manifest = load_manifest(&project.layout)?;
        if manifest.project_id != project_id {
            return Err(ApplicationError::EditConflict);
        }
        let (source, chapter) =
            book_editor::read_chapter(&project.layout, &manifest, chapter_index)?;
        let source = &source.chapters[chapter_index];
        let drafts = Self::verified_book_drafts(&manifest, source, &chapter, &edits)?;
        let title = packet
            .title()
            .map(|change| Self::verified_book_title(&manifest, source, &chapter, change))
            .transpose()?;
        // Exercise the same structural checks as the atomic apply. Working on
        // a clone keeps the reviewed snapshot exact and writes no draft data.
        let mut rehearsal = chapter.clone();
        translation_ops::rehearse_manual_chapter_edits(
            source,
            &mut rehearsal,
            title.as_ref(),
            &drafts,
        )?;
        let paragraphs = edits.len();
        let layout_changes = edits
            .iter()
            .filter(|edit| edit.publication_split.is_some())
            .count();
        Ok(super::PreparedOfflineEditorImport {
            packet,
            paragraphs,
            layout_changes,
        })
    }

    /// Apply only the draft already reviewed. Do not reopen the file: another
    /// process may have replaced it while the user was reading the review.
    pub fn apply_prepared_offline_book_edit(
        &self,
        project: &Project,
        prepared: super::PreparedOfflineEditorImport,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::OfflineEditorImport, ApplicationError> {
        Self::apply_book_packet(project, &prepared.packet, sink)
    }

    fn apply_book_packet(
        project: &Project,
        packet: &super::offline_editor_html::EditPacket,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::OfflineEditorImport, ApplicationError> {
        let edits = packet.validated_edits()?;
        let (project_id, chapter_index) = packet.target();
        let (title, saved) = Self::apply_book_drafts(
            project,
            project_id,
            chapter_index,
            &edits,
            packet.title(),
            sink,
        )?;
        Ok(super::OfflineEditorImport {
            chapter_index,
            saved_paragraphs: saved.revisions.len(),
            saved_title: title.is_some(),
            plain_text_refreshed: saved.plain_text_refreshed,
        })
    }

    /// Apply one explicitly imported browser draft under the existing edit lock.
    pub fn apply_offline_book_edit(
        &self,
        project: &Project,
        edit: &OfflineBookEdit,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<TranslationRevision, ApplicationError> {
        edit.validate()?;
        Self::with_manual_edit_lock(project, sink, |sink| {
            let manifest = load_manifest(&project.layout)?;
            if manifest.project_id != edit.project_id {
                return Err(ApplicationError::EditConflict);
            }
            let (_, chapter) =
                book_editor::read_chapter(&project.layout, &manifest, edit.chapter_index)?;
            let paragraph = chapter
                .paragraphs
                .iter()
                .find(|paragraph| paragraph.paragraph_id == edit.paragraph_id)
                .ok_or(ApplicationError::EditConflict)?;
            if book_editor::basis(&manifest, &chapter, paragraph)? != edit.basis {
                return Err(ApplicationError::EditConflict);
            }
            // The new base and write are both inside the same project lock.
            translation_ops::apply_manual_translation_edit(
                &project.layout,
                edit.chapter_index,
                &edit.paragraph_id,
                &edit.new_text,
                None,
                sink,
            )
        })
    }

    /// Validate every draft before writing the chapter's canonical revision once.
    pub fn apply_offline_book_edit_bundle(
        &self,
        project: &Project,
        bundle: &OfflineBookEditBundle,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<OfflineBookEditCommit, ApplicationError> {
        let edits = bundle.validated_edits()?;
        Self::apply_book_drafts(
            project,
            &bundle.project_id,
            bundle.chapter_index,
            &edits,
            None,
            sink,
        )
        .map(|(_, saved)| saved)
    }

    fn apply_book_drafts(
        project: &Project,
        project_id: &str,
        chapter_index: usize,
        edits: &[BookEditDraft<'_>],
        title: Option<&book_editor::OfflineTitleEdit>,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<(Option<usize>, OfflineBookEditCommit), ApplicationError> {
        Self::with_manual_edit_lock(project, sink, |sink| {
            let manifest = load_manifest(&project.layout)?;
            if manifest.project_id != project_id {
                return Err(ApplicationError::EditConflict);
            }
            let (source, chapter) =
                book_editor::read_chapter(&project.layout, &manifest, chapter_index)?;
            let drafts = Self::verified_book_drafts(
                &manifest,
                &source.chapters[chapter_index],
                &chapter,
                edits,
            )?;
            let title = title
                .map(|change| {
                    Self::verified_book_title(
                        &manifest,
                        &source.chapters[chapter_index],
                        &chapter,
                        change,
                    )
                })
                .transpose()?;
            translation_ops::apply_manual_chapter_edits(
                &project.layout,
                chapter_index,
                title.as_ref(),
                &drafts,
                sink,
            )
        })
    }

    fn verified_book_title(
        manifest: &super::models::ProjectFile,
        source: &document_engine::Chapter,
        chapter: &TranslatedChapter,
        edit: &book_editor::OfflineTitleEdit,
    ) -> Result<CheckedChapterTitle, ApplicationError> {
        if book_editor::title_basis(manifest, source, chapter)?.as_deref()
            != Some(edit.basis.as_str())
        {
            return Err(ApplicationError::EditConflict);
        }
        let checked = CheckedChapterTitle {
            project_id: manifest.project_id.clone(),
            chapter_index: chapter.chapter_index,
            chapter_id: chapter.chapter_id.clone(),
            source_fingerprint: chapter.source_fingerprint.clone(),
            context_fingerprint: chapter.context_fingerprint.clone(),
            translation_plan_fingerprint: chapter.translation_plan_fingerprint.clone(),
            expected_title: chapter
                .translated_title
                .clone()
                .unwrap_or_else(|| chapter.title.clone()),
            expected_revision_count: chapter.title_revisions.len(),
            new_title: edit.new_title.clone(),
            reviewer: None,
        };
        checked.validate()?;
        Ok(checked)
    }

    fn verified_book_drafts<'a>(
        manifest: &super::models::ProjectFile,
        source: &document_engine::Chapter,
        chapter: &'a TranslatedChapter,
        edits: &'a [BookEditDraft<'a>],
    ) -> Result<Vec<translation_ops::ManualTranslationDraft<'a>>, ApplicationError> {
        let eligible = if edits.iter().any(|edit| edit.publication_split.is_some()) {
            book_editor::split_eligible(source, chapter)
        } else {
            Default::default()
        };
        let mut drafts = Vec::with_capacity(edits.len());
        for edit in edits {
            let paragraph = chapter
                .paragraphs
                .iter()
                .find(|paragraph| paragraph.paragraph_id == edit.paragraph_id)
                .ok_or(ApplicationError::EditConflict)?;
            if book_editor::basis(manifest, chapter, paragraph)? != edit.basis {
                return Err(ApplicationError::EditConflict);
            }
            if edit.publication_split.is_some_and(|split| {
                split == paragraph.publication_split || !eligible.contains(edit.paragraph_id)
            }) {
                return Err(ApplicationError::EditStructureConflict);
            }
            drafts.push(translation_ops::ManualTranslationDraft {
                paragraph_id: edit.paragraph_id,
                new_text: edit.new_text,
                publication_split: edit.publication_split,
                reviewer: None,
                expected_baseline: Some((&paragraph.translated, paragraph.revisions.len())),
            });
        }
        Ok(drafts)
    }

    fn with_manual_edit_lock<T>(
        project: &Project,
        sink: &mut dyn ProjectEventSink,
        operation: impl FnOnce(&mut dyn ProjectEventSink) -> Result<T, ApplicationError>,
    ) -> Result<T, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "manual-edit")?;
        let manifest = load_manifest(&project.layout)?;
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &manifest.project_id),
            inner: sink,
        };
        operation(&mut sink)
    }

    /// Render a plan-validated local preview from persisted translated chapters.
    /// This does not publish an artifact or append to project export history.
    pub fn render_book_preview_html(&self, project: &Project) -> Result<String, ApplicationError> {
        self.render_book_preview_html_with_profile(project, None)
    }

    /// The optional paper profile changes only print CSS in the local preview.
    pub fn render_book_preview_html_with_profile(
        &self,
        project: &Project,
        profile: Option<super::BookPrintProfile>,
    ) -> Result<String, ApplicationError> {
        self.render_book_preview_html_with_chapter_layout(
            project,
            profile,
            super::BookChapterLayout::Continuous,
        )
    }

    pub fn render_book_preview_html_with_chapter_layout(
        &self,
        project: &Project,
        profile: Option<super::BookPrintProfile>,
        chapter_layout: super::BookChapterLayout,
    ) -> Result<String, ApplicationError> {
        self.render_book_preview_html_with_options(
            project,
            super::BookHtmlOptions {
                print_profile: profile,
                chapter_layout,
                ..super::BookHtmlOptions::default()
            },
        )
    }

    /// Render a private HTML snapshot with the selected paper, chapter flow and font.
    pub fn render_book_preview_html_with_options(
        &self,
        project: &Project,
        options: super::BookHtmlOptions,
    ) -> Result<String, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "preview-html")?;
        translation_ops::render_book_preview_html_with_options(&project.layout, options)
    }

    /// Atomically save both publication fields against the exact loaded revision.
    pub fn save_publication_metadata(
        &self,
        project: &Project,
        edit: super::CheckedPublicationMetadata,
    ) -> Result<super::PublicationMetadataView, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "publication-metadata")?;
        let mut manifest = load_manifest(&project.layout)?;
        if let Some(view) = super::publication_metadata::update(&mut manifest, edit, Utc::now())? {
            save_manifest(&project.layout, &manifest)?;
            Ok(view)
        } else {
            super::publication_metadata::view(&manifest).ok_or_else(|| {
                ApplicationError::Internal("publication metadata unexpectedly unavailable".into())
            })
        }
    }

    pub fn export_project(
        &self,
        project: &Project,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::ExportRecord, ApplicationError> {
        self.export_project_as(project, "docx", sink)
    }

    pub fn export_project_as(
        &self,
        project: &Project,
        format: &str,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::ExportRecord, ApplicationError> {
        self.export_publication(project, format, false, sink)
    }

    /// The optional Word contents export does not replace the plain DOCX.
    pub fn export_project_with_word_contents(
        &self,
        project: &Project,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::ExportRecord, ApplicationError> {
        self.export_publication(project, "docx", true, sink)
    }

    fn export_publication(
        &self,
        project: &Project,
        format: &str,
        with_word_contents: bool,
        sink: &mut dyn ProjectEventSink,
    ) -> Result<super::models::ExportRecord, ApplicationError> {
        let _lock = ProjectLock::acquire(&project.layout, "export")?;
        let manifest = load_manifest(&project.layout)?;
        let project_id = manifest.project_id.clone();
        let mut sink = HistoryForwardingSink {
            history: HistorySink::new(&project.layout, &project_id),
            inner: sink,
        };
        if with_word_contents {
            translation_ops::export_translation_with_word_contents(&project.layout, &mut sink)
        } else {
            translation_ops::export_translation_as(&project.layout, format, &mut sink)
        }
    }

    // ------------------------------------------------------------------
    // History
    // ------------------------------------------------------------------

    pub fn history(&self, project: &Project) -> Result<Vec<HistoryEvent>, ApplicationError> {
        load_history(&project.layout)
    }

    pub fn error_payload(error: &ApplicationError) -> ApplicationErrorPayload {
        error.to_payload()
    }

    /// Verify the imported source is unchanged (full re-hash). Snapshot uses a
    /// cheap size check; this is the authoritative check.
    pub fn verify_source(&self, project: &Project) -> Result<ArtifactState, ApplicationError> {
        let manifest = load_manifest(&project.layout)?;
        let Some(record) = manifest.source.as_ref() else {
            return Ok(ArtifactState::Missing);
        };
        let source_path = project
            .layout
            .source_dir
            .join(record.stored_relative_path.trim_start_matches("source/"));
        let bytes = std::fs::read(&source_path).map_err(|error| {
            ApplicationError::PersistenceFailure(format!(
                "failed to read source {}: {error}",
                source_path.display()
            ))
        })?;
        let fingerprint = super::models::content_fingerprint(&bytes);
        if fingerprint == record.fingerprint {
            Ok(ArtifactState::Fresh)
        } else {
            Ok(ArtifactState::Stale)
        }
    }
}

/// Helpers for tests: default no-op sinks.
pub fn silent_sink() -> VecEventSink {
    VecEventSink::new()
}

/// Recommended next action helper (pure function, no mutation).
pub fn recommended_next_action(snapshot: &ProjectSnapshot) -> NextAction {
    snapshot.next_action
}
