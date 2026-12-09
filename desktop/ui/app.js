"use strict";

const invoke = window.__TAURI__.core.invoke;

const state = {
  projectRoot: null,
  sourcePath: null,
  sourceVerification: null,
  snapshot: null,
  translationRunning: false,
  progressTimer: null,
  literaryEvidence: null,
  literaryRequestEpoch: 0,
  pilotSummaryEpoch: 0,
  reviewProjectEpoch: 0,
  localLists: {},
  canonBasis: {},
  canonWrites: {},
  pilotSummary: null,
  pilotTarget: null,
  pilotChapter: null,
  pilotSelectionEpoch: 0,
  editorLoadEpoch: 0,
  editorLoadingIndex: null,
  previewSaving: false,
  browserWorkspaceStatus: null,
  publicationBusy: false,
  markdownEpubRecovery: null,
  exportCopyChecks: new Set(),
  publicationMetadata: null,
  publicationMetadataBusy: false,
  projectSelectionEpoch: 0,
  snapshotRequestEpoch: 0,
  editorTransferBusy: false,
  editorTransferMessage: null,
  chapterEditor: null,
  chapterDraftReview: null,
  chapterWritePending: false,
  chapterNavigationPending: false,
};

const $ = (id) => document.getElementById(id);

function fitSecondaryNavigation() {
  const tools = $("secondary-nav");
  if (!tools || typeof window.matchMedia !== "function") return;
  const narrow = window.matchMedia("(max-width: 720px)");
  function syncToolNavigation() {
    // Preserve the current tool and any keyboard focus when a window narrows.
    tools.open = !narrow.matches || tools.contains(document.activeElement)
      || Boolean(tools.querySelector('[aria-current="page"]'));
  }
  syncToolNavigation();
  narrow.addEventListener("change", syncToolNavigation);
}


function showNotice(message, kind = "success") {
  const node = $("notice");
  node.textContent = message;
  node.className = "notice " + kind;
  window.clearTimeout(showNotice.timer);
  showNotice.timer = window.setTimeout(() => {
    node.className = "notice hidden";
  }, 6500);
}

function errorMessage(error) {
  if (error && typeof error === "object") {
    const hint = error.recovery_hint && error.recovery_hint !== "none"
      ? " · recovery: " + error.recovery_hint
      : "";
    return (error.message || error.code || JSON.stringify(error)) + hint;
  }
  return String(error);
}

async function call(command, args = {}) {
  try {
    return await invoke(command, args);
  } catch (error) {
    showNotice(errorMessage(error), "error");
    throw error;
  }
}

function textNode(tag, value, className) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.textContent = value == null ? "" : String(value);
  return node;
}

function setView(name) {
  document.querySelectorAll(".nav-item").forEach((button) => {
    const active = button.dataset.view === name;
    button.classList.toggle("active", active);
    if (active) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  });
  document.querySelectorAll("[data-view-panel]").forEach((panel) => {
    panel.classList.toggle("active", panel.dataset.viewPanel === name);
  });
  const titles = {
    home: ["Project", "Open or create a translation project."],
    workflow: ["Workflow", "Explicit analysis, translation and publication stages."],
    review: ["Intelligence Review", "Human decisions over extracted literary intelligence."],
    canon: ["Canon", "Character voice and terminology that guide long-form continuity."],
    editor: ["Translation Editor", "Paragraph-level Persian revision with durable history."],
    literary: ["Literary Review", "Post-translation fidelity and naturalness evidence."],
    pilot: ["Pilot Review", "Bounded whole-book sampling with explicit local human decisions."],
    history: ["History", "Bounded audit history emitted by the application layer."],
    provider: ["Provider", "Session-only provider configuration; secrets are never stored in projects."],
  };
  const [title, subtitle] = titles[name] || titles.home;
  $("view-title").textContent = title;
  $("view-subtitle").textContent = subtitle;
}

function setProjectEnabled(enabled) {
  [
    "refresh-project", "pick-import-source", "run-analysis", "run-advanced",
    "start-translation", "resume-translation", "pause-translation",
    "refresh-review", "refresh-characters", "save-character", "refresh-glossary",
    "save-glossary", "load-chapter", "run-literary-review", "load-literary-review",
    "refresh-pilot-review", "refresh-history"
  ].forEach((id) => {
    $(id).disabled = !enabled;
  });
  updatePublicationControls(enabled);
  updateBookPreviewControls(enabled);
  updateEditorTransferButtons(enabled);
  refreshChapterSaveControls();
  $("import-source").disabled = !enabled || !state.sourcePath;
  $("record-pilot-review").disabled = !enabled || !state.pilotTarget;
  $("open-pilot-editor").disabled = !enabled || !state.pilotTarget;
}

// Keep aligned with the authored prose Markdown EPUB renderer limit.
const markdownEpubMaxChapters = 64;

function exportFormatAvailability(snapshot) {
  const format = snapshot?.source?.format?.toLowerCase();
  const target = snapshot?.translation?.target_language ?? snapshot?.target_language ?? "";
  const proseMarkdown = format === "md" || format === "markdown";
  const source = snapshot?.source;
  const isPersian = target.split("-")[0].toLowerCase() === "fa";
  const markdownTooLong = proseMarkdown && isPersian && source.state === "fresh"
    && Number.isSafeInteger(source.chapters) && source.chapters > markdownEpubMaxChapters;
  const authorsPersianEpub = (format === "txt" || proseMarkdown) && isPersian && !markdownTooLong;
  const preservesEpub = format === "epub";
  const options = new Set(["docx", "word-contents"]);
  if (preservesEpub || authorsPersianEpub) options.add("epub");
  if (authorsPersianEpub) options.add("epub-vazirmatn");
  let hint = "EPUB requires an EPUB source or a TXT or supported prose Markdown source translated into Persian.";
  if (!format) hint = "Import a source to see its EPUB options.";
  if (preservesEpub) hint = "Use plain EPUB to preserve the imported ebook. The embedded-font edition is for authored TXT or prose Markdown books.";
  if (markdownTooLong) hint = "EPUB from prose Markdown supports up to " + markdownEpubMaxChapters
    + " chapters. This source has " + source.chapters + ". Choose a Word format to keep the full book.";
  if (authorsPersianEpub) hint = proseMarkdown
    ? "Markdown export verifies title, chapters and plain prose first. Links, images and other markup are not flattened."
    : "Choose plain EPUB for reader fonts, or the Vazirmatn edition to include that font.";
  return { options, hint, authoredMarkdownEpub: authorsPersianEpub && proseMarkdown };
}

function isEpubEdition(format) {
  return format === "epub" || format === "epub-vazirmatn";
}

function readSourceVerification() {
  const check = state.sourceVerification;
  return check?.current() ? check : null;
}

function updateSourceVerification(enabled) {
  const check = readSourceVerification();
  const button = $("verify-source");
  button.disabled = !enabled || !state.snapshot?.source;
  // A native disabled button loses focus. Keep this in the tab order while
  // the check runs; the click handler already rejects duplicate requests.
  button.setAttribute("aria-disabled", String(button.disabled || Boolean(check?.pending)));
  const status = $("source-verification-status");
  const message = check?.message ?? "";
  if (status.textContent !== message) status.textContent = message;
}

function publicationSourceBlock(snapshot) {
  if (snapshot?.next_action === "import_book") return "Import the source book from Project before exporting.";
  const sourceState = snapshot?.source?.state;
  if (sourceState === "missing") return "The imported source copy is missing. Restore the original copy or reimport the source from Project.";
  if (sourceState === "stale") return "The imported source copy changed. Restore the original copy or reimport the source from Project.";
  if (snapshot?.next_action === "reimport_source") return "Reimport the source from Project before exporting.";
  if (snapshot === state.snapshot && readSourceVerification()?.mismatch) {
    return "The source did not match when checked. Restore the original copy and check it again from Project, or reimport.";
  }
  return "";
}

function publicationNextStep(snapshot, sourceBlock = publicationSourceBlock(snapshot)) {
  if (sourceBlock) return sourceBlock;
  const next = snapshot?.next_action;
  const progress = snapshot?.translation;
  if (progress?.state === "completed" && progress.completed_chapters === progress.total_chapters) return "";
  const completed = progress?.completed_chapters;
  const total = progress?.total_chapters;
  const counts = Number.isInteger(completed) && Number.isInteger(total) && total > 0
    ? " " + completed + " of " + total + " chapters saved." : "";
  if (progress?.state === "running") return "Translation is still running." + counts;
  if (next === "run_analysis") return "Run deterministic analysis before starting translation.";
  if (next === "review_intelligence") return "Finish the pending review in Intelligence Review before translating.";
  if (next === "start_translation") return "Start in the Translation section before exporting.";
  if (next === "resume_translation") return "Resume translation before exporting." + counts;
  return "";
}

function updateMarkdownEpubRecovery(enabled) {
  const operation = state.markdownEpubRecovery;
  if (operation && (!operation.current() || operation.format !== $("export-format").value)) {
    state.markdownEpubRecovery = null;
  }
  const offer = Boolean(enabled && state.markdownEpubRecovery && !state.publicationBusy &&
    !state.publicationMetadataBusy && !publicationSourceBlock(state.snapshot));
  const status = $("export-recovery-status");
  const message = offer ? "One chapter is too long for this Markdown EPUB. No new EPUB was saved. You can export the full saved book as DOCX." : "";
  if (status.textContent !== message) status.textContent = message;
  $("export-use-docx").hidden = !offer;
}

function updatePublicationControls(enabled) {
  updateSourceVerification(enabled);
  const format = $("export-format");
  const { options, hint, authoredMarkdownEpub } = exportFormatAvailability(state.snapshot);
  const busy = !enabled || state.publicationBusy || state.publicationMetadataBusy;
  $("export-epub").disabled = !options.has("epub");
  $("export-epub-vazirmatn").disabled = !options.has("epub-vazirmatn");
  if (format.value && !options.has(format.value)) format.value = "";
  $("export-format-hint").textContent = hint;
  const markdownHelp = $("export-markdown-help");
  markdownHelp.hidden = !enabled || !authoredMarkdownEpub || !isEpubEdition(format.value);
  if (markdownHelp.hidden) markdownHelp.open = false;
  const readiness = $("export-readiness");
  const sourceBlock = publicationSourceBlock(state.snapshot);
  const nextStep = publicationNextStep(state.snapshot, sourceBlock);
  if (readiness.textContent !== nextStep) readiness.textContent = nextStep;
  $("export-project").disabled = busy || Boolean(sourceBlock) || !options.has(format.value);
  format.disabled = busy;
  updateMarkdownEpubRecovery(enabled);
  updatePublicationMetadataControls();
}

function publicationMetadataDirty() {
  const view = state.publicationMetadata?.view;
  return Boolean(view && (
    $("publication-title").value !== (view.title ?? "")
    || $("publication-author").value !== (view.author ?? "")
  ));
}

function chapterPublicationDraftDirty() {
  const editor = state.chapterEditor;
  return currentChapterEditor(editor) &&
    ($("editor-chapter-title").value !== editor.savedTitle || editor.rows.some(isChapterRowDirty));
}

function updateExportDraftWarning(chapterDirty = chapterPublicationDraftDirty()) {
  const detailsDirty = state.publicationMetadata?.epoch === state.projectSelectionEpoch && publicationMetadataDirty();
  const message = chapterDirty && detailsDirty
    ? "Unsaved chapter edits and book details aren't included in exports. Use Save all edits and Save title and author to include them."
    : chapterDirty
    ? "Unsaved chapter edits aren't included in exports. Use Save all edits in Translation Editor to include them."
    : detailsDirty
    ? "Unsaved book details aren't included in exports. Use Save title and author to include them."
    : "";
  const warning = $("export-draft-warning");
  if (warning.textContent !== message) warning.textContent = message;
}

function updatePublicationMetadataControls() {
  const blocked = !state.publicationMetadata || state.publicationMetadataBusy || state.publicationBusy
    || state.previewSaving || state.chapterNavigationPending;
  $("publication-title").disabled = blocked;
  $("publication-author").disabled = blocked;
  $("save-publication-metadata").disabled = blocked || !publicationMetadataDirty();
  $("reload-publication-metadata").disabled = blocked;
  updateExportDraftWarning();
}

function renderPublicationMetadata(view, replaceDraft = false) {
  const prior = state.publicationMetadata;
  const sameProject = prior?.epoch === state.projectSelectionEpoch;
  const sameSource = sameProject && prior?.view.basis.imported_at === view?.basis.imported_at
    && prior?.view.basis.source_fingerprint === view?.basis.source_fingerprint;
  if (!replaceDraft && sameProject && publicationMetadataDirty()) return;
  if (!replaceDraft && sameSource && prior.view.basis.revision > view.basis.revision) return;
  state.publicationMetadata = view ? { view, epoch: state.projectSelectionEpoch } : null;
  $("publication-title").value = view?.title ?? "";
  $("publication-author").value = view?.author ?? "";
  $("publication-title").placeholder = view?.inherited_title ?? "";
  $("publication-author").placeholder = "Source credit";
  $("publication-metadata-status").textContent = view
    ? "Blank fields use the project title and source credit."
    : "Import a source other than EPUB to edit these details.";
  updatePublicationMetadataControls();
}

function withProjectNavigation(action, navigate, changingBook = false) {
  if (state.publicationMetadataBusy || publicationMetadataDirty()) {
    showNotice("Save the publication details or reload them before switching projects or importing a source.", "warning");
    return;
  }
  return withChapterNavigation(action, navigate, changingBook);
}

function previewHasPaper(profile) {
  return profile === "compact-paperback" || profile === "large-reading";
}

// Keep this prompt aligned with the renderer's MAX_WORKSPACE_CHAPTERS.
const browserWorkspaceMaxChapters = 100;
function browserWorkspaceExceedsChapterLimit() {
  return Boolean(state.projectRoot && state.snapshot?.translation?.total_chapters > browserWorkspaceMaxChapters);
}

function browserWorkspaceReady() {
  const translation = state.snapshot?.translation;
  return Boolean(state.projectRoot && !state.translationRunning && !browserWorkspaceExceedsChapterLimit() &&
    translation?.state === "completed" && !translation.context_stale &&
    translation.total_chapters > 0 && translation.completed_chapters === translation.total_chapters);
}

