"use strict";
const english = document.documentElement?.lang === "en";
const tr = (persian, translation) => english ? translation : persian;
const byId = (id) => document.getElementById(id);
const snapshot = JSON.parse(byId("snapshot").textContent);
const picker = byId("paragraph");
const filter = byId("dirty-only");
const draft = byId("draft");
const titleInput = byId("title-draft");
const titleError = byId("title-field-error");
const draftError = byId("draft-field-error");
const markerHelp = byId("marker-help");
// This hint recognizes common EPUB markers; the engine validates their structure.
const hasMarker = text => /<(?:m\d+>|r\d+\/>|(?:m|keep) id="[^"]+">)/u.test(text);
const splitError = byId("split-field-error");
const canEditTitle = typeof snapshot.title_edit_basis === "string";
let pendingTitle = null;
const splitOutput = byId("split-output");
const splitOptions = byId("split-options");
const save = byId("download");
const saveParagraph = byId("download-paragraph");
const saveTitle = byId("download-title");
const discard = byId("discard");
const status = byId("status");
const fixDraft = byId("fix-draft");
let invalidLocation = null;
const restore = byId("restore-file");
const restoreStatus = byId("restore-status");
const conflictTarget = byId("restore-conflict-target");
let conflictLocation = null;
const find = byId("find-text");
const findNext = byId("find-next");
const findPrevious = byId("find-previous");
const findResult = byId("find-result");
const drafts = new Map();
const normalizeNewlines = (text) => text.replace(/\r\n?/g, "\n");
const currentIndex = () => Number(picker.value);
const current = () => snapshot.paragraphs[currentIndex()];
const limit = 256 * 1024;
const packetLimit = 2 * 1024 * 1024;
const maxEdits = 64;
const maxRestoreFiles = 64;
const maxRestoreBytes = 4 * 1024 * 1024;
const indexById = new Map(snapshot.paragraphs.map((entry, index) => [entry.paragraph_id, index]));
const invalidText = /[^\u0009\u000a\u000d\u0020-\uD7FF\uE000-\uFFFD\u{10000}-\u{10FFFF}]/u;
const textProblem = (text, bytes) => bytes > limit ? tr("بند نباید از ۲۵۶ کیبی‌بایت بزرگ‌تر باشد.", "Paragraphs must be at most 256 KiB.")
  : !/[^\p{White_Space}]/u.test(text) ? tr("بند نباید خالی باشد.", "Enter some text for this paragraph.")
  : invalidText.test(text) ? tr("این بند نویسهٔ نامعتبر دارد.", "This paragraph contains an invalid character.") : "";
const validText = (text, bytes) => !textProblem(text, bytes);
const splitProblem = tr("برای چاپ این بند در دو بخش، دقیقاً یک سطر خالی بین دو بخش بدون فاصلهٔ اضافه بگذار.", "To split this paragraph, leave exactly one blank line and no extra space between the two parts.");
const validSplit = text => {
  const parts = text.split("\n\n");
  return parts.length === 2 && parts.every(part =>
    part.length > 0 && !/^\p{White_Space}|\p{White_Space}$/u.test(part));
};
const encoder = new TextEncoder();
const validTitle = text => validText(text, encoder.encode(text).length) &&
  encoder.encode(text).length <= 2048 && !/[\p{Cc}\u2028\u2029]/u.test(text);
const format = new Intl.NumberFormat(english ? "en" : "fa");
byId("book").textContent = snapshot.project_name;
byId("chapter").textContent = snapshot.title;
const choices = snapshot.paragraphs.map((_, index) => {
  const option = document.createElement("option");
  option.value = String(index);
  option.textContent = tr(`بند ${format.format(index + 1)}`, `Paragraph ${format.format(index + 1)}`);
  return option;
});

function revealTitleTools() {
  const panel = titleInput.closest?.(".document-title-tools");
  if (panel) panel.open = true;
}

function redrawPicker(preferred) {
  if (!drafts.size) filter.checked = false;
  const visible = filter.checked
    ? choices.filter((_, index) => drafts.has(snapshot.paragraphs[index].paragraph_id))
    : choices;
  picker.replaceChildren();
  const options = document.createDocumentFragment();
  for (const option of visible) options.append(option);
  picker.append(options);
  const target = visible.find(option => Number(option.value) >= preferred) ?? visible[0];
  if (target) picker.value = target.value;
}

