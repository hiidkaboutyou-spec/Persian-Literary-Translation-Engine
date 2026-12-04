"use strict";
const byId = id => document.getElementById(id);
const chapterPicker = byId("chapter-picker");
const chapterNotice = text => { byId("chapter-status").textContent = text; };
const picker = byId("paragraph"), input = byId("draft"), save = byId("save");
const discard = byId("discard"), status = byId("status");
const titleInput = byId("title-draft"), titleSave = byId("save-title");
const titleDiscard = byId("discard-title"), titleStatus = byId("title-status");
const closeSession = byId("close-session"), sessionStatus = byId("session-status");
const key = location.hash.slice(1);
if (/^[a-f0-9]{64}$/.test(key)) history.replaceState(null, "", "/");
const drafts = new Map(), encoder = new TextEncoder();
const format = new Intl.NumberFormat("fa");
const maximum = 2 * 1024 * 1024;
let chapter, titleDraft, busy = false, frozen = false, titleFrozen = false, retired = false;
const current = () => chapter?.paragraphs[picker.selectedIndex];
const normalized = text => text.replace(/\r\n?/g, "\n");
const notice = text => { status.textContent = text; };
const titleNotice = text => { titleStatus.textContent = text; };
const canSwitch = () => chapter?.session_chapters.length > 1
  && !drafts.size && !titleDraft && !busy && !retired && !frozen && !titleFrozen;

async function call(route, payload) {
  const response = await fetch(route, {
    method: "POST", cache: "no-store", credentials: "omit", redirect: "error",
    headers: {"Content-Type": "application/json", "X-Editor-Capability": key},
    body: payload,
  });
  if (!response.ok) throw new Error(String(response.status));
  return response.json();
}

function controls() {
  chapterPicker.disabled = !canSwitch();
  picker.disabled = !current() || busy;
  input.disabled = !current() || busy;
  discard.disabled = !current() || !drafts.has(current().paragraph_id) || busy;
  save.disabled = !drafts.size || busy || frozen || retired;
  titleInput.disabled = !chapter || busy;
  titleSave.disabled = !titleDraft || busy || titleFrozen || retired;
  titleDiscard.disabled = !titleDraft || busy;
  closeSession.disabled = !chapter || busy || retired || Boolean(drafts.size || titleDraft);
}

function show() {
  const row = current();
  byId("source").textContent = row?.source ?? "";
  input.value = row ? (drafts.get(row.paragraph_id)?.text ?? row.translated) : "";
  controls();
}

function install(next) {
  const previous = chapter?.chapter_index === next.chapter_index ? current()?.paragraph_id : undefined;
  chapter = next;
  byId("chapter-selection").hidden = chapter.session_chapters.length <= 1;
  chapterPicker.replaceChildren();
  chapter.session_chapters.forEach(index => {
    const option = document.createElement("option");
    option.value = String(index);
    option.textContent = `فصل ${format.format(index + 1)}`;
    chapterPicker.append(option);
  });
  chapterPicker.value = String(chapter.chapter_index);
  byId("chapter").textContent = chapter.title;
  titleInput.value = titleDraft?.text ?? chapter.title;
  picker.replaceChildren();
  chapter.paragraphs.forEach((row, i) => {
    const option = document.createElement("option");
    option.textContent = `بند ${format.format(i + 1)}`;
    picker.append(option);
    if (row.paragraph_id === previous) picker.selectedIndex = i;
  });
  show();
}

function readChapter(chapter_index) {
  return call("/chapter", JSON.stringify({chapter_index}));
}

chapterPicker.addEventListener("change", async () => {
  const index = Number(chapterPicker.value);
  if (!canSwitch() || !chapter.session_chapters.includes(index) || index === chapter.chapter_index) {
    if (chapter) chapterPicker.value = String(chapter.chapter_index);
    return;
  }
  busy = true;
  controls();
  try {
    const next = await readChapter(index);
    if (next.chapter_index !== index || next.project_id !== chapter.project_id) throw new Error("chapter");
    install(next);
    notice(current() ? "فصل برای ویرایش آماده است." : "این فصل بند قابل ویرایش ندارد.");
    titleNotice("");
    chapterNotice("");
  } catch {
    chapterPicker.value = String(chapter.chapter_index);
    chapterNotice("فصل انتخابی باز نشد. فصل قبلی هنوز باز است.");
  } finally {
    busy = false;
    controls();
  }
});

picker.addEventListener("change", show);
input.addEventListener("input", () => {
  const row = current();
  if (!row) return;
  const draft = drafts.get(row.paragraph_id) ?? {basis: row.basis, original: normalized(row.translated)};
  if (input.value === draft.original) drafts.delete(row.paragraph_id);
  else drafts.set(row.paragraph_id, {...draft, text: input.value});
  controls();
});
discard.addEventListener("click", () => {
  drafts.delete(current().paragraph_id);
  show();
  input.focus();
});
titleInput.addEventListener("input", () => {
  if (!chapter) return;
  const draft = titleDraft ?? {basis: chapter.title_basis, original: chapter.title};
  titleDraft = titleInput.value === draft.original ? undefined : {...draft, text: titleInput.value};
  controls();
});
titleDiscard.addEventListener("click", () => {
  titleDraft = undefined;
  titleInput.value = chapter.title;
  controls();
  titleInput.focus();
});
window.addEventListener("beforeunload", event => {
  if (drafts.size || titleDraft || busy) {
    event.preventDefault();
    event.returnValue = "";
  }
});