function browserWorkspaceHitSizeLimit() {
  const operation = state.browserWorkspaceStatus;
  return Boolean(operation?.sizeLimit && operation.selection.current());
}

function updateBrowserWorkspaceControl() {
  const ready = browserWorkspaceReady();
  $("save-browser-workspace").disabled = !ready || state.previewSaving || state.publicationMetadataBusy;
  const exceedsLimit = browserWorkspaceExceedsChapterLimit();
  const exceedsSizeLimit = browserWorkspaceHitSizeLimit();
  $("browser-workspace-single-chapter").hidden = !exceedsLimit && !exceedsSizeLimit;
  $("browser-workspace-help").textContent = exceedsLimit
    ? "A browser workspace can hold up to " + browserWorkspaceMaxChapters + " chapters. You can still save a translated chapter as a private offline editor."
    : exceedsSizeLimit ? "Save one translated chapter as a private offline editor instead."
      : ready ? "Choose a folder for the private copy. The app creates a new literary-browser-workspace folder there."
        : "Finish or refresh the saved translation before saving a browser workspace.";
  const status = $("browser-workspace-status");
  const operation = state.browserWorkspaceStatus;
  const message = operation?.selection.current() ? operation.message : "";
  if (status.textContent !== message) status.textContent = message;
  if (operation && !message) state.browserWorkspaceStatus = null;
}

function updateBookPreviewControls(enabled) {
  updateBrowserWorkspaceControl();
  const disabled = !enabled || state.previewSaving || state.publicationMetadataBusy;
  updatePublicationMetadataControls();
  const paper = $("preview-print-profile").value;
  const hasPaper = previewHasPaper(paper);
  $("save-book-preview").disabled = disabled;
  $("preview-print-profile").disabled = disabled;
  $("preview-font").disabled = disabled;
  const flow = $("preview-chapter-layout");
  flow.disabled = disabled || !hasPaper;
  const paragraphs = $("preview-paragraph-style");
  paragraphs.disabled = disabled || !hasPaper;
  const printText = $("preview-print-text");
  printText.disabled = disabled || !hasPaper;
  $("preview-tighter-b5").disabled = paper !== "large-reading";
  if (paper !== "large-reading" && printText.value === "tighter-b5") {
    printText.value = "profile-default";
  }
  const sceneBreak = $("preview-scene-break");
  sceneBreak.disabled = disabled || !hasPaper;
  const margins = $("preview-print-margins");
  margins.disabled = disabled || !hasPaper;
  const folios = $("preview-print-folios");
  const isPrintBook = hasPaper && flow.value === "print-book";
  folios.disabled = disabled || !isPrintBook;
  if (!isPrintBook) folios.value = "centered";
  if (!hasPaper) {
    flow.value = "continuous";
    paragraphs.value = "spaced";
    printText.value = "profile-default";
    sceneBreak.value = "as-authored";
    margins.value = "balanced";
  }
}

function updateEditorTransferButtons(enabled) {
  const disabled = !enabled || state.editorTransferBusy || state.chapterWritePending || state.chapterNavigationPending;
  $("save-editor-file").disabled = disabled;
  $("apply-editor-packet").disabled = disabled;
  const status = $("editor-transfer-status");
  const pending = state.editorTransferMessage;
  const message = pending?.selection.current() ? pending.message : "";
  if (status.textContent !== message) status.textContent = message;
}

function snapshotItem(label, value, { manuscriptTitle = false } = {}) {
  const item = document.createElement("div");
  item.className = "snapshot-item";
  const valueNode = textNode("strong", value);
  if (manuscriptTitle) valueNode.dir = "auto";
  item.append(textNode("small", label), valueNode);
  return item;
}

function omittedEpubImageCount(record) {
  const count = record?.epub_figures_omitted;
  return record?.format === "docx" && Number.isSafeInteger(count) && count > 0 ? count : 0;
}

function wordFootnotesAsText(record) {
  return record?.format === "docx" && record.docx_footnotes_as_text === true;
}

function wordEndnotesAsText(record) {
  return record?.format === "docx" && record.docx_endnotes_as_text === true;
}

function publicationSnapshotValue(record) {
  if (!record) return "Not created";
  const omitted = omittedEpubImageCount(record);
  const footnotes = record.epub_footnotes_as_text ? " · EPUB footnotes stay in text" : "";
  const images = omitted ? " · " + omitted + (omitted === 1 ? " EPUB image omitted" : " EPUB images omitted") : "";
  const endnotes = wordEndnotesAsText(record) ? " · Endnotes are plain text" : "";
  const wordFootnotes = wordFootnotesAsText(record) ? " · Recovered Word footnotes are plain text" : "";
  const label = record.format + " · " + record.relative_path + footnotes + wordFootnotes + endnotes + images;
  if (record.copy_state === "unavailable") return label + " · Unavailable";
  if (record.exists === false) return label + " · Missing";
  if (record.copy_state === "changed_outside_project") {
    return label + (record.stale ? " · Previous copy" : "") + " · Changed outside the project";
  }
  return record.stale ? label + " · Previous copy; regenerate to include saved edits" : label;
}

function publicationRecords(snapshot) {
  return snapshot?.exports?.length ? snapshot.exports : (snapshot?.export ? [snapshot.export] : []);
}

function publicationCopyKey(snapshot) {
  return JSON.stringify([snapshot?.project_id, snapshot?.root,
    publicationRecords(snapshot).map((record) => [
      record.relative_path, record.created_at, Boolean(record.stale), record.exists, record.copy_state,
    ])]);
}

function clearExportCopyCheck() {
  $("export-copy-status").textContent = "";
  $("export-copy-results").replaceChildren();
}

function updateExportCopyCheck() {
  const button = $("verify-export-copies");
  button.disabled = !state.projectRoot || state.publicationBusy || !publicationRecords(state.snapshot).length;
  // A read already in flight must not move keyboard focus away from the check.
  button.setAttribute("aria-disabled", String(button.disabled || state.exportCopyChecks.has(state.projectRoot)));
}

function markPublicationOlder(projectRoot, publicationMetadata = null) {
  if (state.projectRoot !== projectRoot) return;
  state.snapshotRequestEpoch++;
  $("export-result").textContent = "";
  const snapshot = state.snapshot;
  const previous = snapshot?.export;
  const records = publicationRecords(snapshot);
  if (!snapshot || (!records.some((record) => !record.stale) && !publicationMetadata)) return;
  const needsExport = previous && snapshot.status === "exported";
  renderSnapshot({
    ...snapshot,
    status: needsExport ? "ready_to_export" : snapshot.status,
    next_action: needsExport ? "export" : snapshot.next_action,
    publication_metadata: publicationMetadata ?? snapshot.publication_metadata,
    export: previous ? { ...previous, stale: true } : null,
    exports: records.map((record) => ({ ...record, stale: true })),
  });
}

const projectStatusLabels = Object.freeze({
  empty: "No source imported",
  imported: "Source imported",
  analyzed: "Analysis complete",
  needs_review: "Review needed",
  ready_to_translate: "Ready to translate",
  translating: "Translating",
  paused: "Translation paused",
  translation_complete: "Translation complete",
  ready_to_export: "Ready to export",
  exported: "Exported",
  error: "Needs attention",
});
const nextActionLabels = Object.freeze({
  import_book: "Import the source book",
  run_analysis: "Run deterministic analysis",
  review_intelligence: "Review literary details",
  configure_provider: "Configure the translation provider",
  start_translation: "Start translation",
  resume_translation: "Resume translation",
  review_translation: "Review the translation",
  reimport_source: "Reimport the source book",
  export: "Export Word or EPUB",
  none: "No action needed",
});

function projectDisplayLabel(labels, value, fallback) {
  return Object.hasOwn(labels, value) ? labels[value] : (enumLabel(value) || fallback);
}

function renderSnapshot(snapshot) {
  // A rendered authoritative snapshot supersedes older pending status reads.
  state.snapshotRequestEpoch++;
  if (publicationCopyKey(state.snapshot) !== publicationCopyKey(snapshot)) clearExportCopyCheck();
  state.snapshot = snapshot;
  const noProject = !snapshot;
  $("library-welcome").hidden = !noProject;
  for (const id of ["workspace-overview", "workspace-source", "refresh-project"]) $(id).hidden = noProject;
  updateBrowserWorkspaceControl();
  refreshChapterNavigationControls();
  updatePublicationControls(Boolean(state.projectRoot));
  updateExportCopyCheck();
  renderPublicationMetadata(snapshot?.publication_metadata ?? null);
  $("current-project").textContent = snapshot ? snapshot.name : "None";
  const statusText = snapshot ? projectDisplayLabel(projectStatusLabels, snapshot.status, "Status unavailable") : "No project";
  $("status-pill").textContent = statusText;
  $("status-pill").className = snapshot ? "status-pill" : "status-pill muted";

  const grid = $("snapshot-grid");
  grid.replaceChildren();
  if (!snapshot) {
    grid.className = "snapshot-grid empty-state";
    grid.textContent = "Open a project to see its state.";
    $("warnings").replaceChildren();
    return;
  }
  grid.className = "snapshot-grid";
  grid.append(
    snapshotItem("Status", statusText),
    snapshotItem("Next action", projectDisplayLabel(nextActionLabels, snapshot.next_action, "Check project status")),
    snapshotItem("Target language", snapshot.target_language),
    snapshotItem("Source", snapshot.source ? snapshot.source.title : "Not imported", { manuscriptTitle: true }),
    snapshotItem("Review", snapshot.review.total + " total · " + snapshot.review.pending + " pending"),
    snapshotItem("Canon", snapshot.canon.characters + " characters · " + snapshot.canon.glossary_entries + " terms"),
    snapshotItem(
      "Translation",
      snapshot.translation
        ? snapshot.translation.completed_chapters + "/" + snapshot.translation.total_chapters + " chapters"
        : "Not started"
    ),
  );
  const publications = publicationRecords(snapshot);
  if (!publications.length) grid.append(snapshotItem("Export", publicationSnapshotValue(null)));
  publications.forEach((record, index) => {
    grid.append(snapshotItem(index === 0 ? "Latest export" : "Other export", publicationSnapshotValue(record)));
  });

  const warnings = $("warnings");
  warnings.replaceChildren();
  (snapshot.warnings || []).forEach((warning) => {
    warnings.append(textNode("div", warning, "warning"));
  });

  if (snapshot.translation) renderProgress(snapshot.translation);
}

function renderSelectedProject(snapshot) {
  clearExportCopyCheck();
  // A new book or successfully replaced source must not inherit old progress.
  if (!snapshot.translation) renderProgress(null);
  renderSnapshot(snapshot);
}

function captureProjectSelection() {
  const projectRoot = state.projectRoot;
  const epoch = state.projectSelectionEpoch;
  return projectRoot ? {
    projectRoot,
    current: () => state.projectRoot === projectRoot && state.projectSelectionEpoch === epoch,
  } : null;
}

// A native operation can finish after the open book (or its imported source)
// changed. Its writes belong to the requested root; its UI effects do too.
async function withProjectResponse(command, args, apply, selection = captureProjectSelection()) {
  if (!selection?.current()) return false;
  try {
    const payload = args === null ? undefined : { ...args, projectRoot: selection.projectRoot };
    const result = await invoke(command, payload);
    if (!selection.current()) return false;
    await apply(result, selection);
    return selection.current();
  } catch (error) {
    if (selection.current()) showNotice(errorMessage(error), "error");
    return false;
  }
}

async function refreshSnapshot(selection = captureProjectSelection(), onError = null) {
  if (!selection?.current()) return false;
  const epoch = ++state.snapshotRequestEpoch;
  const current = () => selection.current() && epoch === state.snapshotRequestEpoch;
  try {
    const snapshot = await invoke("open_project", { projectRoot: selection.projectRoot });
    if (!current()) return false;
    renderSnapshot(snapshot);
    return true;
  } catch (error) {
    if (current()) {
      if (onError) onError(error);
      else showNotice(errorMessage(error), "error");
    }
    return false;
  }
}

function renderProgress(progress) {
  if (!progress) {
    $("progress-bar").style.width = "0%";
    $("progress-label").textContent = "Not started";
    return;
  }
  const percent = Math.max(0, Math.min(1, Number(progress.percent || 0)));
  $("progress-bar").style.width = (percent * 100).toFixed(1) + "%";
  const completed = progress.completed_chapters ?? 0;
  const total = progress.total_chapters ?? 0;
  const stage = ({ not_started: "Not started", running: "Translating", paused: "Paused",
    completed: "Completed", failed: "Needs attention" })[progress.state] || "Progress unavailable";
  $("progress-label").textContent = stage + " · " + completed + " of " + total
    + (total === 1 ? " chapter saved" : " chapters saved");
}

function numberOrNull(id) {
  const value = $(id).value.trim();
  if (!value) return null;
  const number = Number(value);
  return Number.isFinite(number) && number > 0 ? Math.floor(number) : null;
}

function nonNegativeNumberOrNull(id) {
  const value = $(id).value.trim();
  if (!value) return null;
  const number = Number(value);
  return Number.isFinite(number) && number >= 0 ? Math.floor(number) : null;
}

function enumLabel(value) {
  return String(value || "")
    .split("_")
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(" ");
}

function optionalSpan(startId, endId, label) {
  const startRaw = $(startId).value.trim();
  const endRaw = $(endId).value.trim();
  if (!startRaw && !endRaw) return null;
  if (!startRaw || !endRaw) {
    throw new Error(label + " span needs both start and end offsets.");
  }
  const start = Number(startRaw);
  const end = Number(endRaw);
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || end <= start) {
    throw new Error(label + " span must use non-negative integer offsets with end greater than start.");
  }
  return {
    start_char: start,
    end_char: end,
  };
}

function translationInput() {
  return {
    provider: $("translation-provider").value,
    model: $("translation-model").value.trim() || null,
    targetLanguage: $("target-language").value.trim() || "fa",
    styleProfile: $("style-profile").value,
    adultContentConfirmed: $("adult-confirmed").checked,
    maxChapters: numberOrNull("translation-max"),
  };
}

