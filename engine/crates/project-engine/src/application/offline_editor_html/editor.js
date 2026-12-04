"use strict";
const byId = (id) => document.getElementById(id);
const snapshot = JSON.parse(byId("snapshot").textContent);
const picker = byId("paragraph");
const filter = byId("dirty-only");
const draft = byId("draft");
const save = byId("download");
const discard = byId("discard");
const status = byId("status");
const find = byId("find-text");
const findNext = byId("find-next");
const findPrevious = byId("find-previous");
const findResult = byId("find-result");
const drafts = new Map();
const normalizeNewlines = (text) => text.replace(/\r\n?/g, "\n");
const currentIndex = () => Number(picker.value);
const current = () => snapshot.paragraphs[currentIndex()];
const limit = 256 * 1024;
const encoder = new TextEncoder();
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

function bundle() {
  const edits = snapshot.paragraphs.filter(entry => drafts.has(entry.paragraph_id)).map(entry => ({
    paragraph_id: entry.paragraph_id,
    basis: entry.basis,
    new_text: drafts.get(entry.paragraph_id).text,
  }));
  return {
    version: 2,
    project_id: snapshot.project_id,
    chapter_index: snapshot.chapter_index,
    edits,
  };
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

function refreshControls() {
  updateFind();
  filter.disabled = !drafts.size;
  discard.disabled = !drafts.has(current().paragraph_id);
  const pending = Array.from(drafts.values());
  const invalid = pending.some(x => !x.text.trim() || x.bytes > limit);
  const tooLarge = drafts.size > 64 ||
    pending.reduce((total,x) => total + x.bytes, 0) > 2 * 1024 * 1024;
  save.disabled = !drafts.size || invalid || tooLarge;
  status.textContent = invalid
    ? "یکی از بندهای ویرایش‌شده خالی یا از حد مجاز ۲۵۶ کیبی‌بایت طولانی‌تر است."
    : tooLarge ? "حداکثر ۶۴ بند و ۲ میبی‌بایت در هر فایل مجاز است."
    : drafts.size ? `${format.format(drafts.size)} بند هنوز در پروژه ذخیره نشده.` : "";
}

function show() {
  const paragraph = current();
  byId("source").textContent = paragraph.source;
  draft.value = drafts.get(paragraph.paragraph_id)?.text ?? paragraph.translated;
  refreshControls();
}

if (snapshot.paragraphs.length) {
  picker.disabled = false;
  draft.disabled = false;
  find.disabled = false;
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
draft.addEventListener("input", () => {
  const index = currentIndex();
  const paragraph = current();
  const wasDirty = drafts.has(paragraph.paragraph_id);
  if (draft.value === normalizeNewlines(paragraph.translated)) {
    drafts.delete(paragraph.paragraph_id);
    if (filter.checked) {
      // Return to the full list without retargeting the text field while
      // someone is typing, even when other paragraphs still have drafts.
      filter.checked = false;
      redrawPicker(index);
    }
  } else {
    drafts.set(paragraph.paragraph_id, {text:draft.value, bytes:encoder.encode(draft.value).length});
  }
  if (wasDirty !== drafts.has(paragraph.paragraph_id)) updateLabel(index);
  refreshControls();
});
discard.addEventListener("click", () => {
  const index = currentIndex();
  drafts.delete(current().paragraph_id);
  updateLabel(index);
  if (filter.checked) redrawPicker(index);
  show();
  draft.focus();
});

save.addEventListener("click", () => {
  const packet = JSON.stringify(bundle());
  if (encoder.encode(packet).length > 2 * 1024 * 1024) {
    status.textContent = "فایل تغییرها از ۲ میبی‌بایت بزرگ‌تر است. بندهای کمتری را در هر نوبت ذخیره کن.";
    return;
  }
  const url = URL.createObjectURL(new Blob([packet], {
    type: "application/json",
  }));
  const link = document.createElement("a");
  link.href = url;
  link.download = `book-edits-c${snapshot.chapter_index + 1}.json`;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
  status.textContent = "فایل ویرایش‌های فصل درخواست شد. برای ذخیره در پروژه، آن را با editor-apply اعمال کن.";
});

window.addEventListener("beforeunload", (event) => {
  if (drafts.size) {
    event.preventDefault();
    event.returnValue = "";
  }
});