function updateLabel(index) {
  const marked = drafts.has(snapshot.paragraphs[index].paragraph_id);
  choices[index].textContent = tr(`بند ${format.format(index + 1)}${marked ? " (ویرایش‌شده)" : ""}`, `Paragraph ${format.format(index + 1)}${marked ? " (edited)" : ""}`);
}

function packetEdit(entry, text, split) {
  const edit = {paragraph_id: entry.paragraph_id, basis: entry.basis, new_text: text};
  if (split !== Boolean(entry.publication_split)) edit.publication_split = split;
  return edit;
}

function prepareDraft(entry, text, bytes, split) {
  const edit = packetEdit(entry, text, split);
  return {
    text, split, edit, packetBytes: encoder.encode(JSON.stringify(edit)).length,
    textProblem: textProblem(text, bytes), invalidSplit: split && !validSplit(text),
  };
}

function packetHeader(pending, title) {
  const version = title !== null ? 4 :
    [...pending.values()].some(next => Object.hasOwn(next.edit, "publication_split")) ? 3 : 2;
  const header = {version, project_id: snapshot.project_id, chapter_index: snapshot.chapter_index};
  if (title !== null) header.title = {basis: snapshot.title_edit_basis, new_title: title};
  return header;
}

function bundle(pending = drafts, title = pendingTitle) {
  return {...packetHeader(pending, title), edits: snapshot.paragraphs
    .filter(entry => pending.has(entry.paragraph_id))
    .map(entry => pending.get(entry.paragraph_id).edit)};
}

function packetFits(pending, title) {
  if (pending.size > maxEdits) return false;
  // Count the UTF-8 JSON header, cached per-edit JSON, and array commas.
  // Only the changed paragraph needs to be encoded again while typing.
  const shell = encoder.encode(JSON.stringify({...packetHeader(pending, title), edits: []})).length;
  let size = shell + Math.max(0, pending.size - 1);
  for (const edit of pending.values()) size += edit.packetBytes;
  return size <= packetLimit;
}

// Only accept packets produced by this editor. Requiring the canonical JSON
// encoding also rejects duplicate keys, alternate escapes and hidden BOMs.
function hasKeys(record, keys) {
  return record !== null && typeof record === "object" && !Array.isArray(record) &&
    Object.keys(record).join(" ") === keys;
}

function showConflictTarget(location) {
  conflictLocation = location;
  conflictTarget.hidden = location === null;
  conflictTarget.textContent = location === null ? "" : location === "title"
    ? tr("رفتن به پیش‌نویس عنوان فصل", "Go to the chapter title draft")
    : tr(`رفتن به پیش‌نویس بند ${format.format(location + 1)}`, `Go to the draft for paragraph ${format.format(location + 1)}`);
}

conflictTarget.addEventListener("click", () => {
  if (conflictLocation === "title") {
    revealTitleTools();
    titleInput.focus();
  } else if (conflictLocation !== null) {
    const index = conflictLocation;
    // The target is an existing local draft. The filtered view may select it
    // directly; no draft is imported, discarded or silently switched on error.
    picker.value = String(index);
    show();
    draft.focus();
  }
});