async function pollProgress(selection) {
  const current = () => selection.current() && state.translationRunning === selection
    && state.progressTimer !== null;
  if (!current()) return;
  try {
    const progress = await invoke("get_progress", { projectRoot: selection.projectRoot });
    if (current()) renderProgress(progress);
  } catch (_) {
    // A progress artifact may not exist during the first instant of a run.
  }
}

function startProgressPolling(selection) {
  stopProgressPolling();
  state.progressTimer = window.setInterval(() => pollProgress(selection), 1000);
}

function stopProgressPolling() {
  if (state.progressTimer !== null) {
    window.clearInterval(state.progressTimer);
    state.progressTimer = null;
  }
}

async function runTranslation(command) {
  const selection = captureProjectSelection();
  if (!selection || state.translationRunning) return;
  state.translationRunning = selection;
  updateBrowserWorkspaceControl();
  startProgressPolling(selection);
  try {
    await withProjectResponse(command, { input: translationInput() }, async (progress) => {
      stopProgressPolling();
      renderProgress(progress);
      if (!await refreshSnapshot(selection) || !selection.current()) return;
      invalidatePilotUi("Translation changed. Refresh the pilot review before recording another decision.");
      showNotice(command === "start_translation" ? "Translation run completed." : "Translation resume completed.");
    }, selection);
  } finally {
    state.translationRunning = false;
    updateBrowserWorkspaceControl();
    stopProgressPolling();
  }
}

const canonFields = {
  character: ["character-name", "character-voice", "character-personality"],
  glossary: ["glossary-source", "glossary-target", "glossary-context"],
};

function canonValues(kind) {
  return canonFields[kind].map((id) => $(id).value);
}

function canonDirty(kind) {
  const basis = state.canonBasis[kind] ?? ["", "", ""];
  return canonValues(kind).some((value, i) => value !== basis[i]);
}

function setCanonBasis(kind, values, show = true) {
  state.canonBasis[kind] = values;
  if (show) canonFields[kind].forEach((id, i) => { $(id).value = values[i]; });
}

async function pickCanonEntry(kind, values, current) {
  if (!current() || state.chapterNavigationPending || state.canonWrites[kind]) return;
  if (canonDirty(kind) && !await confirmDiscard("Opening another canon entry will discard this draft.")) return;
  if (current()) setCanonBasis(kind, values);
}

function resetLocalProjectPanels() {
  state.localLists = {};
  state.canonWrites = {};
  setCanonBasis("character", ["", "", ""]);
  setCanonBasis("glossary", ["", "", ""]);
  $("review-status-filter").value = "";
  for (const id of ["review-list", "character-list", "glossary-list", "history-list"]) {
    const list = $(id);
    list.className = "list empty-state";
    list.textContent = "Refresh to load this project's records.";
  }
}

function loadLocalList(key, command, args, render, project = captureProjectSelection()) {
  if (!project?.current()) return false;
  const ticket = {};
  state.localLists[key] = ticket;
  const current = () => project.current() && state.localLists[key] === ticket;
  return withProjectResponse(command, args, (items) => render(items, current, project), {
    projectRoot: project.projectRoot, current,
  });
}

function renderReviewItems(items, current, project) {
  const list = $("review-list");
  list.replaceChildren();
  if (!items.length) {
    list.className = "list empty-state";
    list.textContent = "No matching review items.";
    return;
  }
  list.className = "list";
  items.forEach((item) => {
    const row = document.createElement("div");
    row.className = "list-row";
    row.append(textNode("strong", item.subject));
    row.append(textNode("div", item.kind + " · " + item.status + " · rev " + item.revision + " · " + item.evidence_count + " evidence", "meta"));
    const actions = document.createElement("div");
    actions.className = "actions";
    const candidates = item.status === "pending"
      ? [["approve", "Approve"], ["reject", "Reject"], ["defer", "Defer"]]
      : [["reopen", "Reopen"]];
    candidates.forEach(([action, label]) => {
      const button = textNode("button", label);
      button.addEventListener("click", async () => {
        if (!current() || button.disabled) return;
        const reviewer = $("reviewer-name").value.trim() || "desktop-user";
        button.disabled = true;
        try {
          await withProjectResponse("decide_review_item", {
            itemId: item.id, action, reviewer, reason: "desktop review decision",
          }, async () => {
            if (current()) await loadReviewItems(project);
            if (project.current()) await refreshSnapshot(project);
          }, project);
        } finally {
          if (current()) button.disabled = false;
        }
      });
      actions.append(button);
    });
    row.append(actions);
    list.append(row);
  });
}

function loadReviewItems(project) {
  const statusFilter = $("review-status-filter").value || null;
  return loadLocalList("review", "list_review_items", { kindFilter: null, statusFilter }, renderReviewItems, project);
}

function renderCharacters(items, current) {
  const list = $("character-list");
  list.replaceChildren();
  if (!items.length) {
    list.append(textNode("div", "No canonical characters yet.", "empty-state"));
    return;
  }
  items.forEach((item) => {
    const row = document.createElement("button");
    row.className = "list-row";
    row.append(textNode("strong", item.name));
    row.append(textNode("div", item.voice_notes || "No voice notes", "meta"));
    row.addEventListener("click", () => pickCanonEntry("character", [item.name ?? "", item.voice_notes ?? "", item.personality_notes ?? ""], current));
    list.append(row);
  });
}

function loadCharacters(project) {
  return loadLocalList("character", "list_characters", {}, renderCharacters, project);
}
function renderGlossary(items, current) {
  const list = $("glossary-list");
  list.replaceChildren();
  if (!items.length) {
    list.append(textNode("div", "No canonical terminology yet.", "empty-state"));
    return;
  }
  items.forEach((item) => {
    const row = document.createElement("button");
    row.className = "list-row";
    row.append(textNode("strong", item.source_term + " → " + item.preferred_translation));
    row.append(textNode("div", item.context || "No context note", "meta"));
    row.addEventListener("click", () => pickCanonEntry("glossary", [item.source_term ?? "", item.preferred_translation ?? "", item.context ?? ""], current));
    list.append(row);
  });
}

function loadGlossary(project) {
  return loadLocalList("glossary", "list_glossary_entries", {}, renderGlossary, project);
}
function chapterFindMatches(editor, query) {
  if (!currentChapterEditor(editor) || !query) return [];
  return editor.rows.flatMap((row, index) =>
    (row.paragraph.source || "").includes(query) || row.textarea.value.includes(query) ? [index] : []);
}

function setChapterFindTarget(editor, index) {
  if (!currentChapterEditor(editor) || editor.findIndex === index) return;
  const previous = editor.rows[editor.findIndex];
  if (previous) previous.block.className = previous.baseClassName;
  editor.findIndex = index;
  const row = editor.rows[index];
  if (row) row.block.className = row.baseClassName + " chapter-find-match";
}

function refreshChapterFind() {
  const editor = state.chapterEditor;
  const input = $("chapter-find-text");
  const ready = currentChapterEditor(editor) && !state.chapterNavigationPending;
  input.disabled = !ready;
  const query = input.value.trim();
  const hits = ready ? chapterFindMatches(editor, query) : [];
  $("chapter-find-next").disabled = $("chapter-find-previous").disabled = !hits.length;
  const active = hits.indexOf(editor?.findIndex);
  if (active < 0 && currentChapterEditor(editor)) setChapterFindTarget(editor, null);
  const message = !ready || !query ? "" : active >= 0
    ? `Match ${active + 1} of ${hits.length} · paragraph ${editor.findIndex + 1}`
    : hits.length ? `${hits.length} matching paragraph${hits.length === 1 ? "" : "s"}`
    : "No match in this chapter.";
  const status = $("chapter-find-status");
  if (status.textContent !== message) status.textContent = message;
  return hits;
}

function moveChapterFind(step) {
  const editor = state.chapterEditor;
  const hits = refreshChapterFind();
  if (!hits.length) return;
  const active = hits.indexOf(editor.findIndex);
  const next = active < 0 ? (step > 0 ? 0 : hits.length - 1)
    : (active + step + hits.length) % hits.length;
  const index = hits[next];
  setChapterFindTarget(editor, index);
  editor.rows[index].block.scrollIntoView({ block: "center" });
  refreshChapterFind();
}

$("chapter-find-text").addEventListener("input", () => {
  setChapterFindTarget(state.chapterEditor, null);
  refreshChapterFind();
});
$("chapter-find-text").addEventListener("keydown", (event) => {
  if (event.key !== "Enter" || event.isComposing) return;
  event.preventDefault();
  moveChapterFind(event.shiftKey ? -1 : 1);
});
$("chapter-find-previous").addEventListener("click", () => moveChapterFind(-1));
$("chapter-find-next").addEventListener("click", () => moveChapterFind(1));

function clearChapterEditor() {
  clearChapterDraftDialog();
  state.editorLoadEpoch++;
  state.editorLoadingIndex = null;
  state.chapterEditor = null;
  $("editor-chapter-index").value = "1";
  $("chapter-find-text").value = "";
  $("editor-chapter-title").value = "";
  refreshChapterSaveControls();
  $("chapter-meta").replaceChildren();
  const editor = $("paragraph-editor");
  editor.className = "paragraph-editor empty-state";
  editor.textContent = "Load a translated chapter.";
}

function currentChapterEditor(editor) {
  return editor != null && state.chapterEditor === editor && state.projectRoot === editor.projectRoot;
}

function pendingPublicationSplit(row) {
  return row.layoutCheckbox && row.layoutCheckbox.checked !== Boolean(row.paragraph.publication_split)
    ? row.layoutCheckbox.checked : undefined;
}

function isChapterRowDirty(row) {
  return row.textarea.value !== row.paragraph.translated || pendingPublicationSplit(row) !== undefined;
}

function capturedParagraphEdit(row) {
  const split = pendingPublicationSplit(row);
  return {
    paragraph_id: row.paragraph.paragraph_id,
    expected_text: row.paragraph.translated,
    expected_revision_count: row.revisionCount,
    new_text: row.textarea.value,
    ...(split === undefined ? {} : { publication_split: split }),
  };
}

function previousParagraphDraft(paragraph, hasLayoutControl) {
  const revision = paragraph.revisions.at(-1);
  if (!revision || revision.new !== paragraph.translated
      || typeof revision.previous !== "string" || !revision.previous.trim()) return null;

  const currentSplit = Boolean(paragraph.publication_split);
  const change = revision.publication_split_change;
  if (change != null && (!hasLayoutControl || change.new !== currentSplit
      || typeof change.previous !== "boolean" || change.previous === change.new)) return null;

  const split = change?.previous ?? currentSplit;
  return revision.previous !== paragraph.translated || split !== currentSplit
    ? {text: revision.previous, split} : null;
}

function canLoadPreviousDraft(editor, row) {
  return currentChapterEditor(editor) && !state.chapterWritePending && !state.editorTransferBusy
    && !state.chapterNavigationPending && !editor.batchStale && !row.stale
    && row.previousDraft != null && !isChapterRowDirty(row);
}

function refreshPreviousDraftControl(editor, row) {
  row.restore.hidden = row.previousDraft == null;
  row.restore.disabled = !canLoadPreviousDraft(editor, row);
}

function recordSavedParagraph(row, newText, split) {
  row.previousDraft = row.paragraph.translated.trim() ? {
    text: row.paragraph.translated, split: Boolean(row.paragraph.publication_split),
  } : null;
  row.paragraph.translated = newText;
  if (split !== undefined) row.paragraph.publication_split = split;
  row.revisionCount++;
}

function sourceChapterCount() {
  const count = state.snapshot?.source?.chapters ?? state.snapshot?.translation?.total_chapters;
  return Number.isSafeInteger(count) && count > 0 ? count : null;
}

function refreshChapterNavigationControls() {
  const editor = state.chapterEditor;
  const index = currentChapterEditor(editor) ? editor.chapter.chapter_index : null;
  const total = sourceChapterCount();
  const blocked = state.chapterNavigationPending || state.chapterWritePending || state.editorTransferBusy;
  $("chapter-previous").disabled = blocked || index == null || index <= 0;
  $("chapter-next").disabled = blocked || index == null || total == null || index + 1 >= total;
  $("load-chapter").disabled = !state.projectRoot || blocked;
  $("editor-chapter-index").readOnly = state.chapterNavigationPending;
  const position = state.editorLoadingIndex != null ? `Loading chapter ${state.editorLoadingIndex + 1}…`
    : index == null ? "" : `Chapter ${index + 1}${total == null ? "" : ` of ${total}`}`;
  if ($("chapter-position").textContent !== position) $("chapter-position").textContent = position;
}

function refreshChapterDraftControl() {
  const dirty = chapterPublicationDraftDirty();
  $("view-chapter-drafts").disabled = !dirty || state.chapterNavigationPending
    || state.chapterWritePending || state.editorTransferBusy;
  updateExportDraftWarning(dirty);
}

function clearChapterDraftDialog() {
  state.chapterDraftReview = null;
  const dialog = $("chapter-drafts");
  if (dialog.open) dialog.close();
  $("chapter-draft-items").replaceChildren();
  clearChapterDraftComparison();
  $("chapter-drafts-refresh-status").textContent = "";
  $("refresh-keep-chapter-drafts").disabled = true;
}

$("editor-chapter-title").addEventListener("input", refreshChapterDraftControl);
$("chapter-drafts").addEventListener("close", () => {
  if (!$("chapter-drafts").open) clearChapterDraftDialog();
});

$("view-chapter-drafts").addEventListener("click", () => {
  refreshChapterDraftControl();
  const dialog = $("chapter-drafts");
  if ($("view-chapter-drafts").disabled || dialog.open) return;
  if (typeof dialog.showModal !== "function") {
    showNotice("Draft review is unavailable here. Copy your edits directly from the chapter.", "warning");
    return;
  }
  const editor = state.chapterEditor;
  const items = $("chapter-draft-items");
  const title = $("editor-chapter-title").value;
  const fields = [];
  if (title !== editor.savedTitle) fields.push({ label: "Chapter title", value: title });
  editor.rows.forEach((row, index) => {
    if (!isChapterRowDirty(row)) return;
    const label = `Paragraph ${index + 1}`;
    const layout = row.layoutCheckbox == null ? null : row.layoutCheckbox.checked;
    fields.push({
      label: layout == null ? label : `${label} · output split ${layout ? "on" : "off"}`,
      value: row.textarea.value,
    });
  });
  items.replaceChildren(...fields.map(({label, value}) => chapterDraftField(label, value)));
  $("chapter-drafts-title").textContent = `Unsaved edits in Chapter ${editor.chapter.chapter_index + 1}`;
  try {
    dialog.showModal();
    state.chapterDraftReview = {editor, selection: captureProjectSelection()};
    $("refresh-keep-chapter-drafts").disabled = !editor.chapter.generation || !editor.projectId;
  } catch {
    clearChapterDraftDialog();
    showNotice("Draft review could not open. Copy your edits directly from the chapter.", "warning");
  }
});

