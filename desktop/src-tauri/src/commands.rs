use character_engine::CharacterProfile;
use memory_engine::glossary::GlossaryEntry;
use project_engine::application::{
    AdvancedAnalysisSettings, ApplicationCapabilities, ApplicationError, ApplicationErrorPayload,
    ApplicationService, ArtifactState, BookChapterLayout, BookFontProfile, BookHtmlOptions,
    BookParagraphStyle, BookPilotAudit, BookPrintFolios, BookPrintMargins, BookPrintProfile,
    BookPrintSceneBreak, BookPrintText, CheckedChapterRevision, CheckedChapterSave,
    CheckedChapterSaveCommit, CheckedChapterTitle, CheckedManualEdit, DecisionAction,
    EditorChapterSnapshot, ExportCopyCheck, HistoryEvent, LiteraryReviewArtifactView,
    LiteraryReviewRunSummary, LiteraryReviewSettings, OfflineEditorImport, OfflineEditorLanguage,
    PilotReviewRecord, PilotReviewSubmission, PilotReviewSummary, Project, ProjectSnapshot,
    ReviewItemSummary, TranslationConfig, TranslationProgress, TranslationRevision, VecEventSink,
};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

type CommandResult<T> = Result<T, ApplicationErrorPayload>;

fn payload(error: ApplicationError) -> ApplicationErrorPayload {
    ApplicationService::error_payload(&error)
}

fn internal(message: impl Into<String>) -> ApplicationErrorPayload {
    payload(ApplicationError::Internal(message.into()))
}

fn load_project(root: impl Into<PathBuf>) -> Result<Project, ApplicationError> {
    ApplicationService::open_project(root)
}

async fn blocking<T, F>(operation: F) -> CommandResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ApplicationError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| internal(format!("desktop worker failed: {error}")))?
        .map_err(payload)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationInput {
    pub provider: String,
    pub model: Option<String>,
    pub target_language: String,
    pub style_profile: String,
    #[serde(default)]
    pub adult_content_confirmed: bool,
    pub max_chapters: Option<usize>,
}