// Stage changes without touching the live editor. All selected files must pass.
function stageRestorePacket(raw, next, fileIndex) {
  const malformed = tr("این فایل پیش‌نویسِ دانلودشده از ویرایشگر نیست. هیچ پیش‌نویسی تغییر نکرد.", "This is not a draft file from this editor. No drafts changed.");
  const wrongBook = tr("فایل با این پروژه هم‌خوان نیست. فضای مرورگرِ کتاب مربوط به فایل را باز کنید. هیچ پیش‌نویسی تغییر نکرد.", "This draft is for a different book. Open that book’s browser workspace. No drafts changed.");
  const wrongChapter = tr("فایل با این فصل هم‌خوان نیست. ویرایشگر آفلاینِ همان فصل را باز کنید. هیچ پیش‌نویسی تغییر نکرد.", "This draft is for a different chapter. Open the offline editor for that chapter. No drafts changed.");
  const outdated = tr("فایل با نسخهٔ ذخیره‌شدهٔ فصل هم‌خوان نیست. فایل را نگه دارید و پیش از اعمال، آن را با نسخهٔ فعلی فصل مقایسه کنید. هیچ پیش‌نویسی تغییر نکرد.", "This draft does not match the saved revision. Keep the file and compare it with the current chapter before applying it. No drafts changed.");
  let packet;
  try {
    packet = JSON.parse(raw);
  } catch {
    return malformed;
  }
  const hasTitle = packet?.version === 4;
  const keys = hasTitle ? "version project_id chapter_index title edits" : "version project_id chapter_index edits";
  if (!hasKeys(packet, keys) || ![2,3,4].includes(packet.version) ||
      !Array.isArray(packet.edits) || (!hasTitle && !packet.edits.length) ||
      packet.edits.length > maxEdits || JSON.stringify(packet) !== raw) {
    return malformed;
  }
  if (packet.project_id !== snapshot.project_id) return wrongBook;
  if (packet.chapter_index !== snapshot.chapter_index) return wrongChapter;
  let firstConflict = null;
  if (hasTitle) {
    const heading = packet.title;
    if (!hasKeys(heading, "basis new_title") || typeof heading.basis !== "string" ||
        typeof heading.new_title !== "string" || !validTitle(heading.new_title)) return malformed;
    if (!canEditTitle || heading.basis !== snapshot.title_edit_basis) return outdated;
    if (heading.new_title === snapshot.title) return malformed;
    if (next.title !== null && next.title !== heading.new_title) {
      firstConflict = "title";
    } else {
      next.title = heading.new_title;
      if (!next.sources.has("title")) next.sources.set("title", fileIndex);
    }
  }
  let previousIndex = -1;
  let hasLayout = false;
  for (const edit of packet.edits) {
    const layout = packet.version >= 3 && hasKeys(edit, "paragraph_id basis new_text publication_split");
    if ((!layout && !hasKeys(edit, "paragraph_id basis new_text")) ||
        (layout && typeof edit.publication_split !== "boolean") || typeof edit.new_text !== "string" ||
        typeof edit.paragraph_id !== "string" || typeof edit.basis !== "string" ||
        edit.new_text.includes("\r")) return malformed;
    const index = indexById.get(edit.paragraph_id);
    if (index === undefined || edit.basis !== snapshot.paragraphs[index].basis) return outdated;
    const paragraph = snapshot.paragraphs[index];
    const savedSplit = Boolean(paragraph.publication_split);
    const split = layout ? edit.publication_split : savedSplit;
    if (layout && (split === savedSplit || paragraph.can_change_publication_split !== true)) return malformed;
    hasLayout ||= layout;
    // Downloaded packets have source order, no duplicates, and contain changes only.
    const bytes = encoder.encode(edit.new_text).length;
    if (index <= previousIndex || !validText(edit.new_text, bytes) || (split && !validSplit(edit.new_text)) ||
        (edit.new_text === normalizeNewlines(paragraph.translated) && split === savedSplit)) return malformed;
    previousIndex = index;
    const existing = next.edits.get(edit.paragraph_id);
    if (existing && (existing.text !== edit.new_text || existing.split !== split)) {
      firstConflict ??= index;
    } else if (!existing) {
      next.edits.set(edit.paragraph_id, prepareDraft(paragraph, edit.new_text, bytes, split));
      next.added.push(index);
      next.sources.set(index, fileIndex);
    }
  }
  if (packet.version === 3 && !hasLayout) return malformed;
  return firstConflict === null ? null : {location: firstConflict};
}

function fileMessage(fileIndex, fileCount, message) {
  // A file name can contain private text. Report only its selection order.
  return fileCount === 1 ? message : tr(`فایل ${format.format(fileIndex + 1)}: ${message}`, `File ${format.format(fileIndex + 1)}: ${message}`);
}