// Browser/OS assistance is not needed for unpublished manuscript text.
function disableManuscriptTextAssistance(input) {
  input.setAttribute("translate", "no");
  input.setAttribute("autocomplete", "off");
  input.setAttribute("autocapitalize", "off");
  input.setAttribute("autocorrect", "off");
  input.setAttribute("spellcheck", "false");
  input.setAttribute("writingsuggestions", "false");
}

function chapterDraftField(label, value) {
  const panel = textNode("div", "", "chapter-draft-item");
  const text = document.createElement("textarea");
  text.dir = "auto";
  text.readOnly = true;
  disableManuscriptTextAssistance(text);
  text.value = value;
  text.setAttribute("aria-label", label);
  const select = textNode("button", "Select text");
  select.type = "button";
  select.setAttribute("aria-label", `Select text: ${label}`);
  select.addEventListener("click", () => { text.focus(); text.select(); });
  const field = document.createElement("label");
  field.append(textNode("strong", label), text);
  panel.append(field, select);
  return panel;
}

function clearChapterDraftComparison() {
  if (state.chapterDraftReview) state.chapterDraftReview.resolution = null;
  $("chapter-draft-conflicts").replaceChildren();
  const apply = $("apply-chapter-draft-choices");
  apply.hidden = true;
  apply.disabled = true;
}

function renderChapterDraftConflicts(review, latestChapter, overlaps) {
  const resolution = {latestChapter, draftSignature: chapterDraftSignature(review.editor), choices: []};
  review.resolution = resolution;
  const apply = $("apply-chapter-draft-choices");
  apply.hidden = false;
  apply.disabled = true;
  const comparison = overlaps.map(({index, label, old, latest, oldSplit, latestSplit}) => {
    const details = textNode("details", "", "chapter-draft-conflict");
    const identical = old === latest && oldSplit === latestSplit;
    details.append(textNode("summary", `Compare saved versions: ${label}`));
    if (identical) {
      details.append(textNode("p",
        "The revision history changed, even though the saved values match. Review before copying or reloading.",
        "meta"));
    }
    const splitLabel = (label, state) => state == null ? label : `${label} · output split ${state ? "on" : "off"}`;
    const fields = textNode("div", "", "chapter-draft-comparison");
    fields.append(
      chapterDraftField(splitLabel(`${label} originally opened`, oldSplit), old),
      chapterDraftField(splitLabel(`${label} saved now`, latestSplit), latest)
    );
    details.append(fields);
    const select = document.createElement("select");
    select.setAttribute("aria-label", `Resolution for ${label}`);
    for (const [value, label] of [["", "Choose a version"], ["draft", "Keep my version as a draft"],
      ["saved", "Use latest saved version (drop my draft for this field)"]]) {
      const option = textNode("option", label);
      option.value = value;
      select.append(option);
    }
    select.value = "";
    select.addEventListener("change", () => {
      if (state.chapterDraftReview === review && review.resolution === resolution) {
        apply.disabled = resolution.choices.some(({select}) => !isChapterResolutionChoice(select.value));
      }
    });
    resolution.choices.push({index, select});
    const choice = document.createElement("label");
    choice.append(textNode("span", "Version to put in the editor"), select);
    details.append(choice);
    return details;
  });
  const area = $("chapter-draft-conflicts");
  area.replaceChildren(textNode("p", "Compare the overlapping versions and choose for each field. Applying choices does not save the chapter.", "meta"), ...comparison);
}

function sameChapterDraftBasis(old, latest) {
  const keys = ["generation", "chapter_id", "source_fingerprint", "context_fingerprint",
    "translation_plan_fingerprint"];
  return latest?.chapter_index === old.chapter_index && keys.every(
    key => typeof old[key] === "string" && old[key].length > 0 && latest[key] === old[key]);
}

function sameDraftParagraphBaseline(row, paragraph) {
  return row.paragraph.translated === paragraph.translated
    && Boolean(row.paragraph.publication_split) === Boolean(paragraph.publication_split)
    && row.revisionCount === paragraph.revisions.length;
}

function currentChapterDraftReview(review) {
  return state.chapterDraftReview === review && $("chapter-drafts").open
    && review?.selection?.current() && currentChapterEditor(review.editor)
    && state.snapshot?.project_id === review.editor.projectId;
}

function validChapterDraftSnapshot(editor, latest) {
  return sameChapterDraftBasis(editor.chapter, latest)
    && typeof (latest.translated_title ?? latest.title) === "string"
    && (latest.title_revisions == null || Array.isArray(latest.title_revisions))
    && Array.isArray(latest.paragraphs) && latest.paragraphs.length === editor.rows.length
    && latest.paragraphs.every((p, index) => p?.paragraph_id
      && p.paragraph_id === editor.rows[index].paragraph.paragraph_id
      && typeof p.translated === "string" && Array.isArray(p.revisions))
    && new Set(latest.paragraphs.map(p => p.paragraph_id)).size === editor.rows.length;
}

function chapterSavedSignature(chapter) {
  return JSON.stringify([chapter.translated_title ?? chapter.title, chapter.title_revisions?.length || 0,
    chapter.paragraphs.map(p => [p.paragraph_id, p.source, p.source_block_id, p.translated,
      Boolean(p.publication_split), p.revisions.length])]);
}

function chapterDraftSignature(editor) {
  return JSON.stringify([$("editor-chapter-title").value,
    editor.rows.map(row => [row.textarea.value, row.layoutCheckbox?.checked])]);
}

function isChapterResolutionChoice(value) {
  return value === "draft" || value === "saved";
}

function installRefreshedChapter(editor, latest, title, drafts, savedChanged, message) {
  renderChapter(latest, null, editor.projectRoot);
  const refreshed = state.chapterEditor;
  if (title !== null) $("editor-chapter-title").value = title;
  for (const draft of drafts) {
    const row = refreshed.rows[draft.index];
    row.textarea.value = draft.text;
    if (draft.split !== undefined && row.layoutCheckbox) row.layoutCheckbox.checked = draft.split;
  }
  refreshChapterSaveControls();
  if (savedChanged) {
    markPublicationOlder(editor.projectRoot);
    invalidatePilotUi("The saved chapter changed. Refresh pilot review before inspecting it again.");
  }
  $("editor-chapter-title").focus();
  showNotice(message, "info");
}

$("apply-chapter-draft-choices").addEventListener("click", async () => {
  const review = state.chapterDraftReview;
  const resolution = review?.resolution;
  const apply = $("apply-chapter-draft-choices");
  const refresh = $("refresh-keep-chapter-drafts");
  const status = $("chapter-drafts-refresh-status");
  const current = () => currentChapterDraftReview(review) && review.resolution === resolution;
  const busy = () => state.chapterWritePending || state.chapterNavigationPending || state.editorTransferBusy;
  if (apply.disabled || refresh.disabled || !resolution || !current() || busy()) return;
  const choices = new Map(resolution.choices.map(({index, select}) => [index, select.value]));
  if (!choices.size || [...choices.values()].some(value => !isChapterResolutionChoice(value))) return;
  const editor = review.editor;
  apply.disabled = true;
  refresh.disabled = true;
  for (const {select} of resolution.choices) select.disabled = true;
  status.textContent = "Checking the saved versions again…";
  try {
    const latest = await invoke("get_translated_chapter", {
      projectRoot: editor.projectRoot, chapterIndex: editor.chapter.chapter_index,
    });
    if (!current()) return;
    if (busy() || !validChapterDraftSnapshot(editor, latest)
        || chapterSavedSignature(latest) !== chapterSavedSignature(resolution.latestChapter)
        || chapterDraftSignature(editor) !== resolution.draftSignature) {
      clearChapterDraftComparison();
      status.textContent = "The chapter or drafts changed again. Review the saved versions again; nothing was applied.";
      return;
    }
    const draftTitle = $("editor-chapter-title").value;
    const title = draftTitle !== editor.savedTitle && choices.get(-1) !== "saved" ? draftTitle : null;
    const drafts = editor.rows.flatMap((row, index) =>
      isChapterRowDirty(row) && choices.get(index) !== "saved"
        ? [{index, text: row.textarea.value, split: row.layoutCheckbox?.checked}]
        : []);
    installRefreshedChapter(editor, latest, title, drafts, true,
      "Choices applied to the editor. Nothing was saved; use Save all edits to commit your drafts.");
  } catch (error) {
    if (current()) {
      clearChapterDraftComparison();
      status.textContent = "The saved versions could not be verified. Your drafts are still here. " + errorMessage(error);
    }
  } finally {
    if (currentChapterDraftReview(review)) refresh.disabled = false;
  }
});

$("refresh-keep-chapter-drafts").addEventListener("click", async () => {
  const review = state.chapterDraftReview;
  const button = $("refresh-keep-chapter-drafts");
  const status = $("chapter-drafts-refresh-status");
  const current = () => currentChapterDraftReview(review);
  if (button.disabled || !current() || state.chapterWritePending || state.chapterNavigationPending
      || state.editorTransferBusy) return;
  const editor = review.editor;
  button.disabled = true;
  status.textContent = "Reading the saved local chapter…";
  clearChapterDraftComparison();
  try {
    const latest = await invoke("get_translated_chapter", {
      projectRoot: editor.projectRoot, chapterIndex: editor.chapter.chapter_index,
    });
    if (!current()) return;
    if (state.chapterWritePending || state.chapterNavigationPending || state.editorTransferBusy) {
      status.textContent = "Another chapter operation is in progress. Your drafts are still here.";
      return;
    }
    if (!validChapterDraftSnapshot(editor, latest)) {
      status.textContent = "The source, translation run, or paragraph identities changed. Drafts were not moved. Copy what you need before reloading.";
      return;
    }
    const savedTitle = latest.translated_title ?? latest.title;
    const savedTitleCount = latest.title_revisions?.length || 0;
    const title = $("editor-chapter-title").value;
    const titleDirty = title !== editor.savedTitle;
    const titleChanged = savedTitle !== editor.savedTitle || savedTitleCount !== editor.titleRevisionCount;
    const drafts = [];
    const overlaps = [];
    if (titleDirty && titleChanged) {
      overlaps.push({index: -1, label: "chapter title", old: editor.savedTitle, latest: savedTitle});
    }
    let anySavedChange = titleChanged;
    editor.rows.forEach((row, index) => {
      const changed = !sameDraftParagraphBaseline(row, latest.paragraphs[index]);
      anySavedChange ||= changed;
      if (!isChapterRowDirty(row)) return;
      if (changed) {
        const newest = latest.paragraphs[index];
        const hasLayout = row.layoutCheckbox != null;
        overlaps.push({
          index, label: `paragraph ${index + 1}`,
          old: row.paragraph.translated, latest: newest.translated,
          oldSplit: hasLayout ? Boolean(row.paragraph.publication_split) : null,
          latestSplit: hasLayout ? Boolean(newest.publication_split) : null,
        });
      }
      drafts.push({index, text: row.textarea.value, split: pendingPublicationSplit(row)});
    });
    if (overlaps.length) {
      const first = overlaps.slice(0, 5).map(({label}) => label).join(", ");
      const more = overlaps.length > 5 ? ` and ${overlaps.length - 5} more` : "";
      status.textContent = `The saved version also changed: ${first}${more}. Nothing was reloaded or saved. Compare or copy the text before reloading.`;
      renderChapterDraftConflicts(review, latest, overlaps);
      return;
    }
    if (!titleDirty && !drafts.length) return;
    // A later concurrent write is still rejected by the normal Rust save command.
    installRefreshedChapter(editor, latest, titleDirty ? title : null, drafts, anySavedChange,
      "Saved chapter refreshed. Your non-overlapping edits are still drafts; nothing was saved.");
  } catch (error) {
    if (current()) status.textContent = "The saved chapter could not be refreshed. Your drafts are still here. " + errorMessage(error);
  } finally {
    if (current()) button.disabled = false;
  }
});

function refreshChapterSaveControls() {
  const editor = state.chapterEditor;
  const disabled = !currentChapterEditor(editor) || state.chapterWritePending || state.editorTransferBusy
    || state.chapterNavigationPending;
  refreshChapterFind();
  refreshChapterNavigationControls();
  refreshChapterDraftControl();
  $("save-chapter-revisions").disabled = disabled || !editor?.projectId || editor.batchStale;
  $("editor-chapter-title").disabled = !currentChapterEditor(editor);
  $("editor-chapter-title").readOnly = state.chapterNavigationPending;
  $("save-chapter-title").disabled = disabled || !editor?.projectId || editor.titleStale;
  for (const row of editor?.rows || []) {
    row.save.disabled = disabled || row.stale;
    if (row.layoutCheckbox) row.layoutCheckbox.disabled = disabled || row.stale || editor.batchStale;
    refreshPreviousDraftControl(editor, row);
    // Keep the text selectable while preventing new edits after consent.
    row.textarea.readOnly = state.chapterNavigationPending;
  }
}

function confirmChapterReplacement(action, changingBook = false) {
  const editor = state.chapterEditor;
  const count = currentChapterEditor(editor)
    ? editor.rows.filter(isChapterRowDirty).length
    : 0;
  const titleDirty = currentChapterEditor(editor)
    && $("editor-chapter-title").value !== editor.savedTitle;
  const reviewDraft = changingBook && (
    ($("pilot-outcome").value && $("pilot-outcome").value !== "clear")
    || ["pilot-note", "pilot-finding-note", "pilot-source-start", "pilot-source-end",
      "pilot-target-start", "pilot-target-end"].some((id) => $(id).value.trim())
  );
  const canonDraft = changingBook && Object.keys(canonFields).some(canonDirty);
  if (!count && !titleDirty && !reviewDraft && !canonDraft) return true;
  const fields = [titleDirty ? "the chapter title" : "", count ? `${count} paragraph${count === 1 ? "" : "s"}` : "",
    reviewDraft ? "the pilot review" : "", canonDraft ? "canon" : ""].filter(Boolean).join(" and ");
  return confirmDiscard(`Unsaved changes in ${fields}. ${action} will discard those changes.`);
}