impl From<TranslationInput> for TranslationConfig {
    fn from(input: TranslationInput) -> Self {
        Self {
            provider: input.provider,
            model: input.model.filter(|value| !value.trim().is_empty()),
            target_language: input.target_language,
            style_profile: input.style_profile,
            adult_content_confirmed: input.adult_content_confirmed,
            max_chapters: input.max_chapters,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedAnalysisInput {
    pub provider: String,
    pub model: Option<String>,
    pub max_units: Option<usize>,
    #[serde(default = "default_true")]
    pub cache: bool,
}

fn default_true() -> bool {
    true
}

impl From<AdvancedAnalysisInput> for AdvancedAnalysisSettings {
    fn from(input: AdvancedAnalysisInput) -> Self {
        Self {
            provider: input.provider,
            model: input.model.filter(|value| !value.trim().is_empty()),
            max_units: input.max_units,
            cache: input.cache,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiteraryReviewInput {
    pub provider: String,
    pub model: Option<String>,
    #[serde(default = "default_true")]
    pub semantic_alignment: bool,
    pub max_chapters: Option<usize>,
}

impl From<LiteraryReviewInput> for LiteraryReviewSettings {
    fn from(input: LiteraryReviewInput) -> Self {
        Self {
            provider: input.provider,
            model: input.model.filter(|value| !value.trim().is_empty()),
            semantic_alignment: input.semantic_alignment,
            max_chapters: input.max_chapters,
        }
    }
}

#[tauri::command]
pub fn app_capabilities() -> ApplicationCapabilities {
    ApplicationService::capabilities()
}

#[tauri::command]
pub async fn pick_project_folder(app: AppHandle) -> CommandResult<Option<String>> {
    // Tauri runs async commands off the main event loop. The blocking native
    // picker needs that loop free to display and complete its dialog.
    let selected = app
        .dialog()
        .file()
        .set_title("Choose translation project folder")
        .blocking_pick_folder();
    match selected {
        Some(path) => path
            .into_path()
            .map(|path| Some(path.display().to_string()))
            .map_err(|error| internal(format!("selected folder is not a local path: {error}"))),
        None => Ok(None),
    }
}

/// Preview layouts chosen by the local desktop workflow.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalPreviewProfile {
    BrowserDefault,
    CompactPaperback,
    LargeReading,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalPreviewFont {
    #[default]
    System,
    Vazirmatn,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalPreviewChapterLayout {
    #[default]
    Continuous,
    PrintBook,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalPreviewParagraphStyle {
    #[default]
    Spaced,
    FirstLine,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalPreviewPrintText {
    #[default]
    ProfileDefault,
    Larger,
    TighterB5,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LocalPreviewSceneBreak {
    #[default]
    AsAuthored,
    ShortRule,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LocalPreviewPrintMargins {
    #[default]
    Balanced,
    Binding,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LocalPreviewFolios {
    #[default]
    Centered,
    Outer,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalPrintAppearance {
    text_size: LocalPreviewPrintText,
    scene_break: LocalPreviewSceneBreak,
    margins: LocalPreviewPrintMargins,
    folios: LocalPreviewFolios,
}

fn local_book_preview_options(
    profile: LocalPreviewProfile,
    font: Option<LocalPreviewFont>,
    chapter_layout: Option<LocalPreviewChapterLayout>,
    paragraph_style: Option<LocalPreviewParagraphStyle>,
    print_appearance: Option<LocalPrintAppearance>,
) -> Result<BookHtmlOptions, ApplicationError> {
    let print_profile = match profile {
        LocalPreviewProfile::BrowserDefault => None,
        LocalPreviewProfile::CompactPaperback => Some(BookPrintProfile::CompactPaperback),
        LocalPreviewProfile::LargeReading => Some(BookPrintProfile::LargeReading),
    };
    let chapter_layout = match chapter_layout.unwrap_or_default() {
        LocalPreviewChapterLayout::Continuous => BookChapterLayout::Continuous,
        LocalPreviewChapterLayout::PrintBook => BookChapterLayout::PrintBook,
    };
    if chapter_layout == BookChapterLayout::PrintBook && print_profile.is_none() {
        return Err(ApplicationError::ExportUnavailable(
            "Choose A5 or ISO B5 before using the print-book layout.".into(),
        ));
    }
    let paragraph_style = match paragraph_style.unwrap_or_default() {
        LocalPreviewParagraphStyle::Spaced => BookParagraphStyle::Spaced,
        LocalPreviewParagraphStyle::FirstLine => BookParagraphStyle::FirstLine,
    };
    if paragraph_style == BookParagraphStyle::FirstLine && print_profile.is_none() {
        return Err(ApplicationError::ExportUnavailable(
            "Choose A5 or ISO B5 before using first-line indents.".into(),
        ));
    }
    let appearance = print_appearance.unwrap_or_default();
    let print_text = match appearance.text_size {
        LocalPreviewPrintText::ProfileDefault => BookPrintText::ProfileDefault,
        LocalPreviewPrintText::Larger => BookPrintText::Larger,
        LocalPreviewPrintText::TighterB5 => BookPrintText::TighterB5,
    };
    if print_text == BookPrintText::TighterB5
        && print_profile != Some(BookPrintProfile::LargeReading)
    {
        return Err(ApplicationError::ExportUnavailable(
            "Choose ISO B5 before using tighter print line spacing.".into(),
        ));
    }
    if print_text != BookPrintText::ProfileDefault && print_profile.is_none() {
        return Err(ApplicationError::ExportUnavailable(
            "Choose A5 or ISO B5 before using larger print text.".into(),
        ));
    }
    let print_scene_break = match appearance.scene_break {
        LocalPreviewSceneBreak::AsAuthored => BookPrintSceneBreak::AsAuthored,
        LocalPreviewSceneBreak::ShortRule => BookPrintSceneBreak::ShortRule,
    };
    if print_scene_break != BookPrintSceneBreak::AsAuthored && print_profile.is_none() {
        return Err(ApplicationError::ExportUnavailable(
            "Choose A5 or ISO B5 before using a short print scene rule.".into(),
        ));
    }
    let print_margins = match appearance.margins {
        LocalPreviewPrintMargins::Balanced => BookPrintMargins::Balanced,
        LocalPreviewPrintMargins::Binding => BookPrintMargins::Binding,
    };
    if print_margins != BookPrintMargins::Balanced && print_profile.is_none() {
        return Err(ApplicationError::ExportUnavailable(
            "Choose A5 or ISO B5 before using binding margins.".into(),
        ));
    }
    let print_folios = match appearance.folios {
        LocalPreviewFolios::Centered => BookPrintFolios::Centered,
        LocalPreviewFolios::Outer => BookPrintFolios::Outer,
    };
    if print_folios == BookPrintFolios::Outer && chapter_layout != BookChapterLayout::PrintBook {
        return Err(ApplicationError::ExportUnavailable(
            "Choose Book chapter layout before placing page numbers at the outside edges.".into(),
        ));
    }
    let font_profile = match font.unwrap_or_default() {
        LocalPreviewFont::System => BookFontProfile::System,
        LocalPreviewFont::Vazirmatn => BookFontProfile::Vazirmatn,
    };
    Ok(BookHtmlOptions {
        print_profile,
        font_profile,
        chapter_layout,
        paragraph_style,
        print_text,
        print_scene_break,
        print_margins,
        print_folios,
    })
}

#[tauri::command]
pub async fn save_local_book_preview(
    app: AppHandle,
    project_root: String,
    profile: LocalPreviewProfile,
    font: Option<LocalPreviewFont>,
    chapter_layout: Option<LocalPreviewChapterLayout>,
    paragraph_style: Option<LocalPreviewParagraphStyle>,
    print_appearance: Option<LocalPrintAppearance>,
) -> CommandResult<bool> {
    let options = local_book_preview_options(
        profile,
        font,
        chapter_layout,
        paragraph_style,
        print_appearance,
    )
    .map_err(payload)?;
    let html = blocking(move || {
        let project = load_project(project_root)?;
        ApplicationService.render_book_preview_html_with_options(&project, options)
    })
    .await?;

    // No disk path is supplied by the frontend, and no project lock is held
    // while the user is making a choice in the native dialog.
    save_private_html(
        app,
        "Save a private local book preview",
        "book-preview.html",
        html,
    )
    .await
}

#[tauri::command]
pub async fn save_local_browser_workspace(
    app: AppHandle,
    project_root: String,
) -> CommandResult<bool> {
    let Some(parent) = app
        .dialog()
        .file()
        .set_title("Choose where to create the private browser workspace folder")
        .blocking_pick_folder()
    else {
        return Ok(false);
    };
    let folder = parent
        .into_path()
        .map_err(|_| internal("The selected destination must be a local folder."))?
        .join("literary-browser-workspace");
    blocking(move || {
        let project = load_project(project_root)?;
        ApplicationService
            .render_offline_book_workspace(&project)?
            .write_new_directory(&folder)
    })
    .await?;
    Ok(true)
}

#[tauri::command]
pub async fn save_local_chapter_editor(
    app: AppHandle,
    project_root: String,
    chapter_index: usize,
) -> CommandResult<bool> {
    let html = blocking(move || {
        let project = load_project(project_root)?;
        ApplicationService.render_offline_book_editor_html_with_language(
            &project,
            chapter_index,
            OfflineEditorLanguage::English,
        )
    })
    .await?;
    save_private_html(
        app,
        "Save a private offline chapter editor",
        "chapter-editor.html",
        html,
    )
    .await
}

#[tauri::command]
pub async fn apply_local_editor_packet(
    app: AppHandle,
    project_root: String,
) -> CommandResult<Option<OfflineEditorImport>> {
    // The local path comes from this native dialog, never the webview.
    // Selection holds no project lock; the engine rechecks the packet's
    // canonical project and paragraph baselines immediately before saving.
    let project = blocking(move || load_project(project_root)).await?;
    let Some(source) = app
        .dialog()
        .file()
        .set_title("Choose and apply an offline chapter edit")
        .add_filter("Offline editor packet", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = source
        .into_path()
        .map_err(|_| internal("The selected edit must be a local file."))?;
    blocking(move || {
        let service = ApplicationService;
        let pending = service.prepare_offline_book_edit_file(&project, &path)?;
        let detail = format!(
            "Chapter: {}\nRevise chapter title: {}\nParagraphs to revise: {}\nParagraph layout changes: {}\n\nSaving marks the current exports as previous copies.",
            pending.chapter_index() + 1,
            if pending.changes_title() { "Yes" } else { "No" },
            pending.paragraphs(),
            pending.layout_changes(),
        );
        let apply_label = "Apply edits";
        let decision = app
            .dialog()
            .message(detail)
            .title("Review offline chapter edits")
            .buttons(MessageDialogButtons::OkCancelCustom(
                apply_label.to_string(),
                "Cancel".to_string(),
            ))
            .blocking_show_with_result();
        if !matches!(decision, MessageDialogResult::Custom(ref selected) if selected == apply_label) {
            return Ok(None);
        }
        let mut sink = VecEventSink::new();
        service
            .apply_prepared_offline_book_edit(&project, pending, &mut sink)
            .map(Some)
    })
    .await
}

async fn save_private_html(
    app: AppHandle,
    title: &str,
    file_name: &str,
    html: String,
) -> CommandResult<bool> {
    let Some(destination) = app
        .dialog()
        .file()
        .set_title(title)
        .set_file_name(file_name)
        .add_filter("Private HTML", &["html"])
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = destination
        .into_path()
        .map_err(|_| internal("The selected destination must be a local file."))?;
    blocking(move || {
        crate::local_preview::write_new(&path, html.as_bytes()).map_err(|error| {
            let message = match error.kind() {
                std::io::ErrorKind::AlreadyExists => "Choose a new file name; the previous file was not overwritten.",
                std::io::ErrorKind::PermissionDenied => "Choose a folder where the app can write a new file.",
                std::io::ErrorKind::InvalidInput => "Choose a file name ending in .html.",
                _ => "The file was not fully saved. Check available disk space and choose a new file name.",
            };
            ApplicationError::PersistenceFailure(message.to_string())
        })
    })
    .await?;
    Ok(true)
}

#[tauri::command]
pub async fn pick_source_file(app: AppHandle) -> CommandResult<Option<String>> {
    let selected = app
        .dialog()
        .file()
        .set_title("Choose source book")
        .add_filter("Books", &["txt", "md", "docx", "epub", "pdf"])
        .blocking_pick_file();
    match selected {
        Some(path) => path
            .into_path()
            .map(|path| Some(path.display().to_string()))
            .map_err(|error| internal(format!("selected file is not a local path: {error}"))),
        None => Ok(None),
    }
}

#[tauri::command]
pub fn set_session_openai_key(api_key: String) -> CommandResult<bool> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return Err(payload(ApplicationError::ProviderNotConfigured(
            "OpenAI API key cannot be empty".to_string(),
        )));
    }
    std::env::set_var("OPENAI_API_KEY", trimmed);
    Ok(true)
}

#[tauri::command]
pub fn clear_session_openai_key() -> bool {
    std::env::remove_var("OPENAI_API_KEY");
    true
}

#[tauri::command]
pub fn test_provider_configuration(
    translation_provider: String,
    analysis_provider: String,
) -> CommandResult<bool> {
    ApplicationService::test_provider_configuration(&translation_provider, &analysis_provider)
        .map(|_| true)
        .map_err(payload)
}

#[tauri::command]
pub fn create_project(
    project_root: String,
    name: String,
    source_path: Option<String>,
) -> CommandResult<ProjectSnapshot> {
    let source = source_path.as_deref().map(Path::new);
    let mut sink = VecEventSink::new();
    let project = ApplicationService::create_project_in_selected_folder(
        PathBuf::from(&project_root),
        name,
        source,
        &mut sink,
    )
    .map_err(payload)?;
    ApplicationService.snapshot(&project).map_err(payload)
}

#[tauri::command]
pub fn open_project(project_root: String) -> CommandResult<ProjectSnapshot> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService.snapshot(&project).map_err(payload)
}

#[tauri::command]
pub async fn verify_export_copies(project_root: String) -> CommandResult<Vec<ExportCopyCheck>> {
    blocking(move || ApplicationService.verify_export_copies(&load_project(project_root)?)).await
}

#[tauri::command]
pub async fn import_book(
    project_root: String,
    source_path: String,
) -> CommandResult<ProjectSnapshot> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        service.import_book(&project, Path::new(&source_path), &mut sink)?;
        service.snapshot(&project)
    })
    .await
}

#[tauri::command]
pub fn verify_source(project_root: String) -> CommandResult<ArtifactState> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService.verify_source(&project).map_err(payload)
}

#[tauri::command]
pub async fn analyze_project(project_root: String) -> CommandResult<ProjectSnapshot> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        service.analyze_book(&project, &mut sink)?;
        service.snapshot(&project)
    })
    .await
}

#[tauri::command]
pub async fn run_advanced_analysis(
    project_root: String,
    input: AdvancedAnalysisInput,
) -> CommandResult<ProjectSnapshot> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        let settings = AdvancedAnalysisSettings::from(input);
        service.run_advanced_analysis(&project, &settings, &mut sink)?;
        service.snapshot(&project)
    })
    .await
}

#[tauri::command]
pub fn list_review_items(
    project_root: String,
    kind_filter: Option<String>,
    status_filter: Option<String>,
) -> CommandResult<Vec<ReviewItemSummary>> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .list_review_items(&project, kind_filter.as_deref(), status_filter.as_deref())
        .map_err(payload)
}

