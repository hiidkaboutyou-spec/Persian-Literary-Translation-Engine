"use strict";
const byId = (id) => document.getElementById(id);
const snapshot = JSON.parse(byId("snapshot").textContent);
const picker = byId("paragraph");
const filter = byId("dirty-only");
const draft = byId("draft");
const titleInput = byId("title-draft");
const titleError = byId("title-field-error");
const draftError = byId("draft-field-error");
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
const textProblem = (text, bytes) => bytes > limit ? "بند نباید از ۲۵۶ کیبی‌بایت بزرگ‌تر باشد."
  : !/[^\p{White_Space}]/u.test(text) ? "بند نباید خالی باشد."
  : invalidText.test(text) ? "این بند نویسهٔ نامعتبر دارد." : "";
const validText = (text, bytes) => !textProblem(text, bytes);
const splitProblem = "برای چاپ این بند در دو بخش، دقیقاً یک سطر خالی بین دو بخش بدون فاصلهٔ اضافه بگذار.";
const validSplit = text => {
  const parts = text.split("\n\n");
  return parts.length === 2 && parts.every(part =>
    part.length > 0 && !/^\p{White_Space}|\p{White_Space}$/u.test(part));
};
const encoder = new TextEncoder();
const validTitle = text => validText(text, encoder.encode(text).length) &&
  encoder.encode(text).length <= 2048 && !/[\p{Cc}\u2028\u2029]/u.test(text);
const format = new Intl.NumberFormat("fa");
byId("book").textContent = snapshot.project_name;
byId("chapter").textContent = snapshot.title;
const choices = snapshot.paragraphs.map((_, index) => {
  const option = document.createElement("option");
  option.value = String(index);
  option.textContent = `بند ${format.format(index + 1)}`;
  return option;
});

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
  choices[index].textContent = `بند ${format.format(index + 1)}${marked ? " (ویرایش‌شده)" : ""}`;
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
    ? "رفتن به پیش‌نویس عنوان فصل"
    : `رفتن به پیش‌نویس بند ${format.format(location + 1)}`;
}

conflictTarget.addEventListener("click", () => {
  if (conflictLocation === "title") {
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
  const malformed = "این فایل پیش‌نویسِ دانلودشده از ویرایشگر نیست. هیچ پیش‌نویسی تغییر نکرد.";
  const outdated = "فایل با پروژه، فصل یا نسخهٔ ذخیره‌شده هم‌خوان نیست. هیچ پیش‌نویسی تغییر نکرد.";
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
  if (packet.project_id !== snapshot.project_id || packet.chapter_index !== snapshot.chapter_index) {
    return outdated;
  }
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
  return fileCount === 1 ? message : `فایل ${format.format(fileIndex + 1)}: ${message}`;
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
          "این فایل با یکی از پیش‌نویس‌های باز فرق دارد. هیچ پیش‌نویسی تغییر نکرد.");
      }
      const label = location === "title" ? "عنوان فصل" : `بند ${format.format(location + 1)}`;
      const earlier = format.format(next.sources.get(location) + 1);
      return `فایل‌های ${earlier} و ${format.format(fileIndex + 1)} برای ${label} دو تغییر متفاوت دارند. هیچ پیش‌نویسی تغییر نکرد.`;
    }
  }
  if (!packetFits(next.edits, next.title)) {
    return "پیش‌نویس‌های باز و فایل روی‌هم از حد مجاز می‌گذرند. هیچ پیش‌نویسی تغییر نکرد.";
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
    const changes = added.length ? `عنوان و ${format.format(added.length)} بند` : "عنوان فصل";
    return `${changes} به‌صورت پیش‌نویس باز شد. پروژه هنوز تغییر نکرده.`;
  }
  return added.length
    ? `${format.format(added.length)} بند به‌صورت پیش‌نویس باز شد. پروژه هنوز تغییر نکرده.`
    : raws.length === 1 ? "تغییرهای فایل از قبل در پیش‌نویس باز بودند."
    : "تغییرهای فایل‌ها از قبل در پیش‌نویس باز بودند.";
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
    ? `${format.format(hits.length)} بند پیدا شد.`
    : "در بندهای این نما نتیجه‌ای پیدا نشد.";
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
  const titleMessage = invalidTitle ? "عنوان باید یک سطر غیرخالی و حداکثر ۲ کیبی‌بایت باشد." : "";
  const splitMessage = active?.invalidSplit ? splitProblem : "";
  const proseMessage = active?.textProblem || splitMessage;
  showFieldProblem(titleInput, titleError, titleMessage);
  showFieldProblem(draft, draftError, proseMessage);
  showFieldProblem(splitOutput, splitError, splitMessage);
  const changed = [
    ...(titleChanged ? ["عنوان فصل"] : []),
    ...(drafts.size ? [`${format.format(drafts.size)} بند`] : []),
  ];
  invalidLocation = invalidTitle ? "title" : invalid < Infinity ? invalid
    : invalidSplit < Infinity ? invalidSplit : null;
  fixDraft.hidden = invalidLocation === null;
  fixDraft.textContent = invalidLocation === null ? "" : invalidLocation === "title"
    ? "رفتن به عنوان فصل برای اصلاح"
    : `رفتن به بند ${format.format(invalidLocation + 1)} برای اصلاح`;
  save.disabled = !changed.length || invalidLocation !== null || tooLarge;
  saveParagraph.disabled = !validDraft(drafts.get(current()?.paragraph_id));
  saveTitle.disabled = !titleChanged || invalidTitle;
  status.textContent = invalidTitle
    ? "عنوان فصل باید یک سطر غیرخالی و حداکثر ۲ کیبی‌بایت باشد."
    : invalid < Infinity
    ? `بند ${format.format(invalid + 1)} خالی، دارای نویسهٔ نامعتبر یا بیش از ۲۵۶ کیبی‌بایت است.`
    : invalidSplit < Infinity
    ? `در بند ${format.format(invalidSplit + 1)} دقیقاً یک سطر خالی میان دو بخشِ بدون فاصلهٔ اضافه بگذار.`
    : tooLarge ? "حداکثر ۶۴ بند و ۲ میبی‌بایت در هر فایل مجاز است."
    : changed.length ? `${changed.join(" و ")} هنوز در پروژه ذخیره نشده.` : "";
}