function confirmDiscard(detail) {
  const dialog = $("discard-editor-drafts");
  if (typeof dialog.showModal !== "function") {
    throw new Error("This app could not confirm discarding drafts. Save them before continuing.");
  }
  $("discard-editor-detail").textContent = detail;
  dialog.returnValue = "";
  return new Promise((resolve, reject) => {
    const onClose = () => resolve(dialog.returnValue === "discard");
    dialog.addEventListener("close", onClose, { once: true });
    try {
      dialog.showModal();
    } catch (error) {
      dialog.removeEventListener("close", onClose);
      reject(error);
    }
  });
}

async function withChapterNavigation(action, navigate, changingBook = false) {
  if (state.chapterNavigationPending) return;
  if (state.chapterWritePending || state.editorTransferBusy) {
    showNotice("Wait for the current chapter operation to finish first.", "warning");
    return;
  }
  state.chapterNavigationPending = true;
  updatePublicationMetadataControls();
  refreshChapterSaveControls();
  updateEditorTransferButtons(Boolean(state.projectRoot));
  try {
    if (await confirmChapterReplacement(action, changingBook)) await navigate();
  } catch (error) {
    showNotice(errorMessage(error), "error");
  } finally {
    state.chapterNavigationPending = false;
    updatePublicationMetadataControls();
    refreshChapterSaveControls();
    updateEditorTransferButtons(Boolean(state.projectRoot));
  }
}

function setChapterWritePending(pending) {
  state.chapterWritePending = pending;
  refreshChapterSaveControls();
  updateEditorTransferButtons(Boolean(state.projectRoot));
}

function visibleChapterSave(editor, message, kind = "success") {
  if (!currentChapterEditor(editor)) return;
  showNotice(message, kind);
}

function chapterSaveIdentity(editor) {
  return {
    project_id: editor.projectId,
    chapter_index: editor.chapter.chapter_index,
    chapter_id: editor.chapter.chapter_id,
    source_fingerprint: editor.chapter.source_fingerprint,
    context_fingerprint: editor.chapter.context_fingerprint,
    translation_plan_fingerprint: editor.chapter.translation_plan_fingerprint,
    reviewer: $("reviewer-name").value.trim() || "desktop-user",
  };
}

function renderChapterMeta(chapter, title) {
  const displayTitle = textNode("bdi", title);
  displayTitle.dir = "auto";
  displayTitle.setAttribute("translate", "no");
  const count = chapter.paragraphs.length;
  const meta = document.createElement("p");
  meta.append(displayTitle, ` · ${count} ${count === 1 ? "paragraph" : "paragraphs"} · style ${chapter.style_profile}`);
  $("chapter-meta").replaceChildren(meta);
}

$("save-chapter-title").addEventListener("click", () => saveChapterTitle(state.chapterEditor));

function titleChange(editor, title) {
  return {
    ...chapterSaveIdentity(editor),
    expected_title: editor.savedTitle,
    expected_revision_count: editor.titleRevisionCount,
    new_title: title,
  };
}

function recordSavedTitle(editor, title, count) {
  editor.savedTitle = title;
  editor.titleRevisionCount = count;
  editor.chapter.translated_title = title;
  if (currentChapterEditor(editor)) renderChapterMeta(editor.chapter, title);
}

function chapterTitleLineProblem(title) {
  return !title.trim() ? "Enter a nonempty chapter title."
    : /[\p{Cc}\u2028\u2029]/u.test(title) ? "Keep the chapter title on one line." : null;
}

async function saveChapterTitle(editor) {
  if (!currentChapterEditor(editor) || $("save-chapter-title").disabled) return;
  const title = $("editor-chapter-title").value;
  if (title === editor.savedTitle) return showNotice("No unsaved title change.");
  const problem = chapterTitleLineProblem(title);
  if (problem) return showNotice(problem, "error");
  setChapterWritePending(true);
  try {
    const count = await invoke("apply_chapter_title_revision", {
      projectRoot: editor.projectRoot,
      generation: editor.chapter.generation,
      input: titleChange(editor, title),
    });
    recordSavedTitle(editor, title, count);
    if (state.projectRoot === editor.projectRoot) {
      markPublicationOlder(editor.projectRoot);
      invalidatePilotUi("The chapter title changed. Refresh pilot review before inspecting it again.");
    }
    visibleChapterSave(editor, "Chapter title saved.");
  } catch (error) {
    if (error?.code === "edit_conflict") editor.titleStale = true;
    visibleChapterSave(editor, errorMessage(error), "error");
  } finally {
    setChapterWritePending(false);
  }
}

$("save-chapter-revisions").addEventListener("click", async () => {
  const editor = state.chapterEditor;
  if (!currentChapterEditor(editor) || $("save-chapter-revisions").disabled) return;
  const drafts = editor.rows.filter(isChapterRowDirty).map(row => ({
    row,
    ...capturedParagraphEdit(row),
  }));
  const title = $("editor-chapter-title").value;
  const titleDirty = title !== editor.savedTitle;
  if (titleDirty && editor.titleStale) {
    return showNotice("Copy any unsaved drafts, then reload the stale chapter before saving all.", "error");
  }
  const problem = titleDirty ? chapterTitleLineProblem(title) : null;
  if (problem) return showNotice(problem, "error");
  if (!drafts.length) return titleDirty ? saveChapterTitle(editor) : showNotice("No unsaved changes.");
  if (drafts.length > 64) return showNotice("Save at most 64 changed paragraphs at a time; use individual saves for larger sets.", "error");
  if (drafts.some(({row}) => row.stale)) {
    return showNotice("Copy any unsaved drafts, then reload the stale chapter before saving all.", "error");
  }
  setChapterWritePending(true);
  try {
    const prose = {
      ...chapterSaveIdentity(editor),
      edits: drafts.map(({row, ...edit}) => edit),
    };
    const saved = await invoke(titleDirty ? "apply_chapter_save" : "apply_chapter_revisions", {
      projectRoot: editor.projectRoot,
      generation: editor.chapter.generation,
      input: titleDirty ? { title: titleChange(editor, title), prose } : prose,
    });
    if (titleDirty) recordSavedTitle(editor, title, saved.title_revision_count);
    for (const {row, new_text, publication_split} of drafts) {
      recordSavedParagraph(row, new_text, publication_split);
    }
    if (state.projectRoot === editor.projectRoot) {
      markPublicationOlder(editor.projectRoot);
      invalidatePilotUi("Translation changed. Refresh the pilot review and inspect the target again.");
    }
    const message = titleDirty
      ? `Chapter title and ${saved.saved_paragraphs} paragraph${saved.saved_paragraphs === 1 ? "" : "s"} saved together.`
      : saved.saved_paragraphs === 1 ? "One paragraph saved." : saved.saved_paragraphs + " paragraphs saved together.";
    visibleChapterSave(editor, saved.plain_text_refreshed
      ? message : message + " The text copy could not refresh; do not retry these saved revisions.",
      saved.plain_text_refreshed ? "success" : "warning");
  } catch (error) {
    if (error?.code === "edit_conflict") {
      editor.batchStale = true;
      if (titleDirty) editor.titleStale = true;
    }
    visibleChapterSave(editor, errorMessage(error), "error");
  } finally {
    setChapterWritePending(false);
  }
});

function renderChapter(chapter, focusParagraphId, projectRoot) {
  clearChapterDraftDialog();
  const savedTitle = chapter.translated_title ?? chapter.title;
  $("editor-chapter-index").value = String(chapter.chapter_index + 1);
  renderChapterMeta(chapter, savedTitle);
  $("editor-chapter-title").value = savedTitle;
  const editor = $("paragraph-editor");
  editor.replaceChildren();
  editor.className = "paragraph-editor";

  const editorState = {
    chapter, projectRoot, projectId: state.snapshot?.project_id, rows: [], batchStale: false,
    savedTitle, titleRevisionCount: chapter.title_revisions?.length || 0, titleStale: false,
  };
  state.chapterEditor = editorState;
  editorState.findIndex = null;
  $("chapter-find-text").value = "";
  const targetLanguage = state.snapshot?.translation?.target_language ?? state.snapshot?.target_language ?? "";
  const translatedFieldName = /^fa(?:-|$)/i.test(targetLanguage) ? "Persian translation" : "Translation";
  chapter.paragraphs.forEach((paragraph, index) => {
    const paragraphNumber = index + 1;
    const block = document.createElement("div");
    block.className = paragraph.paragraph_id === focusParagraphId ? "paragraph pilot-focused" : "paragraph";
    const source = textNode("div", paragraph.source, "source-text");
    source.setAttribute("translate", "no");
    source.dir = "auto";
    block.append(source);
    const textarea = document.createElement("textarea");
    disableManuscriptTextAssistance(textarea);
    textarea.className = "translation-text";
    textarea.dir = "rtl";
    textarea.setAttribute("aria-label", `${translatedFieldName}, paragraph ${paragraphNumber}`);
    if (translatedFieldName === "Persian translation") textarea.lang = "fa";
    textarea.value = paragraph.translated;
    const save = textNode("button", "Save revision");
    const restore = textNode("button", "Load previous version as draft");
    restore.type = "button";
    restore.title = "Available when the paragraph has no unsaved changes";
    let layoutCheckbox = null;
    const protectedWordNote = chapter.protected_word_note_paragraph_ids?.includes(paragraph.paragraph_id);
    if (!protectedWordNote && ["txt", "md", "markdown", "docx"].includes(state.snapshot?.source?.format)) {
      layoutCheckbox = document.createElement("input");
      layoutCheckbox.type = "checkbox";
      layoutCheckbox.checked = Boolean(paragraph.publication_split);
      layoutCheckbox.setAttribute("aria-label", "Split this into two output paragraphs");
    }
    const row = {
      paragraph, textarea, save, restore, layoutCheckbox, block, baseClassName: block.className,
      previousDraft: previousParagraphDraft(paragraph, layoutCheckbox != null),
      revisionCount: paragraph.revisions.length, stale: false,
    };
    editorState.rows.push(row);
    textarea.addEventListener("input", () => {
      refreshPreviousDraftControl(editorState, row);
      refreshChapterDraftControl();
      if (currentChapterEditor(editorState) && $("chapter-find-text").value.trim()) refreshChapterFind();
    });
    layoutCheckbox?.addEventListener("change", () => {
      refreshPreviousDraftControl(editorState, row);
      refreshChapterDraftControl();
    });
    restore.addEventListener("click", () => {
      if (!block.isConnected || !canLoadPreviousDraft(editorState, row)) return;
      textarea.value = row.previousDraft.text;
      refreshChapterFind();
      if (row.layoutCheckbox) row.layoutCheckbox.checked = row.previousDraft.split;
      refreshPreviousDraftControl(editorState, row);
      refreshChapterDraftControl();
      textarea.focus();
      visibleChapterSave(editorState, "Previous version loaded as a draft. Nothing was saved.", "info");
    });
    save.addEventListener("click", async () => {
      if (save.disabled || !block.isConnected || !currentChapterEditor(editorState)) return;
      const expectedText = paragraph.translated;
      const newText = textarea.value;
      const edit = capturedParagraphEdit(row);
      if (!isChapterRowDirty(row)) {
        showNotice("No change to save.", "error");
        return;
      }
      setChapterWritePending(true);
      try {
        let refreshed = true;
        if (edit.publication_split !== undefined) {
          const receipt = await invoke("apply_chapter_revisions", {
            projectRoot,
            generation: editorState.chapter.generation,
            input: {...chapterSaveIdentity(editorState), edits: [edit]},
          });
          refreshed = receipt.plain_text_refreshed;
        } else {
          await invoke("apply_manual_edit", {
            projectRoot,
            generation: editorState.chapter.generation,
            input: {
              chapterIndex: chapter.chapter_index,
              paragraphId: paragraph.paragraph_id,
              expectedText,
              expectedRevisionCount: row.revisionCount,
              newText,
              reviewer: $("reviewer-name").value.trim() || "desktop-user",
            },
          });
        }
        recordSavedParagraph(row, newText, edit.publication_split);
        if (state.projectRoot === projectRoot) {
          markPublicationOlder(projectRoot);
          invalidatePilotUi("Translation changed. Refresh the pilot review and inspect the target again.");
          visibleChapterSave(editorState, refreshed
            ? "Manual revision saved; quality evidence is now stale until reviewed again."
            : "The revision was saved. The text copy could not refresh; do not retry.",
            refreshed ? "success" : "warning");
        }
      } catch (error) {
        row.stale = error?.code === "edit_conflict";
        if (row.stale) save.textContent = "Reload chapter to save";
        visibleChapterSave(editorState, errorMessage(error), "error");
      } finally {
        setChapterWritePending(false);
      }
    });
    block.append(textarea, save, restore);
    if (layoutCheckbox) {
      const label = textNode("label", "", "publication-split");
      label.append(layoutCheckbox, textNode("span", "Split into two output paragraphs at one blank line (preview and Word)."));
      block.append(label);
    }
    editor.append(block);
    if (paragraph.paragraph_id === focusParagraphId) {
      window.requestAnimationFrame(() => block.scrollIntoView({ block: "center" }));
    }
  });
  refreshChapterSaveControls();
}

// Root alone is insufficient: opening the same folder and replacing its
// imported source both retire the previous review workspace.
function reviewProject() {
  const root = state.projectRoot;
  const epoch = state.reviewProjectEpoch;
  return { root, current: () => root && root === state.projectRoot && epoch === state.reviewProjectEpoch };
}

function resetReviewWorkspace(message) {
  state.reviewProjectEpoch++;
  resetLocalProjectPanels();
  state.literaryRequestEpoch++;
  renderLiteraryEvidence(null);
  invalidatePilotUi(message);
  resetPilotFindingForm();
  $("pilot-outcome").value = "clear";
}