fn parse_decision_action(action: &str) -> Result<DecisionAction, ApplicationError> {
    match action {
        "approve" => Ok(DecisionAction::Approve),
        "reject" => Ok(DecisionAction::Reject),
        "defer" => Ok(DecisionAction::Defer),
        "reopen" => Ok(DecisionAction::Reopen),
        other => Err(ApplicationError::InvalidProject(format!(
            "unsupported desktop review action '{other}'; expected approve, reject, defer, or reopen"
        ))),
    }
}

#[tauri::command]
pub fn decide_review_item(
    project_root: String,
    item_id: String,
    action: String,
    reviewer: String,
    reason: String,
) -> CommandResult<ReviewItemSummary> {
    let project = load_project(project_root).map_err(payload)?;
    let action = parse_decision_action(&action).map_err(payload)?;
    let mut sink = VecEventSink::new();
    ApplicationService
        .decide_review_item(
            &project, &item_id, action, None, &reviewer, &reason, &mut sink,
        )
        .map_err(payload)
}

#[tauri::command]
pub fn list_characters(project_root: String) -> CommandResult<Vec<CharacterProfile>> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .list_characters(&project)
        .map_err(payload)
}

#[tauri::command]
pub fn upsert_character(
    project_root: String,
    profile: CharacterProfile,
    replace_existing: bool,
) -> CommandResult<bool> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .upsert_character(&project, profile, replace_existing)
        .map(|_| true)
        .map_err(payload)
}

