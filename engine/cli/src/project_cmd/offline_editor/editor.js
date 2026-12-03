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

function refreshControls() {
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
    drafts.set(paragraph.paragraph_id, {text:draft.value, bytes:encoder.encode(draft.value).length});
  }
  refreshControls();
});
discard.addEventListener("click", () => {
  drafts.delete(current().paragraph_id);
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