fixDraft.addEventListener("click", () => {
  if (invalidLocation === "title") {
    titleInput.focus();
  } else if (invalidLocation !== null) {
    // The invalid paragraph is a draft and is already present in either view.
    picker.value = String(invalidLocation);
    show();
    draft.focus();
  }
});

function show() {
  const paragraph = current();
  if (!paragraph) { refreshControls(); return; }
  byId("source").textContent = paragraph.source;
  const pending = drafts.get(paragraph.paragraph_id);
  const value = normalizeNewlines(pending?.text ?? paragraph.translated);
  if (draft.value !== value) draft.value = value;
  const eligible = paragraph.can_change_publication_split === true;
  splitOptions.hidden = splitOutput.disabled = !eligible;
  splitOutput.checked = pending?.split ?? Boolean(paragraph.publication_split);
  refreshControls();
}

byId("title-draft-panel").hidden = titleInput.disabled = !canEditTitle;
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
  status.textContent = "این فصل بند قابل ویرایش ندارد.";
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
    status.textContent = "فایل تغییرها از ۲ میبی‌بایت بزرگ‌تر است. بندهای کمتری را در هر نوبت ذخیره کن.";
    return;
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
}

const filePrefix = `book-edits-c${snapshot.chapter_index + 1}`;
save.addEventListener("click", () => {
  if (save.disabled) return;
  downloadPacket(bundle(), `${filePrefix}.json`,
    "فایل ویرایش‌های فصل درخواست شد. برای ذخیره در پروژه، آن را با editor-apply اعمال کن.");
});
saveParagraph.addEventListener("click", () => {
  const id = current()?.paragraph_id;
  const item = drafts.get(id);
  if (!validDraft(item)) return;
  downloadPacket(bundle(new Map([[id, item]]), null), `${filePrefix}-p${currentIndex() + 1}.json`,
    "دانلود همین بند درخواست شد. بقیهٔ پیش‌نویس‌ها هنوز در ویرایشگرند؛ پروژه تغییر نکرده.");
});
saveTitle.addEventListener("click", () => {
  if (pendingTitle === null || !validTitle(pendingTitle)) return;
  downloadPacket(bundle(new Map(), pendingTitle), `${filePrefix}-title.json`,
    "دانلود فقط عنوان درخواست شد. پیش‌نویس‌ها هنوز در ویرایشگرند؛ پروژه تغییر نکرده.");
});

restore.addEventListener("change", async () => {
  const files = Array.from(restore.files);
  restore.value = "";
  if (!files.length || restore.disabled) return;
  showConflictTarget(null);
  if (files.length > maxRestoreFiles ||
      files.reduce((size, file) => size + file.size, 0) > maxRestoreBytes) {
    restoreStatus.textContent = "حداکثر ۶۴ فایل و ۴ میبی‌بایت را یک‌جا انتخاب کن. هیچ پیش‌نویسی تغییر نکرد.";
    return;
  }
  const badSize = files.findIndex(file => file.size === 0 || file.size > packetLimit);
  if (badSize >= 0) {
    restoreStatus.textContent = fileMessage(badSize, files.length,
      "هر فایل پیش‌نویس باید حداکثر ۲ میبی‌بایت باشد. هیچ پیش‌نویسی تغییر نکرد.");
    return;
  }
  restore.disabled = true;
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
          "خواندن فایل پیش‌نویس ممکن نبود. هیچ پیش‌نویسی تغییر نکرد.");
        return;
      }
    }
    restoreStatus.textContent = restorePackets(raws);
  } finally {
    restore.disabled = false;
  }
});

window.addEventListener("beforeunload", (event) => {
  if (drafts.size || pendingTitle !== null) {
    event.preventDefault();
    event.returnValue = "";
  }
});