#[tauri::command]
pub fn list_glossary_entries(project_root: String) -> CommandResult<Vec<GlossaryEntry>> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .list_glossary_entries(&project)
        .map_err(payload)
}

#[tauri::command]
pub fn upsert_glossary_entry(
    project_root: String,
    entry: GlossaryEntry,
    replace_existing: bool,
) -> CommandResult<bool> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .upsert_glossary_entry(&project, entry, replace_existing)
        .map(|_| true)
        .map_err(payload)
}

#[tauri::command]
pub async fn start_translation(
    project_root: String,
    input: TranslationInput,
) -> CommandResult<TranslationProgress> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let config = TranslationConfig::from(input);
        let mut sink = VecEventSink::new();
        service.start_translation(&project, &config, &mut sink)
    })
    .await
}

#[tauri::command]
pub async fn resume_translation(
    project_root: String,
    input: TranslationInput,
) -> CommandResult<TranslationProgress> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let config = TranslationConfig::from(input);
        let mut sink = VecEventSink::new();
        service.resume_translation(&project, &config, &mut sink)
    })
    .await
}

#[tauri::command]
pub fn request_pause(project_root: String) -> CommandResult<bool> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .request_pause(&project)
        .map(|_| true)
        .map_err(payload)
}

#[tauri::command]
pub fn get_progress(project_root: String) -> CommandResult<TranslationProgress> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService.get_progress(&project).map_err(payload)
}

