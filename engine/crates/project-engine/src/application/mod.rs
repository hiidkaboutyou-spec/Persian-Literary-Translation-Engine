//! Application orchestration layer (Phase 16+).
//!
//! One stable boundary between domain engines and callers (CLI today, desktop
//! app tomorrow). Callers use `ApplicationService` and the UI-facing model
//! types; they never orchestrate engine crates or touch engine JSON files
//! directly.

pub mod analysis;
mod book_editor;
pub mod error;
pub mod literary_review;
pub mod models;
mod offline_editor_html;
pub mod pilot_audit;
pub mod pilot_review;
pub mod project;
mod publication_file;
pub mod publication_metadata;
pub mod review;
pub mod service;
pub mod snapshot;
pub mod translation;

pub use analysis::AdvancedAnalysisSettings;
pub use document_engine::{
    BookChapterLayout, BookFontProfile, BookHtmlOptions, BookParagraphStyle, BookPrintFolios,
    BookPrintMargins, BookPrintProfile, BookPrintSceneBreak, BookPrintText,
};
pub use error::{ApplicationError, ApplicationErrorPayload, RecoveryHint};
pub use human_review_workflow::{
    CanonPromotionPlan, ConflictResolution, DecisionAction, ReviewedValue,
};
pub use literary_review::{
    EvidenceRunState, EvidenceRunStatus, LiteraryReviewArtifact, LiteraryReviewArtifactView,
    LiteraryReviewRunSummary, LiteraryReviewSettings,
};
pub use models::{
    ApplicationCapabilities, ArtifactState, ChapterTitleRevision, ExportCopyCheck, ExportCopyState,
    HistoryEvent, NextAction, ProjectEvent, ProjectEventSink, ProjectSnapshot, ProjectStatus,
    ReviewItemSummary, ReviewSummary, TranslatedChapter, TranslatedParagraph, TranslationProgress,
    TranslationRevision, TranslationState, VecEventSink,
};
pub use offline_editor_html::{
    OfflineBookWorkspace, OfflineEditorImport, OfflineEditorLanguage, PreparedOfflineEditorImport,
};
pub use pilot_audit::{
    BookPilotAudit, PilotAuditIssue, PilotAuditIssueCode, PilotReviewTarget, PilotSampleReason,
    DEFAULT_MAX_REVIEW_TARGETS, PILOT_AUDIT_SCHEMA_VERSION,
};
pub use pilot_review::{
    HumanPilotFinding, PilotReviewOutcome, PilotReviewRecord, PilotReviewSubmission,
    PilotReviewSummary, PilotReviewTargetState, ReviewCharSpan, PILOT_REVIEW_LEDGER_SCHEMA_VERSION,
    PILOT_REVIEW_SUMMARY_SCHEMA_VERSION,
};
pub use publication_metadata::{
    CheckedPublicationMetadata, PublicationMetadataBasis, PublicationMetadataView,
};
pub use service::{
    silent_sink, ApplicationService, CheckedChapterParagraph, CheckedChapterRevision,
    CheckedChapterSave, CheckedChapterSaveCommit, CheckedChapterTitle, CheckedManualEdit,
    EditorChapterSnapshot, Project,
};
pub use translation::TranslationConfig;

pub use book_editor::{
    BookEditorChapter, BookEditorParagraph, OfflineBookEdit, OfflineBookEditBundle,
    OfflineBookEditCommit, OfflineParagraphEdit,
};