function restorePackets(raws) {
  // Form the combined draft from the *current* editor after the file reads.
  // Someone could still have typed, changed the title or discarded an edit.
  const next = {edits: new Map(drafts), title: pendingTitle, added: [], sources: new Map()};
  for (const [fileIndex, raw] of raws.entries()) {
    const error = stageRestorePacket(raw, next, fileIndex);
    if (typeof error === "string") return fileMessage(fileIndex, raws.length, error);
    if (error) {
      const {location} = error;
      const open = location === "title" ? pendingTitle !== null
        : drafts.has(snapshot.paragraphs[location].paragraph_id);
      if (open) {
        showConflictTarget(location);
        return fileMessage(fileIndex, raws.length,
          tr("این فایل با یکی از پیش‌نویس‌های باز فرق دارد. هیچ پیش‌نویسی تغییر نکرد.", "This file conflicts with an open draft. No drafts changed."));
      }
      const label = location === "title" ? tr("عنوان فصل", "the chapter title") : tr(`بند ${format.format(location + 1)}`, `paragraph ${format.format(location + 1)}`);
      const earlier = format.format(next.sources.get(location) + 1);
      return tr(`فایل‌های ${earlier} و ${format.format(fileIndex + 1)} برای ${label} دو تغییر متفاوت دارند. هیچ پیش‌نویسی تغییر نکرد.`, `Files ${earlier} and ${format.format(fileIndex + 1)} contain different edits for ${label}. No drafts changed.`);
    }
  }
  if (!packetFits(next.edits, next.title)) {
    return tr("پیش‌نویس‌های باز و فایل روی‌هم از حد مجاز می‌گذرند. هیچ پیش‌نویسی تغییر نکرد.", "The open drafts and selected files together exceed the limit. No drafts changed.");
  }
  const {added} = next;
  for (const index of added) {
    const id = snapshot.paragraphs[index].paragraph_id;
    drafts.set(id, next.edits.get(id));
    updateLabel(index);
  }
  const titleAdded = pendingTitle === null && next.title !== null;
  if (titleAdded) {
    pendingTitle = next.title;
    titleInput.value = next.title;
  }
  if (filter.checked && added.length) redrawPicker(currentIndex());
  show();
  if (titleAdded) {
    const changes = added.length ? tr(`عنوان و ${format.format(added.length)} بند`, `the chapter title and ${format.format(added.length)} ${added.length === 1 ? "paragraph" : "paragraphs"}`) : tr("عنوان فصل", "the chapter title");
    return tr(`${changes} به‌صورت پیش‌نویس باز شد. پروژه هنوز تغییر نکرده.`, `Opened drafts for ${changes}. The project has not changed.`);
  }
  return added.length
    ? tr(`${format.format(added.length)} بند به‌صورت پیش‌نویس باز شد. پروژه هنوز تغییر نکرده.`, `Opened ${format.format(added.length)} ${added.length === 1 ? "paragraph draft" : "paragraph drafts"}. The project has not changed.`)
    : raws.length === 1 ? tr("تغییرهای فایل از قبل در پیش‌نویس باز بودند.", "This file’s edits are already open.")
    : tr("تغییرهای فایل‌ها از قبل در پیش‌نویس باز بودند.", "These files’ edits are already open.");
}

// Search compares the exact Unicode text in the current view, including
// unsaved in-memory drafts. It does not normalize Persian or alter the packet.
function matches() {
  const needle = find.value.trim();
  if (!needle) return [];
  return Array.from(picker.options, option => Number(option.value)).filter(index => {
    const paragraph = snapshot.paragraphs[index];
    const translated = drafts.get(paragraph.paragraph_id)?.text ?? paragraph.translated;
    return paragraph.source.includes(needle) || translated.includes(needle);
  });
}

function updateFind() {
  const hits = matches();
  findNext.disabled = findPrevious.disabled = !hits.length;
  const message = !find.value.trim() ? "" : hits.length
    ? tr(`${format.format(hits.length)} بند پیدا شد.`, `${format.format(hits.length)} ${hits.length === 1 ? "paragraph" : "paragraphs"} found.`)
    : tr("در بندهای این نما نتیجه‌ای پیدا نشد.", "No matching paragraphs in this view.");
  if (findResult.textContent !== message) findResult.textContent = message;
}

function moveToMatch(direction) {
  const hits = matches();
  if (!hits.length) return;
  const current = currentIndex();
  const next = direction > 0
    ? hits.find(index => index > current) ?? hits[0]
    : hits.reverse().find(index => index < current) ?? hits[0];
  // Only an explicit navigation action can change the active editable target.
  picker.value = String(next);
  show();
}