#[tauri::command]
pub async fn get_translated_chapter(
    project_root: String,
    chapter_index: usize,
) -> CommandResult<EditorChapterSnapshot> {
    blocking(move || {
        let project = load_project(project_root)?;
        ApplicationService.get_editor_chapter_snapshot(&project, chapter_index)
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualEditInput {
    chapter_index: usize,
    paragraph_id: String,
    expected_text: String,
    expected_revision_count: usize,
    new_text: String,
    reviewer: Option<String>,
}

#[tauri::command]
pub async fn apply_manual_edit(
    project_root: String,
    generation: String,
    input: ManualEditInput,
) -> CommandResult<TranslationRevision> {
    blocking(move || {
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        ApplicationService.apply_manual_translation_edit_checked_from_generation(
            &project,
            CheckedManualEdit {
                chapter_index: input.chapter_index,
                paragraph_id: &input.paragraph_id,
                expected_text: &input.expected_text,
                expected_revision_count: input.expected_revision_count,
                new_text: &input.new_text,
                reviewer: input.reviewer.as_deref(),
            },
            &generation,
            &mut sink,
        )
    })
    .await
}

#[derive(serde::Serialize)]
pub struct ChapterSaveReceipt {
    saved_paragraphs: usize,
    plain_text_refreshed: bool,
}

#[tauri::command]
pub async fn apply_chapter_revisions(
    project_root: String,
    generation: String,
    input: CheckedChapterRevision,
) -> CommandResult<ChapterSaveReceipt> {
    blocking(move || {
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        let saved = ApplicationService.apply_checked_chapter_revision_from_generation(
            &project,
            &input,
            &generation,
            &mut sink,
        )?;
        Ok(ChapterSaveReceipt {
            saved_paragraphs: saved.revisions.len(),
            plain_text_refreshed: saved.plain_text_refreshed,
        })
    })
    .await
}

#[tauri::command]
pub async fn apply_chapter_save(
    project_root: String,
    generation: String,
    input: CheckedChapterSave,
) -> CommandResult<CheckedChapterSaveCommit> {
    blocking(move || {
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        ApplicationService.apply_checked_chapter_save_from_generation(
            &project,
            &input,
            &generation,
            &mut sink,
        )
    })
    .await
}

#[tauri::command]
pub async fn apply_chapter_title_revision(
    project_root: String,
    generation: String,
    input: CheckedChapterTitle,
) -> CommandResult<usize> {
    blocking(move || {
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        ApplicationService.apply_checked_chapter_title_from_generation(
            &project,
            &input,
            &generation,
            &mut sink,
        )
    })
    .await
}

#[tauri::command]
pub async fn get_pilot_audit(
    project_root: String,
    max_review_targets: Option<usize>,
) -> CommandResult<BookPilotAudit> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        service.pilot_audit(&project, max_review_targets)
    })
    .await
}

