//! Application-facing error contract for Phase 16.
//!
//! The future desktop UI must receive typed errors, not internal engine error
//! strings. Every variant carries an optional machine-readable recovery hint;
//! underlying context is preserved through the `source` chain for logs while
//! the serialized payload stays UI-friendly.

use serde::Serialize;
use std::path::PathBuf;
use thiserror::Error;

/// Machine-readable recovery hint attached to an application error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryHint {
    ConfigureProvider,
    RunAnalysisFirst,
    ResolveReviewConflict,
    ResumeExistingRun,
    ReimportSource,
    UnlockProject,
    None,
}

/// Serializable UI-facing error payload. Never includes internal file paths
/// or engine error text beyond the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApplicationErrorPayload {
    pub code: String,
    pub message: String,
    pub recovery_hint: RecoveryHint,
}

#[derive(Debug, Error)]
pub enum ApplicationError {
    #[error("project not found at {0}")]
    ProjectNotFound(PathBuf),
    #[error("invalid project: {0}")]
    InvalidProject(String),
    #[error("The selected folder is not empty. Choose or make an empty project folder.")]
    ProjectCreateFolderNotEmpty,
    #[error("unsupported project schema version {0}; expected {1}")]
    UnsupportedProjectVersion(u32, u32),
    #[error("unsupported input format for {0}")]
    UnsupportedInputFormat(PathBuf),
    #[error("import failed for {0}: {1}")]
    ImportFailed(PathBuf, String),
    #[error("analysis failed: {0}")]
    AnalysisFailed(String),
    #[error("advanced analysis failed: {0}")]
    AdvancedAnalysisFailed(String),
    #[error("provider is not configured: {0}")]
    ProviderNotConfigured(String),
    #[error("provider authentication failed: {0}")]
    ProviderAuthenticationFailed(String),
    #[error("This paragraph changed since you loaded it. Copy your draft if needed, then reload the chapter before saving.")]
    EditConflict,
    /// Same UI recovery as a stale paragraph, with a specific source remedy.
    #[error("{0}")]
    EditBasisConflict(&'static str),
    #[error("This edit changes EPUB markers or a source note label. Keep the markers and note numbers, and edit the surrounding prose.")]
    EditStructureConflict,
    #[error("This edit changes a protected Word note link or number, or splits its paragraph. Keep both markers and the original note number, and edit the surrounding prose.")]
    WordNoteStructureConflict,
    #[error("Publication metadata changed since you loaded it. Keep your draft and reload before saving.")]
    PublicationMetadataConflict,
    #[error("{0}")]
    PublicationMetadataUnavailable(String),
    #[error("{0}")]
    OfflineEditorFile(String),
    #[error("browser workspace exceeds {0} MiB; export chapters individually")]
    BrowserWorkspaceSizeLimit(usize),
    #[error("review conflict: {0}")]
    ReviewConflict(String),
    #[error("review revision unavailable: {0}")]
    ReviewRevisionUnavailable(String),
    #[error("pilot review unavailable: {0}")]
    PilotReviewUnavailable(String),
    #[error("promotion blocked: {0}")]
    PromotionBlocked(String),
    #[error("invalid translation configuration: {0}")]
    InvalidTranslationConfig(String),
    #[error("translation is already running")]
    TranslationAlreadyRunning,
    #[error("no checkpoint available to resume from")]
    NoCheckpoint,
    #[error("resume incompatible: {0}")]
    ResumeIncompatible(String),
    #[error("export unavailable: {0}")]
    ExportUnavailable(String),
    #[error("authored EPUB failed: invalid document structure: a translated Markdown EPUB chapter exceeds the 512 KiB proof bound")]
    MarkdownEpubChapterTooLong,
    #[error("project is locked by another process")]
    ProjectLocked,
    #[error("persistence failure: {0}")]
    PersistenceFailure(String),
    #[error("{0}")]
    Internal(String),
}

impl ApplicationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ProjectNotFound(_) => "project_not_found",
            Self::InvalidProject(_) => "invalid_project",
            Self::ProjectCreateFolderNotEmpty => "project_create_folder_not_empty",
            Self::UnsupportedProjectVersion(_, _) => "unsupported_project_version",
            Self::UnsupportedInputFormat(_) => "unsupported_input_format",
            Self::ImportFailed(_, _) => "import_failed",
            Self::AnalysisFailed(_) => "analysis_failed",
            Self::AdvancedAnalysisFailed(_) => "advanced_analysis_failed",
            Self::ProviderNotConfigured(_) => "provider_not_configured",
            Self::ProviderAuthenticationFailed(_) => "provider_authentication_failed",
            Self::EditConflict | Self::EditBasisConflict(_) => "edit_conflict",
            Self::EditStructureConflict | Self::WordNoteStructureConflict => {
                "edit_structure_conflict"
            }
            Self::PublicationMetadataConflict => "publication_metadata_conflict",
            Self::PublicationMetadataUnavailable(_) => "publication_metadata_unavailable",
            Self::ReviewConflict(_) => "review_conflict",
            Self::OfflineEditorFile(_) => "offline_editor_file",
            Self::BrowserWorkspaceSizeLimit(_) => "browser_workspace_size_limit",
            Self::ReviewRevisionUnavailable(_) => "review_revision_unavailable",
            Self::PilotReviewUnavailable(_) => "pilot_review_unavailable",
            Self::PromotionBlocked(_) => "promotion_blocked",
            Self::InvalidTranslationConfig(_) => "invalid_translation_config",
            Self::TranslationAlreadyRunning => "translation_already_running",
            Self::NoCheckpoint => "no_checkpoint",
            Self::ResumeIncompatible(_) => "resume_incompatible",
            Self::ExportUnavailable(_) => "export_unavailable",
            Self::MarkdownEpubChapterTooLong => "markdown_epub_chapter_too_long",
            Self::ProjectLocked => "project_locked",
            Self::PersistenceFailure(_) => "persistence_failure",
            Self::Internal(_) => "internal_error",
        }
    }

    pub fn recovery_hint(&self) -> RecoveryHint {
        match self {
            Self::ProviderNotConfigured(_) | Self::ProviderAuthenticationFailed(_) => {
                RecoveryHint::ConfigureProvider
            }
            Self::InvalidProject(_) | Self::ImportFailed(_, _) => RecoveryHint::ReimportSource,
            Self::UnsupportedProjectVersion(_, _) => RecoveryHint::ReimportSource,
            Self::AnalysisFailed(_) | Self::AdvancedAnalysisFailed(_) => {
                RecoveryHint::RunAnalysisFirst
            }
            Self::ReviewConflict(_)
            | Self::ReviewRevisionUnavailable(_)
            | Self::PromotionBlocked(_) => RecoveryHint::ResolveReviewConflict,
            Self::EditConflict
            | Self::EditBasisConflict(_)
            | Self::EditStructureConflict
            | Self::WordNoteStructureConflict
            | Self::PilotReviewUnavailable(_) => RecoveryHint::None,
            Self::NoCheckpoint | Self::ResumeIncompatible(_) => RecoveryHint::ResumeExistingRun,
            Self::ProjectLocked => RecoveryHint::UnlockProject,
            Self::ProjectNotFound(_) | Self::ProjectCreateFolderNotEmpty => RecoveryHint::None,
            Self::UnsupportedInputFormat(_) => RecoveryHint::ReimportSource,
            Self::InvalidTranslationConfig(_) => RecoveryHint::None,
            Self::TranslationAlreadyRunning => RecoveryHint::ResumeExistingRun,
            Self::ExportUnavailable(_)
            | Self::MarkdownEpubChapterTooLong
            | Self::PublicationMetadataConflict
            | Self::PublicationMetadataUnavailable(_) => RecoveryHint::None,
            Self::PersistenceFailure(_) => RecoveryHint::None,
            Self::Internal(_) | Self::OfflineEditorFile(_) | Self::BrowserWorkspaceSizeLimit(_) => {
                RecoveryHint::None
            }
        }
    }

    pub fn to_payload(&self) -> ApplicationErrorPayload {
        ApplicationErrorPayload {
            code: self.code().to_string(),
            message: self.to_string(),
            recovery_hint: self.recovery_hint(),
        }
    }
}

impl From<std::io::Error> for ApplicationError {
    fn from(error: std::io::Error) -> Self {
        Self::PersistenceFailure(error.to_string())
    }
}