function validDraft(item) {
  return Boolean(item && !item.textProblem && !item.invalidSplit);
}

function showFieldProblem(field, help, problem) {
  if (problem) field.setAttribute("aria-invalid", "true");
  else field.removeAttribute("aria-invalid");
  help.textContent = problem;
  help.hidden = !problem;
}

function refreshControls() {
  updateFind();
  filter.disabled = !drafts.size;
  discard.disabled = !drafts.has(current()?.paragraph_id);
  let invalid = Infinity;
  let invalidSplit = Infinity;
  for (const [id, item] of drafts) {
    const index = indexById.get(id);
    if (item.textProblem) invalid = Math.min(index, invalid);
    if (item.invalidSplit) invalidSplit = Math.min(index, invalidSplit);
  }
  const tooLarge = !packetFits(drafts, pendingTitle);
  const titleChanged = pendingTitle !== null;
  const invalidTitle = titleChanged && !validTitle(pendingTitle);
  const active = drafts.get(current()?.paragraph_id);
  // The current control has its own description even if a different field
  // wins priority in the global download-status summary.
  const titleMessage = invalidTitle ? tr("عنوان باید یک سطر غیرخالی و حداکثر ۲ کیبی‌بایت باشد.", "Enter a title on one line, up to 2 KiB.") : "";
  const splitMessage = active?.invalidSplit ? splitProblem : "";
  const proseMessage = active?.textProblem || splitMessage;
  showFieldProblem(titleInput, titleError, titleMessage);
  showFieldProblem(draft, draftError, proseMessage);
  showFieldProblem(splitOutput, splitError, splitMessage);
  const changed = [
    ...(titleChanged ? [tr("عنوان فصل", "the chapter title")] : []),
    ...(drafts.size ? [tr(`${format.format(drafts.size)} بند`, `${format.format(drafts.size)} ${drafts.size === 1 ? "paragraph" : "paragraphs"}`)] : []),
  ];
  invalidLocation = invalidTitle ? "title" : invalid < Infinity ? invalid
    : invalidSplit < Infinity ? invalidSplit : null;
  fixDraft.hidden = invalidLocation === null;
  fixDraft.textContent = invalidLocation === null ? "" : invalidLocation === "title"
    ? tr("رفتن به عنوان فصل برای اصلاح", "Go to the chapter title to correct it")
    : tr(`رفتن به بند ${format.format(invalidLocation + 1)} برای اصلاح`, `Go to paragraph ${format.format(invalidLocation + 1)} to correct it`);
  save.disabled = !changed.length || invalidLocation !== null || tooLarge;
  saveParagraph.disabled = !validDraft(drafts.get(current()?.paragraph_id));
  saveTitle.disabled = !titleChanged || invalidTitle;
  status.textContent = invalidTitle
    ? tr("عنوان فصل باید یک سطر غیرخالی و حداکثر ۲ کیبی‌بایت باشد.", "Enter a chapter title on one line, up to 2 KiB.")
    : invalid < Infinity
    ? tr(`بند ${format.format(invalid + 1)} خالی، دارای نویسهٔ نامعتبر یا بیش از ۲۵۶ کیبی‌بایت است.`, `Paragraph ${format.format(invalid + 1)} is empty, contains an invalid character, or exceeds 256 KiB.`)
    : invalidSplit < Infinity
    ? tr(`در بند ${format.format(invalidSplit + 1)} دقیقاً یک سطر خالی میان دو بخشِ بدون فاصلهٔ اضافه بگذار.`, `In paragraph ${format.format(invalidSplit + 1)}, separate the two parts with one blank line and no extra space.`)
    : tooLarge ? tr("حداکثر ۶۴ بند و ۲ میبی‌بایت در هر فایل مجاز است.", "A file can contain up to 64 paragraphs and 2 MiB.")
    : changed.length ? tr(`${changed.join(" و ")} هنوز در پروژه ذخیره نشده.`, `Not saved to the project: ${changed.join(" and ")}.`) : "";
}