save.addEventListener("click", async () => {
  if (busy || retired || frozen || !drafts.size) return;
  // A refresh after the other edit type must never silently rebase a draft
  // on a changed server paragraph. Keep the basis observed when typing began.
  const edits = Array.from(drafts, ([paragraph_id, draft]) => ({
    paragraph_id, basis: draft.basis, new_text: draft.text,
  }));
  const payload = JSON.stringify({version: 2, project_id: chapter.project_id, chapter_index: chapter.chapter_index, edits});
  if (edits.length > 64 || encoder.encode(payload).length > maximum || edits.some(row => (
    !row.new_text.trim() || encoder.encode(row.new_text).length > 256 * 1024))) {
    notice("ویرایش خالی یا بیش از حد بزرگ است. بندهای کمتری را در هر نوبت ذخیره کن.");
    return;
  }
  busy = true;
  controls();
  notice("دارم تغییرها را در پروژه ذخیره می‌کنم…");
  let committed = false;
  try {
    const receipt = await call("/save", payload);
    if (receipt.saved_paragraphs !== edits.length) throw new Error("receipt");
    committed = true;
    drafts.clear();
    install(await readChapter(chapter.chapter_index));
    notice(receipt.plain_text_refreshed ? "در پروژه ذخیره شد." : "در پروژه ذخیره شد، اما کپی متنی تازه نشد.");
  } catch (error) {
    frozen = true;
    notice(committed
      ? "در پروژه ذخیره شد، اما بارگذاری دوباره نشد. فصل را دوباره از پیوند محلی باز کن."
      : String(error.message) === "409"
        ? "ذخیره نشد. متن ویرایش‌شده هنوز اینجاست. پیش از تلاش دوباره، نسخهٔ فعلی فصل را بررسی کن."
        : "نتیجهٔ ذخیره معلوم نیست. متن ویرایش‌شده هنوز اینجاست؛ پیش از تلاش دوباره پروژه را بررسی کن.");
  } finally {
    busy = false;
    controls();
    if (!input.disabled) input.focus();
  }
});

titleSave.addEventListener("click", async () => {
  if (busy || retired || titleFrozen || !titleDraft) return;
  if (!titleDraft.text.trim() || encoder.encode(titleDraft.text).length > 2048) {
    titleNotice("یک عنوانِ تک‌خطی و کوتاه‌تر وارد کن.");
    return;
  }
  const payload = JSON.stringify({
    ...titleDraft.basis,
    project_id: chapter.project_id,
    chapter_index: chapter.chapter_index,
    expected_title: titleDraft.original,
    new_title: titleDraft.text,
  });
  const expected = titleDraft.basis.expected_revision_count + 1;
  busy = true;
  controls();
  titleNotice("دارم عنوان را در پروژه ذخیره می‌کنم…");
  let committed = false;
  try {
    const receipt = await call("/save-title", payload);
    if (receipt.title_revision_count !== expected) throw new Error("receipt");
    committed = true;
    titleDraft = undefined;
    install(await readChapter(chapter.chapter_index));
    titleNotice("عنوان در پروژه ذخیره شد.");
  } catch (error) {
    if (String(error.message) === "400" && !committed) {
      titleNotice("عنوان ذخیره نشد. یک سطر بنویس و نشان‌های ساختاری متن را نگه دار.");
    } else {
      titleFrozen = true;
      titleNotice(committed
        ? "عنوان ذخیره شد، اما دوباره بارگذاری نشد. فصل را از پیوند محلی باز کن."
        : String(error.message) === "409"
          ? "عنوان ذخیره نشد. پیش‌نویس اینجاست؛ نسخهٔ فعلی فصل را بررسی کن."
          : "نتیجهٔ ذخیرهٔ عنوان معلوم نیست. پیش‌نویس اینجاست؛ پروژه را بررسی کن.");
    }
  } finally {
    busy = false;
    controls();
    if (!titleInput.disabled) titleInput.focus();
  }
});

closeSession.addEventListener("click", async () => {
  if (busy || retired || drafts.size || titleDraft) return;
  busy = true;
  controls();
  try {
    const result = await call("/close", "{}");
    if (result.closed !== true) throw new Error("receipt");
    retired = true;
    chapter = undefined;
    byId("chapter-selection").hidden = true;
    chapterPicker.replaceChildren();
    chapterNotice("");
    picker.replaceChildren();
    byId("chapter").textContent = "";
    titleInput.value = "";
    show();
    notice("");
    titleNotice("");
    sessionStatus.textContent = "نشست بسته شد.";
  } catch {
    sessionStatus.textContent = "بسته‌شدن تأیید نشد. برای پایان، برنامهٔ محلی را ببند.";
  } finally {
    busy = false;
    controls();
  }
});

(async () => {
  if (!/^[a-f0-9]{64}$/.test(key)) {
    notice("پیوند خصوصی را از برنامهٔ محلی باز کن.");
    return;
  }
  try {
    install(await call("/chapter", "{}"));
    notice(current() ? "فصل برای ویرایش آماده است." : "این فصل بند قابل ویرایش ندارد.");
  } catch {
    notice("فصل باز نشد. برنامه و پیوند محلی را بررسی کن.");
  }
})();