#[tauri::command]
pub async fn get_pilot_review_summary(
    project_root: String,
    max_review_targets: Option<usize>,
) -> CommandResult<PilotReviewSummary> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        service.pilot_review_summary(&project, max_review_targets)
    })
    .await
}

#[tauri::command]
pub async fn record_pilot_review(
    project_root: String,
    max_review_targets: Option<usize>,
    target_id: String,
    submission: PilotReviewSubmission,
) -> CommandResult<PilotReviewRecord> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let mut sink = VecEventSink::new();
        service.record_pilot_review(
            &project,
            max_review_targets,
            &target_id,
            submission,
            &mut sink,
        )
    })
    .await
}

#[tauri::command]
pub async fn run_literary_review(
    project_root: String,
    input: LiteraryReviewInput,
) -> CommandResult<LiteraryReviewRunSummary> {
    blocking(move || {
        let service = ApplicationService;
        let project = load_project(project_root)?;
        let settings = LiteraryReviewSettings::from(input);
        service.review_translation(&project, &settings)
    })
    .await
}

#[tauri::command]
pub fn get_literary_review(
    project_root: String,
    chapter_index: usize,
) -> CommandResult<LiteraryReviewArtifactView> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService
        .get_literary_review(&project, chapter_index)
        .map_err(payload)
}

#[tauri::command]
pub fn accept_literary_review_revision(
    project_root: String,
    chapter_index: usize,
    finding_id: String,
    reviewer: String,
) -> CommandResult<TranslationRevision> {
    let project = load_project(project_root).map_err(payload)?;
    let mut sink = VecEventSink::new();
    ApplicationService
        .accept_literary_review_revision(&project, chapter_index, &finding_id, &reviewer, &mut sink)
        .map_err(payload)
}