function renderLiteraryEvidence(evidence) {
  state.literaryEvidence = evidence;
  const project = reviewProject();
  const output = $("literary-output");
  output.replaceChildren();
  output.className = "list";

  if (!evidence || !evidence.artifact) {
    output.className = "list empty-state";
    output.textContent = "No review loaded.";
    return;
  }

  const artifact = evidence.artifact;
  output.append(
    textNode("strong", artifact.title || ("Chapter " + (artifact.chapter_index + 1))),
    textNode(
      "div",
      evidence.stale
        ? "This review is stale. Re-run literary review before accepting any proposal."
        : "Evidence is current. Suggested revisions still require an explicit human action.",
      evidence.stale ? "warning" : "meta"
    )
  );

  const findings = artifact.report?.findings || [];
  if (!findings.length) {
    output.append(textNode("div", "No findings in this review.", "empty-state"));
    return;
  }

  findings.forEach((finding) => {
    const row = document.createElement("div");
    row.className = "list-row";
    row.append(
      textNode("strong", finding.dimension + " · " + finding.severity),
      textNode("div", finding.summary, "meta")
    );

    const suggested = finding.revision_proposal?.suggested_text;
    const targetIndices = finding.target_indices || [];
    if (!evidence.stale && suggested && targetIndices.length === 1) {
      row.append(textNode("div", "Suggested replacement: " + suggested, "meta"));
      const accept = textNode("button", "Accept suggested revision");
      accept.addEventListener("click", async () => {
        if (!project.current() || state.literaryEvidence !== evidence || accept.disabled) return;
        const chapterIndex = Number(artifact.chapter_index);
        const epoch = state.literaryRequestEpoch;
        const stillShown = () => project.current()
          && state.literaryEvidence === evidence && epoch === state.literaryRequestEpoch;
        accept.disabled = true;
        let saved = false;
        try {
          await invoke("accept_literary_review_revision", {
            projectRoot: project.root,
            chapterIndex,
            findingId: finding.id,
            reviewer: $("reviewer-name").value.trim() || "desktop-user",
          });
          saved = true;
          if (!project.current()) return;
          markPublicationOlder(project.root);
          invalidatePilotUi("Translation changed. Refresh the pilot review and inspect current text again.");
          if (!stillShown()) return;
          // Even if the refresh fails, do not leave the old proposal available.
          renderLiteraryEvidence({ ...evidence, stale: true });
          const refreshed = await invoke("get_literary_review", { projectRoot: project.root, chapterIndex });
          if (project.current() && epoch === state.literaryRequestEpoch) {
            renderLiteraryEvidence(refreshed);
            showNotice("Suggested paragraph revision accepted. Re-run review to verify it.");
          }
        } catch (error) {
          if (project.current() && epoch === state.literaryRequestEpoch) {
            showNotice(saved
              ? "Revision saved, but evidence could not refresh. Do not retry the revision."
              : errorMessage(error), saved ? "warning" : "error");
          }
        } finally {
          accept.disabled = false;
        }
      });
      row.append(accept);
    }
    output.append(row);
  });
}

function pilotTargetStatus(targetState) {
  const record = targetState.current_record;
  if (record) return enumLabel(record.outcome);
  if (targetState.stale_record_count > 0) return "Needs re-review";
  return "Not reviewed";
}

function clearPilotSelection() {
  state.pilotSelectionEpoch += 1;
  state.pilotTarget = null;
  state.pilotChapter = null;
  $("record-pilot-review").disabled = true;
  $("open-pilot-editor").disabled = true;
  const context = $("pilot-context");
  context.className = "pilot-context empty-state";
  context.textContent = "Select a review target.";
}

function invalidatePilotUi(message = "Refresh the pilot review to load current targets.") {
  state.pilotSummaryEpoch++;
  state.pilotSummary = null;
  clearPilotSelection();

  const grid = $("pilot-summary-grid");
  grid.className = "snapshot-grid empty-state";
  grid.textContent = message;

  $("pilot-issues").replaceChildren();

  const list = $("pilot-target-list");
  list.className = "list empty-state";
  list.textContent = message;
}

function renderPilotContext(targetState, chapter) {
  const context = $("pilot-context");
  context.replaceChildren();
  context.className = "pilot-context";

  const target = targetState.target;
  const paragraphs = chapter.paragraphs || [];

  context.append(
    textNode("strong", (chapter.title || ("Chapter " + (target.chapter_index + 1))) + " · " + pilotTargetStatus(targetState)),
    textNode("div", "Reasons: " + (target.reasons || []).map(enumLabel).join(", "), "meta"),
    textNode("div", "Target ID: " + targetState.target_id, "meta")
  );

  if (!target.paragraph_id) {
    if (!paragraphs.length) {
      context.append(textNode("div", "The chapter-level target has no local translated paragraphs to inspect.", "warning danger-warning"));
      return false;
    }
    const block = document.createElement("div");
    block.className = "pilot-context-paragraph selected";
    block.append(
      textNode("small", "Selected chapter"),
      textNode("div", paragraphs.map((paragraph) => paragraph.source).join("\n\n"), "source-text"),
      textNode("div", paragraphs.map((paragraph) => paragraph.translated).join("\n\n"), "pilot-translation-text")
    );
    context.append(block);
  } else {
    const targetIndex = paragraphs.findIndex((paragraph) => paragraph.paragraph_id === target.paragraph_id);
    if (targetIndex < 0) {
      context.append(textNode("div", "The current target paragraph could not be resolved in the local translated chapter. Refresh the audit before recording a decision.", "warning danger-warning"));
      return false;
    }

    const start = Math.max(0, targetIndex - 1);
    const end = Math.min(paragraphs.length, targetIndex + 2);
    paragraphs.slice(start, end).forEach((paragraph, offset) => {
      const absoluteIndex = start + offset;
      const block = document.createElement("div");
      block.className = absoluteIndex === targetIndex
        ? "pilot-context-paragraph selected"
        : "pilot-context-paragraph";
      block.append(
        textNode(
          "small",
          absoluteIndex === targetIndex
            ? "Selected paragraph"
            : (absoluteIndex < targetIndex ? "Previous context" : "Next context")
        ),
        textNode("div", paragraph.source, "source-text"),
        textNode("div", paragraph.translated, "pilot-translation-text")
      );
      context.append(block);
    });
  }

  const record = targetState.current_record;
  if (record) {
    context.append(
      textNode("div", "Current human record: " + enumLabel(record.outcome) + " · " + record.reviewer, "meta")
    );
    if (record.note) context.append(textNode("div", "Reviewer note: " + record.note, "meta"));
  }
  if (targetState.stale_record_count > 0) {
    context.append(textNode("div", targetState.stale_record_count + " stale prior record(s) remain in append-only history.", "warning"));
  }
  return true;
}

async function selectPilotTarget(targetState) {
  const project = reviewProject();
  if (!project.current() || !state.pilotSummary?.targets.includes(targetState)) return;
  const selectionEpoch = ++state.pilotSelectionEpoch;
  state.pilotTarget = targetState;
  state.pilotChapter = null;
  $("record-pilot-review").disabled = true;
  $("open-pilot-editor").disabled = true;
  const context = $("pilot-context");
  context.className = "pilot-context empty-state";
  context.textContent = "Loading selected target…";

  const current = () => project.current() && selectionEpoch === state.pilotSelectionEpoch
    && state.pilotTarget === targetState;
  let chapter;
  try {
    chapter = await invoke("get_translated_chapter", {
      projectRoot: project.root,
      chapterIndex: targetState.target.chapter_index,
    });
  } catch (error) {
    if (current()) {
      clearPilotSelection();
      showNotice(errorMessage(error), "error");
    }
    return;
  }
  if (!current()) return;

  state.pilotChapter = chapter;
  const inspectable = renderPilotContext(targetState, chapter);
  $("record-pilot-review").disabled = !inspectable;
  $("open-pilot-editor").disabled = !inspectable;
}

function renderPilotSummary(summary) {
  const project = reviewProject();
  state.pilotSummary = summary;
  const audit = summary.audit;

  const grid = $("pilot-summary-grid");
  grid.replaceChildren();
  grid.className = "snapshot-grid";
  grid.append(
    snapshotItem("Mechanical export", audit.mechanically_export_ready ? "Ready" : "Blocked"),
    snapshotItem("Sample review", summary.sample_review_complete ? "Complete" : "Open"),
    snapshotItem("Targets", String(summary.targets.length)),
    snapshotItem("Reviewed", summary.reviewed_current + "/" + summary.targets.length),
    snapshotItem("Resolved", String(summary.resolved_current)),
    snapshotItem("Needs revision", String(summary.needs_revision_current)),
    snapshotItem("Missing", String(summary.missing_current)),
    snapshotItem("Stale records", String(summary.stale_records))
  );

  const issues = $("pilot-issues");
  issues.replaceChildren();
  (audit.issues || []).forEach((issue) => {
    const location = issue.chapter_index == null ? "Book" : "Chapter " + (issue.chapter_index + 1);
    issues.append(
      textNode(
        "div",
        location + " · " + enumLabel(issue.code) + (issue.blocking ? " · blocking" : " · review"),
        issue.blocking ? "warning danger-warning" : "warning"
      )
    );
  });

  const list = $("pilot-target-list");
  list.replaceChildren();
  if (!summary.targets.length) {
    list.className = "list empty-state";
    list.textContent = "No current review targets for this selection.";
    clearPilotSelection();
    return;
  }
  list.className = "list";

  summary.targets.forEach((targetState) => {
    const target = targetState.target;
    const row = document.createElement("div");
    row.className = "list-row";
    row.append(
      textNode("strong", "Chapter " + (target.chapter_index + 1) + " · " + pilotTargetStatus(targetState)),
      textNode("div", (target.reasons || []).map(enumLabel).join(" · "), "meta"),
      textNode("div", target.paragraph_id ? "Paragraph " + target.paragraph_id : "Chapter-level target", "meta")
    );
    if (targetState.stale_record_count > 0) {
      row.append(textNode("div", targetState.stale_record_count + " stale prior record(s)", "meta"));
    }
    const actions = document.createElement("div");
    actions.className = "actions";
    const inspect = textNode("button", "Inspect");
    inspect.addEventListener("click", () => {
      if (project.current() && state.pilotSummary === summary) return selectPilotTarget(targetState);
    });
    actions.append(inspect);
    row.append(actions);
    list.append(row);
  });
}

async function loadPilotReview(preserveTargetId = null) {
  const project = reviewProject();
  if (!project.current()) return false;
  const epoch = ++state.pilotSummaryEpoch;
  const current = () => project.current() && epoch === state.pilotSummaryEpoch;
  let summary;
  try {
    summary = await invoke("get_pilot_review_summary", {
      projectRoot: project.root,
      maxReviewTargets: nonNegativeNumberOrNull("pilot-max-targets"),
    });
  } catch (error) {
    if (current()) showNotice(errorMessage(error), "error");
    return false;
  }
  if (!current()) return false;
  const targetId = preserveTargetId || state.pilotTarget?.target_id;
  renderPilotSummary(summary);

  const refreshed = targetId && summary.targets.find((candidate) => candidate.target_id === targetId);
  if (refreshed) await selectPilotTarget(refreshed);
  else clearPilotSelection();
  return current();
}

function buildPilotFindings(outcome) {
  const sourceSpan = optionalSpan("pilot-source-start", "pilot-source-end", "Source");
  const targetSpan = optionalSpan("pilot-target-start", "pilot-target-end", "Persian");
  const note = $("pilot-finding-note").value.trim();
  const includeFinding = Boolean(sourceSpan || targetSpan || note || outcome === "needs_revision");
  if (!includeFinding) return [];
  return [{
    dimension: $("pilot-finding-dimension").value,
    severity: $("pilot-finding-severity").value,
    source_span: sourceSpan,
    target_span: targetSpan,
    note,
  }];
}

function resetPilotFindingForm() {
  $("pilot-note").value = "";
  $("pilot-finding-note").value = "";
  ["pilot-source-start", "pilot-source-end", "pilot-target-start", "pilot-target-end"].forEach((id) => {
    $(id).value = "";
  });
}

function renderHistory(items) {
  const list = $("history-list");
  list.replaceChildren();
  if (!items.length) {
    list.className = "list empty-state";
    list.textContent = "No history entries.";
    return;
  }
  list.className = "list";
  [...items].reverse().forEach((item) => {
    const row = document.createElement("div");
    row.className = "list-row";
    row.append(textNode("strong", item.event));
    row.append(textNode("div", item.detail, "meta"));
    row.append(textNode("div", item.timestamp, "meta"));
    list.append(row);
  });
}

document.querySelectorAll(".nav-item").forEach((button) => {
  button.addEventListener("click", () => setView(button.dataset.view));
});

// Preserve the existing one-operation lease and unsaved chapter protection.
function withProjectEntry(action, chooseMessage, workMessage, activate) {
  return withProjectNavigation(action, async () => {
    const status = $("project-entry-status");
    let guidance = "";
    status.textContent = chooseMessage;
    try {
      const root = await invoke("pick_project_folder");
      if (!root) return;
      status.textContent = workMessage;
      await activate(root);
    } catch (error) {
      if (error?.code !== "project_create_folder_not_empty") throw error;
      guidance = "That folder isn't empty. No project was created. Choose or make an empty folder, or use Open project for a saved book.";
    } finally {
      status.textContent = guidance;
    }
  }, true);
}

$("pick-open-root").addEventListener("click", () => withProjectEntry("Opening a project", "Choose a project folder…", "Opening project…", async (root) => {
  const snapshot = await invoke("open_project", { projectRoot: root });
  state.projectRoot = root;
  state.projectSelectionEpoch += 1;
  $("export-result").textContent = "";
  clearChapterEditor();
  state.sourcePath = null;
  resetReviewWorkspace("Refresh the pilot review for this project.");
  $("source-path").textContent = "No file selected";
  setProjectEnabled(true);
  renderSelectedProject(snapshot);
  showNotice("Project opened.");
}));