fixDraft.addEventListener("click", () => {
  if (invalidLocation === "title") {
    revealTitleTools();
    titleInput.focus();
  } else if (invalidLocation !== null) {
    // The invalid paragraph is a draft and is already present in either view.
    picker.value = String(invalidLocation);
    show();
    draft.focus();
  }
});

// These are review cues for copied text, never instructions to alter the source.
const pageHeaderPattern = /^([A-Za-z][A-Za-z '’-]{1,46})\s+\|\s+([0-9]{1,4})(?=\s|$)/u;
const pageHeaderKeys = new Map();
const firstPageByHeader = new Map();
const repeatedHeaders = new Set();
for (const paragraph of snapshot.paragraphs) {
  const match = pageHeaderPattern.exec(paragraph.source);
  if (!match) continue;
  const header = match[1].trim().toLowerCase();
  const number = Number(match[2]);
  pageHeaderKeys.set(paragraph.paragraph_id, header);
  if (!firstPageByHeader.has(header)) firstPageByHeader.set(header, number);
  else if (firstPageByHeader.get(header) !== number) repeatedHeaders.add(header);
}

function showSourceCopyHint(paragraph) {
  // Plain text ingestion may turn the original line break into a space.
  // Only react to the explicit Unicode hyphen separated from the following word.
  const possibleSplit = /[A-Za-z]{2}\u2010[ \t\r\n]+[a-z]{2}/u.test(paragraph.source);
  const possibleHeader = repeatedHeaders.has(pageHeaderKeys.get(paragraph.paragraph_id));
  const parts = [];
  if (possibleSplit) parts.push(tr("واژه‌ای که با شکست سطر دوپاره شده", "a word split at a line break"));
  if (possibleHeader) parts.push(tr("سربرگ تکراری صفحه", "a repeated page header"));
  const message = parts.length ? tr(
    "قالب‌بندی احتمالیِ متنِ کپی‌شده: " + parts.join(" و ") + ". با نسخهٔ اصلی مقایسه کن؛ متن مبنا تغییر نکرده.",
    "Possible copied-page formatting: " + parts.join(" and ") + ". Check against the original. The source text is unchanged.",
  ) : "";
  const hint = byId("source-copy-hint");
  if (hint.textContent !== message) hint.textContent = message;
}

function show() {
  const paragraph = current();
  if (!paragraph) { refreshControls(); return; }
  byId("source").textContent = paragraph.source;
  showSourceCopyHint(paragraph);
  const marked = hasMarker(paragraph.source);
  markerHelp.hidden = !marked;
  draft.setAttribute("aria-describedby", marked ? "draft-field-error marker-help" : "draft-field-error");
  const pending = drafts.get(paragraph.paragraph_id);
  const value = normalizeNewlines(pending?.text ?? paragraph.translated);
  if (draft.value !== value) draft.value = value;
  const eligible = paragraph.can_change_publication_split === true;
  splitOptions.hidden = splitOutput.disabled = !eligible;
  splitOutput.checked = pending?.split ?? Boolean(paragraph.publication_split);
  refreshControls();
}

const sourceToggle = byId("source-toggle");
const sourcePanel = byId("source-panel");
let sourceExpanded = false;
if (snapshot.paragraphs.length) {
  sourceToggle.hidden = false;
  sourcePanel.setAttribute("data-collapsed", "");
  sourceToggle.addEventListener("click", () => {
    sourceExpanded = !sourceExpanded;
    sourceToggle.setAttribute("aria-expanded", String(sourceExpanded));
    sourceToggle.textContent = sourceExpanded
      ? tr("پنهان کردن متن مبنا", "Hide source text")
      : tr("نمایش متن مبنا", "Show source text");
    if (sourceExpanded) sourcePanel.removeAttribute("data-collapsed");
    else sourcePanel.setAttribute("data-collapsed", "");
  });
}

byId("title-draft-panel").hidden = titleInput.disabled = !canEditTitle;
const titleTools = titleInput.closest?.(".document-title-tools");
if (titleTools) titleTools.hidden = !canEditTitle;
if (canEditTitle) {
  titleInput.value = snapshot.title;
  titleInput.addEventListener("input", () => {
    showConflictTarget(null);
    pendingTitle = titleInput.value === snapshot.title ? null : titleInput.value;
    refreshControls();
  });
  restore.disabled = false;
}
if (snapshot.paragraphs.length) {
  picker.disabled = false;
  draft.disabled = false;
  find.disabled = false;
  restore.disabled = false;
  redrawPicker(0);
  show();
} else {
  status.textContent = tr("این فصل بند قابل ویرایش ندارد.", "This chapter has no editable paragraphs.");
}

picker.addEventListener("change", show);
find.addEventListener("input", updateFind);
find.addEventListener("keydown", event => {
  if (event.key === "Enter" && !event.isComposing) {
    event.preventDefault();
    moveToMatch(event.shiftKey ? -1 : 1);
  }
});
findNext.addEventListener("click", () => moveToMatch(1));
findPrevious.addEventListener("click", () => moveToMatch(-1));
filter.addEventListener("change", () => {
  redrawPicker(currentIndex());
  show();
});
function updateDraft() {
  showConflictTarget(null);
  const index = currentIndex();
  const paragraph = current();
  const wasDirty = drafts.has(paragraph.paragraph_id);
  const savedSplit = Boolean(paragraph.publication_split);
  const split = splitOutput.disabled ? savedSplit : splitOutput.checked;
  if (draft.value === normalizeNewlines(paragraph.translated) && split === savedSplit) {
    drafts.delete(paragraph.paragraph_id);
    if (filter.checked) {
      // Return to the full list without retargeting the text field while
      // someone is typing, even when other paragraphs still have drafts.
      filter.checked = false;
      redrawPicker(index);
    }
  } else {
    drafts.set(paragraph.paragraph_id, prepareDraft(paragraph, draft.value, encoder.encode(draft.value).length, split));
  }
  if (wasDirty !== drafts.has(paragraph.paragraph_id)) updateLabel(index);
  refreshControls();
}
draft.addEventListener("input", updateDraft);
splitOutput.addEventListener("change", updateDraft);
discard.addEventListener("click", () => {
  showConflictTarget(null);
  const index = currentIndex();
  drafts.delete(current().paragraph_id);
  updateLabel(index);
  if (filter.checked) redrawPicker(index);
  show();
  draft.focus();
});

function downloadPacket(packetValue, filename, message) {
  const packet = JSON.stringify(packetValue);
  if (encoder.encode(packet).length > packetLimit) {
    status.textContent = tr("فایل تغییرها از ۲ میبی‌بایت بزرگ‌تر است. بندهای کمتری را در هر نوبت ذخیره کن.", "This file exceeds 2 MiB. Download fewer paragraphs at a time.");
    return false;
  }
  const url = URL.createObjectURL(new Blob([packet], {
    type: "application/json",
  }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
  status.textContent = message;
  return true;
}

const filePrefix = `book-edits-c${snapshot.chapter_index + 1}`;
function downloadChapterEdits() {
  if (save.disabled) return false;
  return downloadPacket(bundle(), `${filePrefix}.json`,
    tr("فایل ویرایش‌های فصل درخواست شد. برای ذخیره در پروژه، آن را با editor-apply اعمال کن.", "Chapter edit download requested. Apply the file to save the edits to your project."));
}
save.addEventListener("click", downloadChapterEdits);
saveParagraph.addEventListener("click", () => {
  const id = current()?.paragraph_id;
  const item = drafts.get(id);
  if (!validDraft(item)) return;
  downloadPacket(bundle(new Map([[id, item]]), null), `${filePrefix}-p${currentIndex() + 1}.json`,
    tr("دانلود همین بند درخواست شد. بقیهٔ پیش‌نویس‌ها هنوز در ویرایشگرند؛ پروژه تغییر نکرده.", "Paragraph download requested. Other drafts remain open. The project has not changed."));
});
saveTitle.addEventListener("click", () => {
  if (pendingTitle === null || !validTitle(pendingTitle)) return;
  downloadPacket(bundle(new Map(), pendingTitle), `${filePrefix}-title.json`,
    tr("دانلود فقط عنوان درخواست شد. پیش‌نویس‌ها هنوز در ویرایشگرند؛ پروژه تغییر نکرده.", "Title download requested. Your drafts remain open. The project has not changed."));
});

restore.addEventListener("change", async () => {
  const files = Array.from(restore.files);
  restore.value = "";
  if (!files.length || restore.disabled) return;
  showConflictTarget(null);
  if (files.length > maxRestoreFiles ||
      files.reduce((size, file) => size + file.size, 0) > maxRestoreBytes) {
    restoreStatus.textContent = tr("حداکثر ۶۴ فایل و ۴ میبی‌بایت را یک‌جا انتخاب کن. هیچ پیش‌نویسی تغییر نکرد.", "Select up to 64 files totaling at most 4 MiB. No drafts changed.");
    return;
  }
  const badSize = files.findIndex(file => file.size === 0 || file.size > packetLimit);
  if (badSize >= 0) {
    restoreStatus.textContent = fileMessage(badSize, files.length,
      tr("هر فایل پیش‌نویس باید حداکثر ۲ میبی‌بایت باشد. هیچ پیش‌نویسی تغییر نکرد.", "Each draft file must be at most 2 MiB. No drafts changed."));
    return;
  }
  const restoreWasFocused = document.activeElement === restore;
  restore.disabled = true;
  restoreStatus.textContent = tr("در حال باز کردن فایل‌های پیش‌نویس…", "Opening draft files…");
  try {
    const decoder = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true});
    const raws = [];
    for (const [fileIndex, file] of files.entries()) {
      try {
        const content = await file.arrayBuffer();
        if (content.byteLength !== file.size) throw new Error("file changed while reading");
        raws.push(decoder.decode(content));
      } catch {
        restoreStatus.textContent = fileMessage(fileIndex, files.length,
          tr("خواندن فایل پیش‌نویس ممکن نبود. هیچ پیش‌نویسی تغییر نکرد.", "This draft file could not be read. No drafts changed."));
        return;
      }
    }
    restoreStatus.textContent = restorePackets(raws);
  } finally {
    restore.disabled = false;
    if (restoreWasFocused && document.activeElement === document.body) restore.focus();
  }
});

const hasDrafts = () => drafts.size > 0 || pendingTitle !== null;
const workspaceReturn = byId("workspace-return");
const workspaceDialog = byId("workspace-leave-dialog");
let confirmedWorkspaceExit = false;

if (workspaceReturn && typeof workspaceDialog?.showModal === "function") {
  const keepEditing = byId("workspace-keep-editing");
  const leaveChapter = byId("workspace-leave-chapter");
  const saveBeforeLeaving = byId("workspace-download-edits");
  const downloadStatus = byId("workspace-download-status");
  workspaceReturn.addEventListener("click", (event) => {
    // Following the link in a new tab leaves this page and its drafts intact.
    if (event.defaultPrevented || event.button !== 0 || event.metaKey ||
        event.ctrlKey || event.shiftKey || event.altKey || !hasDrafts()) return;
    event.preventDefault();
    if (!workspaceDialog.open) {
      saveBeforeLeaving.disabled = save.disabled;
      downloadStatus.textContent = save.disabled
        ? "Keep editing to fix the draft or download valid edits separately." : "";
      workspaceDialog.showModal();
    }
  });
  saveBeforeLeaving.addEventListener("click", () => {
    if (!workspaceDialog.open || !downloadChapterEdits()) return;
    downloadStatus.textContent = "Download requested. Check your downloads before leaving. The project hasn’t changed.";
  });
  keepEditing.addEventListener("click", () => workspaceDialog.close());
  workspaceDialog.addEventListener("close", () => workspaceReturn.focus());
  leaveChapter.addEventListener("click", () => {
    // This is the fixed local index, after explicit confirmation. Consume
    // the exception once; if the navigation doesn't occur, rearm the guard.
    confirmedWorkspaceExit = true;
    workspaceDialog.close();
    setTimeout(() => { confirmedWorkspaceExit = false; }, 1500);
    window.location.assign(workspaceReturn.href);
  });
  window.addEventListener("pageshow", () => { confirmedWorkspaceExit = false; });
}

window.addEventListener("beforeunload", (event) => {
  if (confirmedWorkspaceExit) {
    confirmedWorkspaceExit = false;
  } else if (hasDrafts()) {
    event.preventDefault();
    event.returnValue = "";
  }
});