#[tauri::command]
pub async fn save_publication_metadata(
    project_root: String,
    edit: project_engine::application::CheckedPublicationMetadata,
) -> CommandResult<project_engine::application::PublicationMetadataView> {
    blocking(move || {
        let project = load_project(project_root)?;
        ApplicationService.save_publication_metadata(&project, edit)
    })
    .await
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DesktopPublicationFormat {
    Docx,
    WordContents,
    Epub,
    EpubVazirmatn,
}

fn publish(
    project: &Project,
    format: DesktopPublicationFormat,
) -> Result<project_engine::application::models::ExportRecord, ApplicationError> {
    let service = ApplicationService;
    let mut sink = VecEventSink::new();
    match format {
        DesktopPublicationFormat::Docx => service.export_project_as(project, "docx", &mut sink),
        DesktopPublicationFormat::WordContents => {
            service.export_project_with_word_contents(project, &mut sink)
        }
        DesktopPublicationFormat::Epub => service.export_project_as(project, "epub", &mut sink),
        DesktopPublicationFormat::EpubVazirmatn => {
            service.export_project_as(project, "epub-vazirmatn", &mut sink)
        }
    }
}

#[tauri::command]
pub async fn export_project(
    project_root: String,
    format: DesktopPublicationFormat,
) -> CommandResult<project_engine::application::models::ExportRecord> {
    blocking(move || {
        let project = load_project(project_root)?;
        publish(&project, format)
    })
    .await
}

#[tauri::command]
pub fn project_history(project_root: String) -> CommandResult<Vec<HistoryEvent>> {
    let project = load_project(project_root).map_err(payload)?;
    ApplicationService.history(&project).map_err(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_picker_commands_use_async_dispatch() {
        // Reverting either command to sync would dispatch its blocking picker
        // on the UI thread and deadlock macOS before a dialog can appear.
        fn assert_async<F, Fut>(_: F)
        where
            F: Fn(AppHandle) -> Fut,
            Fut: std::future::Future<Output = CommandResult<Option<String>>> + Send,
        {
        }
        assert_async(pick_project_folder);
        assert_async(pick_source_file);
    }

    #[test]
    fn desktop_typed_preview_options_preserve_default_and_require_paper_for_books() {
        assert_eq!(
            local_book_preview_options(LocalPreviewProfile::BrowserDefault, None, None, None, None)
                .unwrap(),
            BookHtmlOptions::default(),
        );
        let options = local_book_preview_options(
            LocalPreviewProfile::LargeReading,
            Some(LocalPreviewFont::Vazirmatn),
            Some(LocalPreviewChapterLayout::PrintBook),
            Some(LocalPreviewParagraphStyle::FirstLine),
            Some(LocalPrintAppearance {
                text_size: LocalPreviewPrintText::Larger,
                ..LocalPrintAppearance::default()
            }),
        )
        .unwrap();
        assert_eq!(options.print_profile, Some(BookPrintProfile::LargeReading));
        assert_eq!(options.font_profile, BookFontProfile::Vazirmatn);
        assert_eq!(options.chapter_layout, BookChapterLayout::PrintBook);
        assert_eq!(options.paragraph_style, BookParagraphStyle::FirstLine);
        assert_eq!(options.print_text, BookPrintText::Larger);
        assert!(local_book_preview_options(
            LocalPreviewProfile::BrowserDefault,
            None,
            Some(LocalPreviewChapterLayout::PrintBook),
            None,
            None,
        )
        .is_err());
        assert!(local_book_preview_options(
            LocalPreviewProfile::BrowserDefault,
            None,
            None,
            Some(LocalPreviewParagraphStyle::FirstLine),
            None,
        )
        .is_err());
        assert!(local_book_preview_options(
            LocalPreviewProfile::BrowserDefault,
            None,
            None,
            None,
            Some(LocalPrintAppearance {
                text_size: LocalPreviewPrintText::Larger,
                ..LocalPrintAppearance::default()
            }),
        )
        .is_err());
    }

    #[test]
    fn desktop_tighter_print_lines_require_b5() {
        let appearance: LocalPrintAppearance =
            serde_json::from_str(r#"{"textSize":"tighter-b5"}"#).unwrap();
        assert_eq!(
            local_book_preview_options(
                LocalPreviewProfile::LargeReading,
                None,
                None,
                None,
                Some(appearance)
            )
            .unwrap()
            .print_text,
            BookPrintText::TighterB5
        );
        for paper in [
            LocalPreviewProfile::BrowserDefault,
            LocalPreviewProfile::CompactPaperback,
        ] {
            assert!(local_book_preview_options(paper, None, None, None, Some(appearance)).is_err());
        }
    }

    #[test]
    fn desktop_print_appearance_is_typed_and_requires_paper() {
        let appearance: LocalPrintAppearance =
            serde_json::from_str(r#"{"sceneBreak":"short-rule","textSize":"larger"}"#).unwrap();
        assert_eq!(
            local_book_preview_options(
                LocalPreviewProfile::CompactPaperback,
                None,
                None,
                None,
                Some(appearance)
            )
            .unwrap()
            .print_scene_break,
            BookPrintSceneBreak::ShortRule
        );
        let rule_only: LocalPrintAppearance =
            serde_json::from_str(r#"{"sceneBreak":"short-rule"}"#).unwrap();
        assert!(local_book_preview_options(
            LocalPreviewProfile::BrowserDefault,
            None,
            None,
            None,
            Some(rule_only)
        )
        .is_err());
        assert!(
            serde_json::from_str::<LocalPrintAppearance>(r#"{"sceneBreak":"arbitrary"}"#).is_err()
        );
        assert!(serde_json::from_str::<LocalPrintAppearance>(r#"{"unexpected":true}"#).is_err());
    }

    #[test]
    fn binding_margins_use_the_typed_print_appearance() {
        let appearance: LocalPrintAppearance =
            serde_json::from_str(r#"{"margins":"binding","textSize":"larger"}"#).unwrap();
        assert_eq!(
            local_book_preview_options(
                LocalPreviewProfile::LargeReading,
                None,
                None,
                None,
                Some(appearance)
            )
            .unwrap()
            .print_margins,
            BookPrintMargins::Binding,
        );
        assert!(local_book_preview_options(
            LocalPreviewProfile::BrowserDefault,
            None,
            None,
            None,
            Some(appearance)
        )
        .is_err());
        assert!(serde_json::from_str::<LocalPrintAppearance>(r#"{"margins":"unknown"}"#).is_err());
    }

    #[test]
    fn physical_outer_folios_require_book_chapter_flow() {
        let appearance: LocalPrintAppearance =
            serde_json::from_str(r#"{"folios":"outer","margins":"binding"}"#).unwrap();
        assert_eq!(
            local_book_preview_options(
                LocalPreviewProfile::CompactPaperback,
                None,
                Some(LocalPreviewChapterLayout::PrintBook),
                None,
                Some(appearance),
            )
            .unwrap()
            .print_folios,
            BookPrintFolios::Outer
        );
        for profile in [
            LocalPreviewProfile::CompactPaperback,
            LocalPreviewProfile::BrowserDefault,
        ] {
            assert!(
                local_book_preview_options(profile, None, None, None, Some(appearance)).is_err()
            );
        }
        assert!(serde_json::from_str::<LocalPrintAppearance>(r#"{"folios":"hidden"}"#).is_err());
    }

    #[test]
    fn native_publication_metadata_command_saves_and_serializes_stale_errors() {
        use project_engine::application::CheckedPublicationMetadata;
        use std::{fs, time::SystemTime};

        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "literary-desktop-metadata-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let source = dir.join("fixture.txt");
        fs::write(
            &source,
            "CHAPTER 1\n\nA project-owned synthetic paragraph.\n",
        )
        .unwrap();
        let root = dir.join("project");
        let project = ApplicationService::create_project(
            &root,
            "Fixture",
            Some(&source),
            &mut VecEventSink::new(),
        )
        .unwrap();
        let before = ApplicationService
            .snapshot(&project)
            .unwrap()
            .publication_metadata
            .unwrap();
        let root = root.to_str().unwrap().to_owned();
        let edit = CheckedPublicationMetadata {
            basis: before.basis,
            title: Some("کتاب آزمایشی".into()),
            author: Some("نویسندهٔ نمونه".into()),
        };

        let saved =
            tauri::async_runtime::block_on(save_publication_metadata(root.clone(), edit.clone()))
                .unwrap();
        assert_eq!(saved.basis.revision, 1);
        assert_eq!(saved.title, edit.title);
        assert_eq!(saved.author, edit.author);
        let error =
            tauri::async_runtime::block_on(save_publication_metadata(root, edit)).unwrap_err();
        assert_eq!(error.code, "publication_metadata_conflict");
        assert_eq!(
            ApplicationService
                .snapshot(&project)
                .unwrap()
                .publication_metadata,
            Some(saved)
        );
    }

    #[test]
    fn desktop_publication_format_accepts_only_the_listed_ui_choices() {
        for (wire, expected) in [
            ("docx", DesktopPublicationFormat::Docx),
            ("word-contents", DesktopPublicationFormat::WordContents),
            ("epub", DesktopPublicationFormat::Epub),
            ("epub-vazirmatn", DesktopPublicationFormat::EpubVazirmatn),
        ] {
            let serialized = serde_json::Value::String(wire.into());
            let actual: DesktopPublicationFormat = serde_json::from_value(serialized).unwrap();
            assert_eq!(
                std::mem::discriminant(&actual),
                std::mem::discriminant(&expected)
            );
        }
        assert!(serde_json::from_str::<DesktopPublicationFormat>(r#""pdf""#).is_err());
    }

    #[test]
    fn desktop_translation_input_maps_all_bounded_application_knobs() {
        let config = TranslationConfig::from(TranslationInput {
            provider: "openai".into(),
            model: Some("gpt-test".into()),
            target_language: "fa".into(),
            style_profile: "literary".into(),
            adult_content_confirmed: false,
            max_chapters: Some(2),
        });
        assert_eq!(config.provider, "openai");
        assert_eq!(config.model.as_deref(), Some("gpt-test"));
        assert_eq!(config.target_language, "fa");
        assert_eq!(config.style_profile, "literary");
        assert_eq!(config.max_chapters, Some(2));
    }

    #[test]
    fn desktop_review_actions_never_invent_edit_values() {
        assert_eq!(
            parse_decision_action("approve").unwrap(),
            DecisionAction::Approve
        );
        assert_eq!(
            parse_decision_action("reject").unwrap(),
            DecisionAction::Reject
        );
        assert!(parse_decision_action("edit").is_err());
        assert!(parse_decision_action("apply").is_err());
    }
}