$("create-project").addEventListener("click", () => withProjectEntry("Creating a project", "Choose an empty folder…", "Creating project…", async (root) => {
  const name = $("new-project-name").value.trim() || "Untitled Translation";
  const snapshot = await invoke("create_project", {
    projectRoot: root,
    name,
    sourcePath: null,
  });
  state.projectRoot = root;
  state.projectSelectionEpoch += 1;
  $("export-result").textContent = "";
  clearChapterEditor();
  state.sourcePath = null;
  $("source-path").textContent = "No file selected";
  resetReviewWorkspace("Refresh the pilot review for this project.");
  setProjectEnabled(true);
  renderSelectedProject(snapshot);
  showNotice("Project created.");
  // Continue at the empty project's next step, but never interrupt a user who moved away.
  const sourcePicker = $("pick-import-source");
  if (!snapshot.source && document.activeElement === $("create-project")
      && !sourcePicker.disabled && sourcePicker.closest(".view.active")) {
    sourcePicker.focus();
  }
}));

$("refresh-project").addEventListener("click", () => refreshSnapshot());

$("pick-import-source").addEventListener("click", () => withProjectResponse("pick_source_file", null, (source) => {
  if (!source) return;
  state.sourcePath = source;
  $("source-path").textContent = source;
  $("import-source").disabled = false;
}));

$("import-source").addEventListener("click", () => withProjectNavigation("Importing a source", async () => {
  if (!state.projectRoot || !state.sourcePath) return;
  const selection = captureProjectSelection();
  const snapshot = await invoke("import_book", { projectRoot: selection.projectRoot, sourcePath: state.sourcePath });
  if (!selection.current()) return;
  state.projectSelectionEpoch += 1;
  $("export-result").textContent = "";
  clearChapterEditor();
  resetReviewWorkspace("Source changed. Complete translation/review, then refresh the pilot workspace.");
  renderSelectedProject(snapshot);
  showNotice("Source imported.");
}, true));

$("verify-source").addEventListener("click", async () => {
  const project = captureProjectSelection();
  const source = state.snapshot?.source;
  const previous = readSourceVerification();
  if (!project?.current() || !source || previous?.pending) return;
  const current = () => project.current()
    && state.snapshot?.source?.fingerprint === source.fingerprint
    && state.snapshot?.source?.original_filename === source.original_filename;
  const check = {
    current, pending: true, mismatch: Boolean(previous?.mismatch),
    message: "Checking the imported file…",
  };
  state.sourceVerification = check;
  updatePublicationControls(true);
  try {
    const status = await invoke("verify_source", { projectRoot: project.projectRoot });
    if (state.sourceVerification !== check || !current()) return;
    if (status === "fresh") {
      check.mismatch = false;
      check.message = "The source matched the imported file when checked."
        + (state.snapshot?.source?.state !== "fresh" ? " Refresh the project to update its status." : "");
    } else if (status === "stale" || status === "missing") {
      check.mismatch = true;
      check.message = status === "missing" ? "The imported file is missing."
        : "The source does not match the imported file.";
      check.message += " Restore the original and check again, or reimport.";
    } else {
      check.message = "Could not verify the imported file. Try again.";
    }
  } catch {
    if (state.sourceVerification === check && current()) {
      check.message = "Could not verify the imported file. Check that the project folder is available and try again.";
    }
  } finally {
    if (state.sourceVerification === check && current()) {
      check.pending = false;
      updatePublicationControls(true);
    }
  }
});

$("run-analysis").addEventListener("click", () => withProjectResponse("analyze_project", {}, (snapshot) => {
  renderSnapshot(snapshot);
  showNotice("Deterministic analysis completed.");
}));

$("run-advanced").addEventListener("click", () => withProjectResponse("run_advanced_analysis", {
  input: {
    provider: $("advanced-provider").value,
    model: $("advanced-model").value.trim() || null,
    maxUnits: numberOrNull("advanced-max"),
    cache: true,
  },
}, (snapshot) => {
  renderSnapshot(snapshot);
  showNotice("Advanced analysis completed.");
}));

$("start-translation").addEventListener("click", () => runTranslation("start_translation"));
$("resume-translation").addEventListener("click", () => runTranslation("resume_translation"));
$("pause-translation").addEventListener("click", () => withProjectResponse("request_pause", {}, () => {
  showNotice("Pause requested. The runtime will stop at a safe checkpoint.");
}));

$("preview-print-profile").addEventListener("change", () => {
  updateBookPreviewControls(Boolean(state.projectRoot));
});

$("preview-chapter-layout").addEventListener("change", () => {
  updateBookPreviewControls(Boolean(state.projectRoot));
});

$("save-book-preview").addEventListener("click", async () => {
  const selection = captureProjectSelection();
  if (!selection || state.previewSaving || state.publicationMetadataBusy) return;
  const profile = $("preview-print-profile").value || "browser-default";
  const font = $("preview-font").value || "system";
  const chapterLayout = previewHasPaper(profile)
    ? ($("preview-chapter-layout").value || "continuous") : "continuous";
  const args = { projectRoot: selection.projectRoot, profile, font, chapterLayout };
  if (previewHasPaper(profile) && $("preview-paragraph-style").value === "first-line") {
    args.paragraphStyle = "first-line";
  }
  if (previewHasPaper(profile)) {
    const appearance = {};
    const textSize = $("preview-print-text").value;
    if (textSize === "larger" || (textSize === "tighter-b5" && profile === "large-reading")) {
      appearance.textSize = textSize;
    }
    if ($("preview-scene-break").value === "short-rule") appearance.sceneBreak = "short-rule";
    if ($("preview-print-margins").value === "binding") appearance.margins = "binding";
    if (chapterLayout === "print-book" && $("preview-print-folios").value === "outer") {
      appearance.folios = "outer";
    }
    if (Object.keys(appearance).length) args.printAppearance = appearance;
  }
  state.previewSaving = true;
  updateBookPreviewControls(true);
  try {
    const saved = await invoke("save_local_book_preview", args);
    if (saved && selection.current()) {
      showNotice("Private HTML preview saved. Open the file locally to view it.");
    }
  } catch (error) {
    if (selection.current()) showNotice(errorMessage(error), "error");
  } finally {
    state.previewSaving = false;
    updateBookPreviewControls(Boolean(state.projectRoot));
  }
});

$("browser-workspace-single-chapter").addEventListener("click", () => {
  if (!browserWorkspaceExceedsChapterLimit() && !browserWorkspaceHitSizeLimit()) return;
  setView("editor");
  $("chapter-offline-tools").open = true;
  $("editor-chapter-index").focus();
});

$("save-browser-workspace").addEventListener("click", async () => {
  const selection = captureProjectSelection();
  if (!selection || !browserWorkspaceReady() || state.previewSaving || state.publicationMetadataBusy) return;
  const button = $("save-browser-workspace");
  const hadFocus = document.activeElement === button;
  const panel = hadFocus ? button.closest("[data-view-panel]") : null;
  state.previewSaving = true;
  state.browserWorkspaceStatus = { selection, message: "Choose a folder in the save dialog." };
  updateBookPreviewControls(true);
  try {
    const saved = await invoke("save_local_browser_workspace", { projectRoot: selection.projectRoot });
    if (selection.current()) {
      state.browserWorkspaceStatus = saved
        ? { selection, message: "Private workspace saved. In literary-browser-workspace, open index.html in your browser. To bring back a downloaded draft, use Review offline edit in Translation Editor." }
        : null;
    }
  } catch (error) {
    if (selection.current()) {
      const sizeLimit = error?.code === "browser_workspace_size_limit";
      const message = sizeLimit
        ? "This book is too large for a single browser workspace. Nothing was saved."
        : "Could not save the private workspace. " + errorMessage(error);
      state.browserWorkspaceStatus = { selection, message, sizeLimit };
    }
  } finally {
    state.previewSaving = false;
    updateBookPreviewControls(Boolean(state.projectRoot));
    if (hadFocus && selection.current() && panel?.classList.contains("active") &&
        !button.disabled && document.activeElement === document.body) {
      button.focus({ preventScroll: true });
    }
  }
});

for (const id of ["publication-title", "publication-author"]) {
  $(id).addEventListener("input", updatePublicationMetadataControls);
}
$("save-publication-metadata").addEventListener("click", async () => {
  const view = state.publicationMetadata?.view;
  const projectRoot = state.projectRoot;
  const epoch = state.projectSelectionEpoch;
  const current = () => state.projectRoot === projectRoot && state.projectSelectionEpoch === epoch;
  if (!view || !projectRoot || state.publicationMetadataBusy || state.publicationBusy || state.previewSaving
    || state.chapterNavigationPending || !publicationMetadataDirty()) return;
  const edit = {
    basis: view.basis,
    title: $("publication-title").value || null,
    author: $("publication-author").value || null,
  };
  state.publicationMetadataBusy = true;
  updatePublicationControls(Boolean(state.projectRoot));
  updateBookPreviewControls(Boolean(state.projectRoot));
  try {
    const saved = await invoke("save_publication_metadata", { projectRoot, edit });
    if (!current()) return;
    renderPublicationMetadata(saved, true);
    if (saved.basis.revision !== edit.basis.revision) {
      markPublicationOlder(projectRoot, saved);
      showNotice("Publication details saved. Regenerate any older exports.");
    } else {
      showNotice("Publication details were already saved.");
    }
  } catch (error) {
    if (current()) showNotice(errorMessage(error), "error");
  } finally {
    state.publicationMetadataBusy = false;
    updatePublicationControls(Boolean(state.projectRoot));
    updateBookPreviewControls(Boolean(state.projectRoot));
  }
});

$("reload-publication-metadata").addEventListener("click", async () => {
  const projectRoot = state.projectRoot;
  const epoch = state.projectSelectionEpoch;
  if (!projectRoot || state.publicationMetadataBusy || state.publicationBusy || state.previewSaving
    || state.chapterNavigationPending) return;
  const button = $("reload-publication-metadata");
  const hadFocus = document.activeElement === button;
  const panel = hadFocus ? button.closest("[data-view-panel]") : null;
  state.publicationMetadataBusy = true;
  updatePublicationControls(Boolean(state.projectRoot));
  updateBookPreviewControls(Boolean(state.projectRoot));
  try {
    if (publicationMetadataDirty()
      && !await confirmDiscard("Reloading the saved publication details will discard the draft title and author.")) return;
    const snapshot = await invoke("open_project", { projectRoot });
    if (state.projectRoot === projectRoot && state.projectSelectionEpoch === epoch) {
      renderPublicationMetadata(snapshot.publication_metadata ?? null, true);
    }
  } catch (error) {
    if (state.projectRoot === projectRoot && state.projectSelectionEpoch === epoch) {
      showNotice(errorMessage(error), "error");
    }
  } finally {
    state.publicationMetadataBusy = false;
    updatePublicationControls(Boolean(state.projectRoot));
    updateBookPreviewControls(Boolean(state.projectRoot));
    // Chrome can still report the closed dialog's button until its next focus update.
    const active = document.activeElement;
    const dialog = $("discard-editor-drafts");
    const lostFocus = active === document.body || (dialog.open === false && dialog.contains(active));
    if (hadFocus && state.projectRoot === projectRoot && state.projectSelectionEpoch === epoch
        && panel?.classList.contains("active") && !button.disabled && lostFocus) {
      button.focus({ preventScroll: true });
    }
  }
});

$("verify-export-copies").addEventListener("click", async () => {
  const project = captureProjectSelection();
  if (!project?.current() || state.exportCopyChecks.has(project.projectRoot) || state.publicationBusy
    || !publicationRecords(state.snapshot).length) return;
  const key = publicationCopyKey(state.snapshot);
  const current = () => project.current() && !state.publicationBusy && key === publicationCopyKey(state.snapshot);
  const olderCopies = new Set(publicationRecords(state.snapshot).filter((record) => record.stale)
    .map((record) => record.relative_path));
  const status = $("export-copy-status");
  const results = $("export-copy-results");
  const labels = {
    verified: "Matches the generated file",
    changed_outside_project: "Changed outside the project",
    unverified: "Unverified: no original file checksum",
    missing: "Missing",
    unavailable: "Could not safely verify",
  };
  // This is a read-only check. One older book must not lock another book.
  state.exportCopyChecks.add(project.projectRoot);
  clearExportCopyCheck();
  status.textContent = "Checking exported copies…";
  updateExportCopyCheck();
  try {
    const rows = await invoke("verify_export_copies", { projectRoot: project.projectRoot });
    if (!current()) return;
    for (const row of rows) {
      const edition = olderCopies.has(row.relative_path) ? " · Older edition; export again for saved edits" : "";
      results.append(textNode("p", row.relative_path + " · " + (labels[row.state] ?? "Unverified") + edition));
    }
    status.textContent = rows.length === 0 ? "No tracked export copies."
      : rows.length === 1 ? "Checked 1 exported copy." : "Checked " + rows.length + " exported copies.";
  } catch (error) {
    if (current()) status.textContent = "Could not check exported copies. " + errorMessage(error);
  } finally {
    state.exportCopyChecks.delete(project.projectRoot);
    updateExportCopyCheck();
  }
});

$("export-format").addEventListener("change", () => updatePublicationControls(Boolean(state.projectRoot)));

$("export-use-docx").addEventListener("click", () => {
  updateMarkdownEpubRecovery(Boolean(state.projectRoot));
  if ($("export-use-docx").hidden) return;
  $("export-format").value = "docx";
  updatePublicationControls(true);
  $("export-project").focus();
});

