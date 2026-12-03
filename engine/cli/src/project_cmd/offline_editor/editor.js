"use strict";
const byId = (id) => document.getElementById(id);
const snapshot = JSON.parse(byId("snapshot").textContent);
const picker = byId("paragraph");
const draft = byId("draft");
const save = byId("download");
const discard = byId("discard");
const status = byId("status");
const drafts = new Map();
const normalizeNewlines = (text) => text.replace(/\r\n?/g, "\n");
const current = () => snapshot.paragraphs[picker.selectedIndex];
const limit = 256 * 1024;
const encoder = new TextEncoder();
const format = new Intl.NumberFormat("fa");
byId("book").textContent = snapshot.project_name;
byId("chapter").textContent = snapshot.title;
snapshot.paragraphs.forEach((entry, index) => {
  const option = document.createElement("option");
  option.textContent = `بند ${format.format(index + 1)}`;
  picker.append(option);
});

function refreshControls() {
  const dirty = drafts.has(current().paragraph_id);
  const bytes = encoder.encode(draft.value).length;
  save.disabled = !dirty || !draft.value.trim() || bytes > limit;
  discard.disabled = !dirty;
  status.textContent = bytes > limit
    ? "این بند از حد مجاز ۲۵۶ کیبی‌بایت طولانی‌تر است."
    : dirty ? "این ویرایش هنوز در پروژه ذخیره نشده است." : "";
}

function show() {
  const paragraph = current();
  byId("source").textContent = paragraph.source;
  draft.value = drafts.get(paragraph.paragraph_id) ?? paragraph.translated;
  refreshControls();
}

if (snapshot.paragraphs.length) {
  picker.disabled = false;
  draft.disabled = false;
  show();
} else {
  status.textContent = "این فصل بند قابل ویرایش ندارد.";
}

picker.addEventListener("change", show);
draft.addEventListener("input", () => {
  const paragraph = current();
  if (draft.value === normalizeNewlines(paragraph.translated)) {
    drafts.delete(paragraph.paragraph_id);
  } else {
    drafts.set(paragraph.paragraph_id, draft.value);
  }
  refreshControls();
});
discard.addEventListener("click", () => {
  drafts.delete(current().paragraph_id);
  show();
  draft.focus();
});

save.addEventListener("click", () => {
  const paragraph = current();
  const patch = {
    version: snapshot.version,
    project_id: snapshot.project_id,
    chapter_index: snapshot.chapter_index,
    paragraph_id: paragraph.paragraph_id,
    basis: paragraph.basis,
    new_text: draft.value,
  };
  const url = URL.createObjectURL(new Blob([JSON.stringify(patch)], {
    type: "application/json",
  }));
  const link = document.createElement("a");
  link.href = url;
  link.download = `book-edit-c${snapshot.chapter_index + 1}-p${picker.selectedIndex + 1}.json`;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
  status.textContent = "فایل ویرایش درخواست شد. برای ذخیره در پروژه، آن را با editor-apply اعمال کن.";
});

window.addEventListener("beforeunload", (event) => {
  if (drafts.size) {
    event.preventDefault();
    event.returnValue = "";
  }
});