$("export-project").addEventListener("click", async () => {
  const projectRoot = state.projectRoot;
  if (!projectRoot || state.publicationBusy || state.publicationMetadataBusy) return;
  const epoch = state.projectSelectionEpoch;
  const current = () => state.projectRoot === projectRoot && state.projectSelectionEpoch === epoch;
  const format = $("export-format").value;
  if (publicationSourceBlock(state.snapshot) || !exportFormatAvailability(state.snapshot).options.has(format)) {
    updatePublicationControls(true);
    return;
  }
  const trigger = $("export-project");
  const hadFocus = document.activeElement === trigger;
  state.publicationBusy = true;
  state.markdownEpubRecovery = null;
  $("export-result").textContent = "";
  clearExportCopyCheck();
  updateExportCopyCheck();
  updatePublicationControls(true);
  try {
    const record = await invoke("export_project", { projectRoot, format });
    if (!current()) return;
    $("export-result").textContent = record.relative_path;
    const editionNotice = {
      "word-contents": "DOCX with contents exported.",
      "epub-vazirmatn": "EPUB with Vazirmatn font exported.",
    };
    const complete = editionNotice[format] ?? record.format.toUpperCase() + " export completed.";
    let notice = record.default_path ? complete + " Earlier files were kept." : complete;
    if (record.epub_footnotes_as_text) {
      notice += " One or more EPUB footnotes stay in the document text. Export EPUB to keep the original note structure and links.";
    }
    const omitted = omittedEpubImageCount(record);
    if (omitted) {
      notice += omitted === 1 ? " 1 EPUB image was not included in this Word file." : " " + omitted + " EPUB images were not included in this Word file.";
      notice += " Export EPUB to retain the original artwork.";
    }
    const wordFootnotes = wordFootnotesAsText(record);
    if (wordFootnotes) {
      notice += " Recovered Word footnotes are plain text in this file. Keep the original Word file for its native footnotes.";
    }
    const endnotes = wordEndnotesAsText(record);
    if (endnotes) {
      notice += " Endnotes are plain text in this Word file. Keep the original Word file for its native endnotes.";
    }
    showNotice(notice, record.epub_footnotes_as_text || omitted || wordFootnotes || endnotes ? "warning" : "success");
    await refreshSnapshot({ projectRoot, current }, (error) =>
      showNotice("File exported, but project status could not refresh: " + errorMessage(error), "error"));
  } catch (error) {
    if (current()) {
      const markdown = isEpubEdition(format) && exportFormatAvailability(state.snapshot).authoredMarkdownEpub;
      if (markdown && error?.code === "markdown_epub_chapter_too_long") {
        state.markdownEpubRecovery = { current, format };
      } else {
        if (markdown && error?.code === "export_unavailable" && /Markdown prose line [0-9]+:/.test(error.message ?? "")) {
          $("export-markdown-help").open = true;
        }
        showNotice(errorMessage(error), "error");
      }
    }
  } finally {
    state.publicationBusy = false;
    updateExportCopyCheck();
    updatePublicationControls(Boolean(state.projectRoot));
    if (hadFocus && current() && !trigger.disabled && document.activeElement === document.body
        && state.markdownEpubRecovery && trigger.closest('[data-view-panel="workflow"].active')) {
      trigger.focus({ preventScroll: true });
    }
  }
});

$("refresh-review").addEventListener("click", () => loadReviewItems());
$("review-status-filter").addEventListener("change", () => loadReviewItems());

async function saveCanon(kind) {
  const project = captureProjectSelection();
  if (!project?.current() || state.chapterNavigationPending || state.canonWrites[kind]) return;
  const raw = canonValues(kind);
  const first = raw[0].trim();
  const second = kind === "glossary" ? raw[1].trim() : raw[1];
  if (!first || (kind === "glossary" && !second)) {
    showNotice(kind === "character" ? "Character name is required."
      : "Source term and preferred Persian translation are required.", "error");
    return;
  }
  const values = [first, second, raw[2]];
  const args = kind === "character"
    ? { profile: { name: first, voice_notes: second, personality_notes: raw[2] }, replaceExisting: true }
    : { entry: { source_term: first, preferred_translation: second, context: raw[2] }, replaceExisting: true };
  const button = $("save-" + kind);
  const ticket = {};
  state.canonWrites[kind] = ticket;
  button.disabled = true;
  try {
    await withProjectResponse(kind === "character" ? "upsert_character" : "upsert_glossary_entry", args, async () => {
      const unchanged = canonValues(kind).every((value, i) => value === raw[i]);
      setCanonBasis(kind, values, unchanged);
      const refreshed = await (kind === "character" ? loadCharacters(project) : loadGlossary(project));
      if (project.current() && refreshed && await refreshSnapshot(project) && project.current()) {
        showNotice(kind === "character" ? "Character canon saved." : "Glossary canon saved.");
      }
    }, project);
  } finally {
    if (project.current() && state.canonWrites[kind] === ticket) {
      delete state.canonWrites[kind];
      button.disabled = false;
    }
  }
}

$("refresh-characters").addEventListener("click", () => loadCharacters());
$("save-character").addEventListener("click", () => saveCanon("character"));
$("refresh-glossary").addEventListener("click", () => loadGlossary());
$("save-glossary").addEventListener("click", () => saveCanon("glossary"));

async function withEditorTransfer(buttonId, message, action) {
  const selection = captureProjectSelection();
  if (!selection || state.editorTransferBusy || state.chapterWritePending || state.chapterNavigationPending) return;
  const button = $(buttonId);
  const hadFocus = document.activeElement === button;
  const panel = hadFocus ? button.closest("[data-view-panel]") : null;
  state.editorTransferBusy = true;
  state.editorTransferMessage = { selection, message };
  updateEditorTransferButtons(true);
  refreshChapterSaveControls();
  try {
    await action(selection);
  } catch (error) {
    if (selection.current()) showNotice(errorMessage(error), "error");
  } finally {
    state.editorTransferBusy = false;
    state.editorTransferMessage = null;
    updateEditorTransferButtons(Boolean(state.projectRoot));
    refreshChapterSaveControls();
    if (hadFocus && selection.current() && panel?.classList.contains("active") &&
        !button.disabled && document.activeElement === document.body) {
      button.focus({ preventScroll: true });
    }
  }
}

$("save-editor-file").addEventListener("click", () => withEditorTransfer(
  "save-editor-file", "Choose where to save the private chapter editor…", async (selection) => {
    const { projectRoot } = selection;
    const chapter = Number($("editor-chapter-index").value);
    if (!Number.isSafeInteger(chapter) || chapter < 1) {
      showNotice("Choose a positive chapter number.", "error");
      return;
    }
    const saved = await invoke("save_local_chapter_editor", { projectRoot, chapterIndex: chapter - 1 });
    if (saved && selection.current()) {
      showNotice("Private editor saved. Open it locally; edits must be applied back to this project.");
    }
  }));

$("apply-editor-packet").addEventListener("click", () => withEditorTransfer(
  "apply-editor-packet", "Choose a downloaded draft and review its changes…", async (selection) => {
    const { projectRoot } = selection;
    const saved = await invoke("apply_local_editor_packet", { projectRoot });
    if (!saved || !selection.current()) return;
    // Do not reload or erase a draft that is still in a desktop text box.
    // Existing revision checks prevent saving against its now-stale baseline.
    markPublicationOlder(projectRoot);
    invalidatePilotUi("Translation changed. Refresh the pilot review and inspect the target again.");
    const noun = saved.saved_paragraphs === 1 ? "paragraph" : "paragraphs";
    const revision = saved.saved_title
      ? saved.saved_paragraphs ? `Title and ${saved.saved_paragraphs} ${noun}` : "Title"
      : `${saved.saved_paragraphs} ${noun}`;
    const prefix = `${revision} saved in chapter ${saved.chapter_index + 1}.`;
    if (saved.plain_text_refreshed) {
      showNotice(prefix + " Copy any unsaved desktop drafts before reloading the chapter.");
    } else {
      showNotice(prefix + " The text copy could not refresh; do not apply the packet again.", "warning");
    }
  }));

async function loadEditorChapter(chapterIndex, trigger) {
  const selection = captureProjectSelection();
  if (!selection || state.chapterNavigationPending) return;
  const total = sourceChapterCount();
  if (!Number.isSafeInteger(chapterIndex) || chapterIndex < 0
      || (total != null && chapterIndex >= total)) {
    showNotice(total == null ? "Choose a positive chapter number." : `Choose a chapter from 1 to ${total}.`, "error");
    return;
  }
  const restoreFocus = trigger && document.activeElement === trigger;
  await withChapterNavigation("Loading a chapter", async () => {
    if (!selection.current()) return;
    const projectRoot = selection.projectRoot;
    const epoch = ++state.editorLoadEpoch;
    state.editorLoadingIndex = chapterIndex;
    refreshChapterNavigationControls();
    try {
      const chapter = await invoke("get_translated_chapter", { projectRoot, chapterIndex });
      if (!selection.current() || state.editorLoadEpoch !== epoch) return;
      if (chapter.chapter_index !== chapterIndex) throw new Error("The requested chapter did not load. The displayed chapter was kept.");
      renderChapter(chapter, null, projectRoot);
    } finally {
      if (state.editorLoadEpoch === epoch) state.editorLoadingIndex = null;
    }
  });
  // Disabling a focused control during the native read can reset focus to the
  // document. Restore it only if the reader has not moved to another control.
  const active = document.activeElement;
  const lostFocus = active === document.body || (active === trigger && trigger?.disabled)
    || active?.closest?.("#discard-editor-drafts:not([open])");
  if (restoreFocus && lostFocus && selection.current() && trigger.closest('[data-view-panel="editor"].active')) {
    (trigger.disabled ? $("editor-chapter-title") : trigger).focus();
  }
}

function stepEditorChapter(delta) {
  const editor = state.chapterEditor;
  if (!currentChapterEditor(editor)) return;
  const control = $(delta < 0 ? "chapter-previous" : "chapter-next");
  if (control.disabled) return;
  return loadEditorChapter(editor.chapter.chapter_index + delta, control);
}

$("load-chapter").addEventListener("click", () =>
  loadEditorChapter(Number($("editor-chapter-index").value || 1) - 1, $("load-chapter")));
$("editor-chapter-index").addEventListener("keydown", event => {
  if (event.key !== "Enter" || event.isComposing || $("load-chapter").disabled) return;
  event.preventDefault();
  return loadEditorChapter(Number($("editor-chapter-index").value || 1) - 1);
});
$("chapter-previous").addEventListener("click", () => stepEditorChapter(-1));
$("chapter-next").addEventListener("click", () => stepEditorChapter(1));

async function literaryRequest(command, input, render, afterWrite = null) {
  const project = reviewProject();
  if (!project.current()) return;
  const epoch = ++state.literaryRequestEpoch;
  const current = () => project.current() && epoch === state.literaryRequestEpoch;
  try {
    const result = await invoke(command, { projectRoot: project.root, ...input });
    if (project.current()) afterWrite?.();
    if (current()) render(result);
  } catch (error) {
    if (current()) showNotice(errorMessage(error), "error");
  }
}

$("run-literary-review").addEventListener("click", () => literaryRequest("run_literary_review", {
  input: {
    provider: $("literary-provider").value,
    model: $("literary-model").value.trim() || null,
    semanticAlignment: $("semantic-alignment").checked,
    maxChapters: numberOrNull("literary-max"),
  },
}, (summary) => {
  state.literaryEvidence = null;
  $("literary-output").className = "list";
  $("literary-output").replaceChildren(
    textNode("strong", "Literary review completed"),
    textNode("div", summary.reviewed_chapters + " chapter(s) reviewed · " + summary.findings + " finding(s)", "meta")
  );
  showNotice("Literary review completed.");
}, () => invalidatePilotUi("Literary review evidence changed. Refresh the pilot workspace before recording another decision.")));

$("load-literary-review").addEventListener("click", () => literaryRequest("get_literary_review", {
  chapterIndex: Math.max(0, Number($("literary-chapter-index").value || 1) - 1),
}, renderLiteraryEvidence));

$("refresh-pilot-review").addEventListener("click", async () => {
  if (await loadPilotReview()) showNotice("Pilot audit and human review queue refreshed.");
});

function pilotSubmission() {
  const outcome = $("pilot-outcome").value;
  return {
    reviewer: $("pilot-reviewer").value.trim(),
    outcome,
    findings: buildPilotFindings(outcome),
    note: $("pilot-note").value,
  };
}

$("record-pilot-review").addEventListener("click", async () => {
  const project = reviewProject();
  if (!project.current() || !state.pilotTarget || !state.pilotChapter || $("record-pilot-review").disabled) return;
  const targetId = state.pilotTarget.target_id;
  const selectionEpoch = state.pilotSelectionEpoch;
  const current = () => project.current() && selectionEpoch === state.pilotSelectionEpoch;
  let submission;
  try {
    submission = pilotSubmission();
  } catch (error) {
    showNotice(errorMessage(error), "error");
    return;
  }
  $("record-pilot-review").disabled = true;
  try {
    await invoke("record_pilot_review", {
      projectRoot: project.root,
      maxReviewTargets: nonNegativeNumberOrNull("pilot-max-targets"),
      targetId,
      submission,
    });
    if (!current()) return;
    let unchanged = false;
    try {
      unchanged = JSON.stringify(pilotSubmission()) === JSON.stringify(submission);
    } catch { /* A newer incomplete span is a draft too. */ }
    if (unchanged) resetPilotFindingForm();
    if (await loadPilotReview(targetId)) {
      showNotice("Human pilot review recorded in the local append-only ledger.");
    }
  } catch (error) {
    if (current()) showNotice(errorMessage(error), "error");
  } finally {
    if (current() && state.pilotChapter) $("record-pilot-review").disabled = false;
  }
});

$("open-pilot-editor").addEventListener("click", () => withChapterNavigation("Opening the review chapter", async () => {
  if (!state.pilotTarget || !state.pilotChapter) return;
  $("editor-chapter-index").value = state.pilotTarget.target.chapter_index + 1;
  setView("editor");
  state.editorLoadEpoch++;
  renderChapter(state.pilotChapter, state.pilotTarget.target.paragraph_id || null, state.projectRoot);
}));

$("refresh-history").addEventListener("click", () =>
  loadLocalList("history", "project_history", {}, renderHistory));

$("set-key").addEventListener("click", async () => {
  const key = $("openai-key").value;
  await call("set_session_openai_key", { apiKey: key });
  $("openai-key").value = "";
  showNotice("OpenAI key is active for this app session only.");
});

$("clear-key").addEventListener("click", async () => {
  await call("clear_session_openai_key");
  $("openai-key").value = "";
  showNotice("Session key cleared.");
});

$("check-provider").addEventListener("click", async () => {
  await call("test_provider_configuration", {
    translationProvider: $("provider-check-translation").value,
    analysisProvider: $("provider-check-analysis").value,
  });
  showNotice("Local provider configuration is available.");
});

setProjectEnabled(false);
renderSnapshot(null);

fitSecondaryNavigation();
