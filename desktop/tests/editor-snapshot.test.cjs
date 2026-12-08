"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function harness(invoke) {
  function node() {
    return {
      children: [], events: {}, isConnected: true, value: "", disabled: false,
      append(...children) { this.children.push(...children); },
      replaceChildren(...children) { this.children = children; },
      addEventListener(event, callback) { this.events[event] = callback; },
      focus() { this.focused = true; },
      scrollIntoView() { this.scrolls = (this.scrolls || 0) + 1; },
      setAttribute(key, value) { this[key] = value; },
    };
  }
  const nodes = new Map();
  const context = vm.createContext({
    document: {
      querySelectorAll: () => [],
      createElement: node,
      getElementById(id) {
        if (!nodes.has(id)) nodes.set(id, node());
        return nodes.get(id);
      },
    },
    window: { __TAURI__: { core: { invoke } }, clearTimeout() {}, setTimeout() {} },
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname, "../ui/app.js"), "utf8"), context);
  vm.runInContext('state.projectRoot = "/project/a"; renderChapter({ generation:"rendered-generation", chapter_index: 3, title: "Test", style_profile: "literary", paragraphs: [{paragraph_id: "stable-id", source: "Original", translated: "بازبینی", revisions: [{revision_id: "older-fix", previous: "نسخهٔ پیشین می‌رسد", new: "بازبینی"}]}] }, null, "/project/a");', context);
  vm.runInContext("$('editor-chapter-index').value = '9'", context);
  const [, input, save, restore] = nodes.get("paragraph-editor").children[0].children;
  return { context, nodes, input, save, restore };
}

test("a save is bound to the rendered chapter and the submitted text", async () => {
  const calls = [];
  let resolveSave;
  const { input, save } = harness((name, args) => {
    calls.push({ name, ...args });
    if (calls.length > 1) return Promise.resolve();
    return new Promise((resolve) => { resolveSave = resolve; });
  });
  input.value = "ویرایش اول";
  const pending = save.events.click();
  const disabledWhileSaving = save.disabled;
  input.value = "ویرایش دوم";
  resolveSave();
  await pending;
  assert.equal(calls[0].input.chapterIndex, 3);
  assert.equal(calls[0].generation, "rendered-generation");
  assert.equal(calls[0].projectRoot, "/project/a");
  assert.equal(calls[0].input.paragraphId, "stable-id");
  assert.equal(calls[0].input.expectedText, "بازبینی");
  assert.equal(calls[0].input.expectedRevisionCount, 1);
  assert.equal(calls[0].input.newText, "ویرایش اول");
  assert.equal(disabledWhileSaving, true);
  await save.events.click();
  assert.equal(calls[1].input.expectedText, "ویرایش اول");
  assert.equal(calls[1].input.expectedRevisionCount, 2);
  assert.equal(calls[1].input.newText, "ویرایش دوم");
});

test("rows from a previous project cannot submit edits into the active project", async () => {
  const calls = [];
  const { context, input, save } = harness((name, args) => { calls.push({ name, args }); });
  input.value = "متن تازه";
  vm.runInContext('state.projectRoot = "/project/b"', context);
  await save.events.click();
  assert.deepEqual(calls, []);
});

test("a stale edit remains in the textarea without an automatic retry", async () => {
  let calls = 0;
  const { nodes, input, save } = harness(async () => {
    calls++;
    throw { code: "edit_conflict", message: "Reload the paragraph before saving." };
  });
  input.value = "پیش‌نویس من";
  await save.events.click();
  assert.equal(input.value, "پیش‌نویس من");
  assert.equal(save.disabled, true);
  assert.equal(save.textContent, "Reload chapter to save");
  assert.match(nodes.get("notice").textContent, /Reload/);
  await save.events.click();
  assert.equal(calls, 1);
});


function batchHarness(invoke) {
  const ui = harness(invoke);
  vm.runInContext(
    'state.snapshot = {project_id:"project-a"}; renderChapter({generation:"batch-generation",chapter_index:3, chapter_id:"chapter-a", source_fingerprint:"source-a", context_fingerprint:"context-a", translation_plan_fingerprint:"plan-a", title:"Test", style_profile:"literary", paragraphs:[{paragraph_id:"first",source:"One",translated:"اول",revisions:[]},{paragraph_id:"second",source:"Two",translated:"دوم",revisions:[{}]}]}, null, "/project/a");',
    ui.context,
  );
  const rows = ui.nodes.get("paragraph-editor").children.map(block => block.children.slice(1));
  return {...ui, rows, batch: ui.nodes.get("save-chapter-revisions") };
}

test("chapter title is isolated from English metadata without rewriting the saved text", () => {
  const { context, nodes } = harness(() => assert.fail("rendering must not invoke IPC"));
  const value = "«نامهٔ آخر (Room 7)»";
  vm.runInContext(`recordSavedTitle(state.chapterEditor, ${JSON.stringify(value)}, 1)`, context);
  const [title, metadata] = nodes.get("chapter-meta").children[0].children;
  assert.equal(title.textContent, value);
  assert.equal(title.dir, "auto");
  assert.equal(title.translate, "no");
  assert.equal(metadata, " · 1 paragraph · style literary");
});

test("chapter editing gives each translation a numbered accessible name and preserves text direction", () => {
  const { context, nodes, rows } = batchHarness(() => assert.fail("rendering must not invoke IPC"));
  assert.deepEqual(rows.map(([input]) => input["aria-label"]), ["Translation, paragraph 1", "Translation, paragraph 2"]);
  vm.runInContext(`
    state.snapshot.target_language = "en";
    state.snapshot.translation = { target_language: "fa-IR" };
    renderChapter(state.chapterEditor.chapter, null, "/project/a");
  `, context);
  const blocks = nodes.get("paragraph-editor").children;
  assert.deepEqual(blocks.map(block => block.children[1]["aria-label"]), [
    "Persian translation, paragraph 1", "Persian translation, paragraph 2",
  ]);
  assert.deepEqual(blocks.map(block => [block.children[0].dir, block.children[1].dir, block.children[1].lang]), [
    ["auto", "rtl", "fa"], ["auto", "rtl", "fa"],
  ]);
  assert.deepEqual(blocks.map(block => block.children[1].value), ["اول", "دوم"]);
});

test("chapter save submits captured changed rows once and preserves newer typing", async () => {
  const calls = [];
  let resolveSave;
  const { rows, batch, nodes } = batchHarness((name, args) => {
    calls.push({name, args: JSON.parse(JSON.stringify(args))});
    if (calls.length > 1) return Promise.resolve();
    return new Promise(resolve => { resolveSave = resolve; });
  });
  rows[0][0].value = "یک تازه";
  rows[1][0].value = "دو تازه";
  const pending = batch.events.click();
  assert.equal(batch.disabled, true);
  assert.equal(rows[0][1].disabled, true);
  rows[0][0].value = "یک تازه‌تر";
  await batch.events.click();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].name, "apply_chapter_revisions");
  assert.equal(calls[0].args.projectRoot, "/project/a");
  assert.equal(calls[0].args.generation, "batch-generation");
  assert.equal(calls[0].args.input.project_id, "project-a");
  assert.equal(calls[0].args.input.chapter_index, 3);
  assert.deepEqual(calls[0].args.input.edits, [
    {paragraph_id:"first", expected_text:"اول", expected_revision_count:0, new_text:"یک تازه"},
    {paragraph_id:"second", expected_text:"دوم", expected_revision_count:1, new_text:"دو تازه"},
  ]);
  resolveSave({saved_paragraphs:2, plain_text_refreshed:false});
  await pending;
  assert.equal(rows[0][0].value, "یک تازه‌تر");
  assert.match(nodes.get("notice").textContent, /text copy could not refresh/i);
  await rows[0][1].events.click();
  assert.equal(calls[1].args.input.expectedText, "یک تازه");
  assert.equal(calls[1].args.input.expectedRevisionCount, 1);
});

test("stale chapter save keeps every draft and requires a fresh chapter load", async () => {
  let calls = 0;
  const { rows, batch } = batchHarness(async () => {
    calls++;
    throw {code:"edit_conflict", message:"Reload the chapter before saving."};
  });
  rows[0][0].value = "متن اول";
  rows[1][0].value = "متن دوم";
  await batch.events.click();
  assert.deepEqual(rows.map(([input]) => input.value), ["متن اول", "متن دوم"]);
  assert.equal(batch.disabled, true);
  await batch.events.click();
  assert.equal(calls, 1);
});

test("finished chapter write cannot replace another project's editor or notice", async () => {
  let complete;
  const { rows, batch, context, nodes } = batchHarness(() => new Promise(resolve => {
    complete = resolve;
  }));
  rows[0][0].value = "یک متن تازه";
  const pending = batch.events.click();
  vm.runInContext('state.projectRoot = "/project/b"; clearChapterEditor(); showNotice("Project B");', context);
  complete({saved_paragraphs:1, plain_text_refreshed:true});
  await pending;
  assert.equal(nodes.get("notice").textContent, "Project B");
  assert.equal(batch.disabled, true);
});

function draftModal(ui) {
  const dialog = vm.runInContext('$("discard-editor-drafts")', ui.context);
  let prompts = 0;
  dialog.showModal = () => { prompts++; };
  return {
    respond(value) {
      dialog.returnValue = value;
      dialog.events.close?.();
    },
    count: () => prompts,
  };
}

test("keeping drafts stops a chapter reload, including repeated clicks", async () => {
  const calls = [];
  const ui = batchHarness((name, args) => { calls.push({name, args}); });
  const modal = draftModal(ui);
  ui.rows[0][0].value = "متنِ ذخیره‌نشده";
  const request = ui.nodes.get("load-chapter").events.click();
  assert.equal(modal.count(), 1);
  assert.equal(ui.rows[0][0].readOnly, true);
  await ui.nodes.get("load-chapter").events.click();
  assert.equal(modal.count(), 1);
  modal.respond("keep");
  await request;
  assert.deepEqual(calls, []);
  assert.equal(ui.rows[0][0].value, "متنِ ذخیره‌نشده");
  assert.equal(ui.rows[0][0].readOnly, false);
});

test("discard authorizes only the promised reload and retains text if it fails", async () => {
  const calls = [];
  const ui = batchHarness(async (name, args) => { calls.push({name,args}); throw new Error("Cannot load this chapter"); });
  const modal = draftModal(ui);
  ui.rows[0][0].value = "پیش‌نویسِ من";
  const request = ui.nodes.get("load-chapter").events.click();
  assert.equal(calls.length, 0);
  modal.respond("discard");
  await request;
  assert.deepEqual(calls.map(x=>x.name), ["get_translated_chapter"]);
  assert.equal(ui.rows[0][0].value, "پیش‌نویسِ من");
  assert.equal(ui.rows[0][0].readOnly, false);
  assert.match(ui.nodes.get("notice").textContent, /Cannot load/);
});

test("unsaved drafts block changing the project source until discard", async () => {
  const calls = [];
  const ui = batchHarness((name, args) => { calls.push({name,args}); });
  const modal = draftModal(ui);
  vm.runInContext('state.sourcePath = "/synthetic/replacement.md";',ui.context);
  ui.rows[1][0].value = "نشانهٔ جدید";
  const request = ui.nodes.get("import-source").events.click();
  assert.equal(modal.count(), 1);
  assert.equal(calls.length, 0);
  modal.respond("");
  await request;
  assert.deepEqual(calls, []);
  assert.equal(ui.rows[1][0].value, "نشانهٔ جدید");
});

test("chapter title is saved with its own revision baseline and newer text stays typed", async () => {
  const calls = [];
  let finish;
  const ui = batchHarness((name, args) => {
    calls.push({name, args: JSON.parse(JSON.stringify(args))});
    if (calls.length > 1) return Promise.resolve(2);
    return new Promise(resolve => {finish = resolve;});
  });
  const title = ui.nodes.get("editor-chapter-title");
  const save = ui.nodes.get("save-chapter-title");
  title.value = "فصل نخست فارسی";
  const pending = save.events.click();
  assert.equal(ui.batch.disabled, true);
  title.value = "نامِ تازه‌تر";
  finish(1);
  await pending;
  assert.equal(calls[0].name,"apply_chapter_title_revision");
  assert.equal(calls[0].args.generation,"batch-generation");
  assert.equal(calls[0].args.input.expected_title,"Test");
  assert.equal(calls[0].args.input.expected_revision_count,0);
  assert.equal(calls[0].args.input.new_title,"فصل نخست فارسی");
  assert.equal(title.value,"نامِ تازه‌تر");
  await save.events.click();
  assert.equal(calls[1].args.input.expected_title,"فصل نخست فارسی");
  assert.equal(calls[1].args.input.expected_revision_count,1);
});

test("unsaved title alone blocks chapter navigation until confirmed", async () => {
  const calls = [];
  const ui = batchHarness((name,args) => {calls.push({name,args});});
  const modal = draftModal(ui);
  const title = ui.nodes.get("editor-chapter-title");
  title.value = "عنوانِ ذخیره‌نشده";
  const pending = ui.nodes.get("load-chapter").events.click();
  assert.equal(modal.count(),1);
  modal.respond("keep");
  await pending;
  assert.equal(title.value,"عنوانِ ذخیره‌نشده");
  assert.deepEqual(calls,[]);
});

test("loading the previous text changes only the draft until a checked save", async () => {
  const calls = [];
  const {input, save, restore, nodes} = harness(async (name, args) => { calls.push({name, args}); });
  assert.equal(restore.hidden, false);
  assert.equal(restore.disabled, false);
  restore.events.click();
  assert.equal(input.value, "نسخهٔ پیشین می‌رسد");
  assert.equal(input.focused, true);
  assert.match(nodes.get("notice").textContent, /nothing was saved/i);
  assert.equal(restore.disabled, true);
  assert.deepEqual(calls, []);

  await save.events.click();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].name, "apply_manual_edit");
  assert.equal(calls[0].args.input.expectedText, "بازبینی");
  assert.equal(calls[0].args.input.expectedRevisionCount, 1);
  assert.equal(calls[0].args.input.newText, "نسخهٔ پیشین می‌رسد");
  assert.equal(restore.disabled, false);
  restore.events.click();
  assert.equal(input.value, "بازبینی");
  assert.equal(calls.length, 1);
});

test("restoring cannot overwrite a draft or act from a different project", () => {
  const {context, input, restore} = harness(() => assert.fail("draft loading must not invoke IPC"));
  input.value = "ویرایشِ باز من";
  input.events.input();
  assert.equal(restore.disabled, true);
  restore.events.click();
  assert.equal(input.value, "ویرایشِ باز من");
  input.value = "بازبینی";
  input.events.input();
  assert.equal(restore.disabled, false);
  vm.runInContext('state.projectRoot = "/project/b"', context);
  restore.events.click();
  assert.equal(input.value, "بازبینی");
});

test("the first batch save makes its prior text available without overwriting newer typing", async () => {
  let complete;
  const {rows, batch} = batchHarness(() => new Promise(resolve => { complete = resolve; }));
  const [input, , restore] = rows[0];
  assert.equal(restore.hidden, true);
  input.value = "ذخیرهٔ اول";
  const pending = batch.events.click();
  assert.equal(restore.disabled, true);
  input.value = "پیش‌نویس دوم";
  complete({saved_paragraphs:1, plain_text_refreshed:true});
  await pending;
  assert.equal(restore.hidden, false);
  assert.equal(restore.disabled, true);
  restore.events.click();
  assert.equal(input.value, "پیش‌نویس دوم");
  input.value = "ذخیرهٔ اول";
  input.events.input();
  assert.equal(restore.disabled, false);
  restore.events.click();
  assert.equal(input.value, "اول");
});

test("a stale write leaves the loaded previous-version draft untouched", async () => {
  const {input, save, restore} = harness(async () => {
    throw {code:"edit_conflict", message:"Reload before saving."};
  });
  restore.events.click();
  await save.events.click();
  assert.equal(input.value, "نسخهٔ پیشین می‌رسد");
  assert.equal(restore.disabled, true);
  restore.events.click();
  assert.equal(input.value, "نسخهٔ پیشین می‌رسد");
});

test("history that does not match the saved text cannot offer a restore", () => {
  const {context, nodes} = harness(() => assert.fail("rendering history must not invoke IPC"));
  vm.runInContext(
    'renderChapter({chapter_index:3,title:"Test",style_profile:"literary",paragraphs:[{paragraph_id:"stable-id",source:"Original",translated:"کنونی",revisions:[{previous:"قبلی",new:"متن ناهماهنگ"}]}]},null,"/project/a");',
    context,
  );
  const [, input, , restore] = nodes.get("paragraph-editor").children[0].children;
  assert.equal(restore.hidden, true);
  assert.equal(restore.disabled, true);
  restore.events.click();
  assert.equal(input.value, "کنونی");
});

test("Save all commits the title and prose together, and preserves newer typing", async () => {
  const calls = [];
  let resolveSave;
  const { rows, batch, nodes } = batchHarness((name, args) => {
    calls.push({ name, args: JSON.parse(JSON.stringify(args)) });
    return new Promise(resolve => { resolveSave = resolve; });
  });
  const title = nodes.get("editor-chapter-title");
  title.value = "فصل نخست";
  rows[0][0].value = "شیرین می‌رود";
  const pending = batch.events.click();
  assert.equal(batch.disabled, true);
  assert.equal(nodes.get("save-chapter-title").disabled, true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].name, "apply_chapter_save");
  assert.equal(calls[0].args.generation, "batch-generation");
  const { prose, title: titleRequest } = calls[0].args.input;
  assert.equal(prose.project_id, "project-a");
  assert.equal(prose.chapter_index, 3);
  assert.equal(titleRequest.translation_plan_fingerprint, prose.translation_plan_fingerprint);
  assert.equal(titleRequest.expected_title, "Test");
  assert.equal(titleRequest.expected_revision_count, 0);
  assert.equal(titleRequest.new_title, "فصل نخست");
  assert.equal(prose.edits[0].new_text, "شیرین می‌رود");
  title.value = "فصل نخستِ تازه‌تر";
  rows[0][0].value = "شیرین بازمی‌گردد";
  await batch.events.click();
  assert.equal(calls.length, 1);
  resolveSave({ title_revision_count: 1, saved_paragraphs: 1, plain_text_refreshed: true });
  await pending;
  assert.equal(title.value, "فصل نخستِ تازه‌تر");
  assert.equal(rows[0][0].value, "شیرین بازمی‌گردد");
  assert.match(nodes.get("notice").textContent, /title and 1 paragraph saved together/i);
  const retry = batch.events.click();
  assert.equal(calls[1].args.input.title.expected_title, "فصل نخست");
  assert.equal(calls[1].args.input.title.expected_revision_count, 1);
  assert.equal(calls[1].args.input.prose.edits[0].expected_text, "شیرین می‌رود");
  assert.equal(calls[1].args.input.prose.edits[0].expected_revision_count, 1);
  resolveSave({ title_revision_count: 2, saved_paragraphs: 1, plain_text_refreshed: true });
  await retry;
});

test("a stale mixed save leaves both drafts and never falls back to two writes", async () => {
  const calls = [];
  const { rows, batch, nodes } = batchHarness((name) => {
    calls.push(name);
    throw { code: "edit_conflict", message: "Reload the chapter before saving." };
  });
  nodes.get("editor-chapter-title").value = "فصل نخست";
  rows[1][0].value = "پیش‌نویس دوم";
  await batch.events.click();
  assert.deepEqual(calls, ["apply_chapter_save"]);
  assert.equal(nodes.get("editor-chapter-title").value, "فصل نخست");
  assert.equal(rows[1][0].value, "پیش‌نویس دوم");
  assert.equal(batch.disabled, true);
  assert.equal(nodes.get("save-chapter-title").disabled, true);
  await batch.events.click();
  assert.equal(calls.length, 1);
});

test("the selected split is a checked structural draft, not an implicit blank-line conversion", async () => {
  const calls = [];
  let resolveSave;
  const {context, nodes} = harness(async (name, args) => {
    calls.push({name, args: JSON.parse(JSON.stringify(args))});
    return new Promise(resolve => { resolveSave = resolve; });
  });
  const render = (format, split, protectedIds = []) => vm.runInContext(
    `state.snapshot = {project_id:"project-a",source:{format:${JSON.stringify(format)}}};
    renderChapter({generation:"split-generation",chapter_index:3,chapter_id:"chapter-a",source_fingerprint:"source-a",
    context_fingerprint:"context-a",translation_plan_fingerprint:"plan-a",title:"Test",
    protected_word_note_paragraph_ids:${JSON.stringify(protectedIds)},
    paragraphs:[{paragraph_id:"stable-id",source:"One",translated:"اول\\n\\nدوم",publication_split:${split},revisions:[]}]},null,"/project/a");`,context);
  render("epub", false);
  assert.equal(nodes.get("paragraph-editor").children[0].children.length, 4);
  render("docx", false, ["stable-id"]);
  assert.equal(nodes.get("paragraph-editor").children[0].children.length, 4);
  render("md", false);
  let [, input, save, , label] = nodes.get("paragraph-editor").children[0].children;
  const [toggle] = label.children;
  assert.equal(toggle.checked, false);
  toggle.checked = true;
  const saving = save.events.click();
  assert.equal(toggle.disabled, true);
  assert.equal(calls[0].name, "apply_chapter_revisions");
  assert.equal(calls[0].args.generation, "split-generation");
  const [draft] = calls[0].args.input.edits;
  assert.equal(draft.publication_split, true);
  assert.equal(draft.expected_text, draft.new_text);
  assert.equal(draft.paragraph_id, "stable-id");
  input.value = "ویرایش بعدی";
  resolveSave({plain_text_refreshed:true});
  await saving;
  assert.equal(input.value, "ویرایش بعدی");
  assert.equal(toggle.disabled, false);
  assert.equal(vm.runInContext("state.chapterEditor.rows[0].paragraph.publication_split",context), true);
  render("docx", true);
  [, , , , label] = nodes.get("paragraph-editor").children[0].children;
  assert.equal(label.children[0].checked, true);
});

test("restoring a layout-only revision loads the prior split as an unsaved draft", async () => {
  const calls = [];
  const {context, nodes} = harness(async (name, args) => {
    calls.push({name, args: JSON.parse(JSON.stringify(args))});
    return {plain_text_refreshed:true};
  });
  const prose = "گفت: اول.\n\nبعد به ویراستار نوشت.";
  const chapter = {chapter_index:3,chapter_id:"chapter-a",source_fingerprint:"source-a",
    context_fingerprint:"context-a",translation_plan_fingerprint:"plan-a",title:"Test",
    paragraphs:[{paragraph_id:"stable-id",source:"One",translated:prose,publication_split:true,
      revisions:[{previous:prose,new:prose,publication_split_change:{previous:false,new:true}}]}]};
  vm.runInContext(
    `state.snapshot = {project_id:"project-a",source:{format:"docx"}};
    renderChapter(${JSON.stringify(chapter)},null,"/project/a");`,context);
  const [, input, save, restore, label] = nodes.get("paragraph-editor").children[0].children;
  const [toggle] = label.children;
  assert.equal(restore.hidden, false);
  assert.equal(restore.disabled, false);
  input.value = "پیش‌نویس بازبینی";
  input.events.input();
  assert.equal(restore.disabled, true);
  restore.events.click();
  assert.equal(input.value, "پیش‌نویس بازبینی");
  assert.equal(toggle.checked, true);
  input.value = prose;
  input.events.input();
  restore.events.click();
  assert.equal(calls.length, 0);
  assert.equal(input.value, prose);
  assert.equal(toggle.checked, false);
  await save.events.click();
  assert.deepEqual(calls.map(call => call.name), ["apply_chapter_revisions"]);
  assert.deepEqual(calls[0].args.input.edits, [{paragraph_id:"stable-id",expected_text:prose,
    expected_revision_count:1,new_text:prose,publication_split:false}]);
  assert.equal(restore.disabled, false);
  restore.events.click();
  assert.equal(calls.length, 1);
  assert.equal(toggle.checked, true);
});

test("restoring text and layout together does not inherit the latest joined layout", async () => {
  const calls = [];
  const {context, nodes} = harness(async (name, args) => {
    calls.push({name, args: JSON.parse(JSON.stringify(args))});
    return {plain_text_refreshed:true};
  });
  const split = "آغاز فصل.\n\nادامهٔ فصل.";
  const joined = "متن یکپارچهٔ تازه.";
  const chapter = {chapter_index:3,chapter_id:"chapter-a",source_fingerprint:"source-a",
    context_fingerprint:"context-a",translation_plan_fingerprint:"plan-a",title:"Test",
    paragraphs:[{paragraph_id:"stable-id",source:"One",translated:joined,
      revisions:[{previous:split,new:joined,publication_split_change:{previous:true,new:false}}]}]};
  vm.runInContext(
    `state.snapshot = {project_id:"project-a",source:{format:"md"}};
    renderChapter(${JSON.stringify(chapter)},null,"/project/a");`,context);
  const [, input, , restore, label] = nodes.get("paragraph-editor").children[0].children;
  restore.events.click();
  assert.equal(calls.length, 0);
  assert.equal(input.value, split);
  assert.equal(label.children[0].checked, true);
  await nodes.get("save-chapter-revisions").events.click();
  assert.deepEqual(calls.map(call => call.name), ["apply_chapter_revisions"]);
  assert.deepEqual(calls[0].args.input.edits, [{paragraph_id:"stable-id",expected_text:joined,
    expected_revision_count:1,new_text:split,publication_split:true}]);
});

test("restoring legacy text keeps unchanged split state and ignores noncurrent history", () => {
  const {context,nodes} = harness(async () => { throw new Error("restore must not write"); });
  const latest = "آغاز تازه.\n\nپایان.";
  const prior = "آغاز.\n\nپایان.";
  function render(newText, change, format = "txt") {
    const chapter = {chapter_index:3,title:"Test", paragraphs:[{paragraph_id:"stable-id",
      source:"One",translated:latest,publication_split:true,
      revisions:[{previous:prior,new:newText,...(change && {publication_split_change:change})}]}]};
    vm.runInContext(
      `state.snapshot = {project_id:"project-a",source:{format:${JSON.stringify(format)}}};
      renderChapter(${JSON.stringify(chapter)},null,"/project/a");`,context);
    return nodes.get("paragraph-editor").children[0].children;
  }
  let [, input, , restore, label] = render(latest);
  restore.events.click();
  assert.equal(input.value, prior);
  assert.equal(label.children[0].checked, true);
  [, input, , restore] = render("not the current text");
  assert.equal(restore.hidden, true);
  restore.events.click();
  assert.equal(input.value, latest);
  [, input, , restore] = render(latest, {previous:true,new:false});
  assert.equal(restore.hidden, true);
  restore.events.click();
  assert.equal(input.value, latest);
});

test("a successful paragraph save marks the previous output old without replacing the draft", async () => {
  const ui = harness(async () => {});
  vm.runInContext(`
    renderSnapshot({ status: "exported", next_action: "none", name: "Fixture",
      review: {total: 0, pending: 0}, canon: {characters: 0, glossary_entries: 0},
      export: {format: "docx", relative_path: "manuscript.docx", exists: true, stale: false} });
    $("export-result").textContent = "manuscript.docx";
  `, ui.context);
  ui.input.value = "ویرایش تازه";
  await ui.save.events.click();
  assert.equal(ui.input.value, "ویرایش تازه");
  assert.equal(ui.nodes.get("export-result").textContent, "");
  assert.equal(vm.runInContext("state.snapshot.next_action", ui.context), "export");
  assert.match(vm.runInContext("publicationSnapshotValue(state.snapshot.export)", ui.context),
    /manuscript.docx.*Previous copy.*regenerate/);
});

test("a rejected draft leaves a current export visible", async () => {
  const ui = harness(async () => { throw { code: "edit_conflict", message: "Reload first." }; });
  vm.runInContext(`
    state.snapshot = {status: "exported",
      export: {format: "docx", relative_path: "manuscript.docx", exists: true, stale: false}};
    $("export-result").textContent = "manuscript.docx";
  `, ui.context);
  ui.input.value = "پیش‌نویس";
  await ui.save.events.click();
  assert.equal(ui.input.value, "پیش‌نویس");
  assert.equal(ui.nodes.get("export-result").textContent, "manuscript.docx");
  assert.equal(vm.runInContext("state.snapshot.export.stale", ui.context), false);
});

test("chapter find follows exact Persian drafts, wraps, and makes no native call", () => {
  const { context, nodes, rows } = batchHarness(() => assert.fail("search must stay local"));
  const find = nodes.get("chapter-find-text");
  const next = nodes.get("chapter-find-next");
  const result = nodes.get("chapter-find-status");
  rows[0][0].value = "او می‌رود.";
  rows[1][0].value = "او هم می‌رود.";
  find.value = "می‌رود";
  find.events.input();
  assert.equal(result.textContent, "2 matching paragraphs");
  next.events.click();
  const blocks = nodes.get("paragraph-editor").children;
  assert.equal(blocks[0].scrolls, 1);
  assert.match(blocks[0].className, /chapter-find-match/);
  next.events.click();
  assert.equal(result.textContent, "Match 2 of 2 · paragraph 2");
  assert.doesNotMatch(blocks[0].className, /chapter-find-match/);
  assert.match(blocks[1].className, /chapter-find-match/);
  next.events.click();
  assert.equal(result.textContent, "Match 1 of 2 · paragraph 1");
  rows[0][0].value = "او می رود.";
  rows[0][0].events.input();
  assert.equal(result.textContent, "1 matching paragraph");
  assert.doesNotMatch(blocks[0].className, /chapter-find-match/);
  find.value = "Original";
  find.events.input();
  assert.equal(result.textContent, "No match in this chapter.");
  find.value = "One";
  find.events.input();
  assert.equal(result.textContent, "1 matching paragraph");
  next.events.click();
  assert.equal(rows[0][0].value, "او می رود.");
  vm.runInContext("clearChapterEditor()", context);
  assert.equal(find.value, "");
  assert.equal(find.disabled, true);
  assert.equal(next.disabled, true);
  assert.equal(result.textContent, "");
});

test("adjacent chapter navigation uses the displayed chapter, not an edited jump field", async () => {
  const calls = [];
  const ui = batchHarness(async (name, args) => {
    calls.push([name, {...args}]);
    return { generation:"next-generation", chapter_index: args.chapterIndex, title:"Next",
      style_profile:"literary", paragraphs:[{paragraph_id:"next-p",source:"Next",translated:"بعد",revisions:[]}] };
  });
  const button = ui.nodes.get("chapter-next");
  const input = ui.nodes.get("editor-chapter-index");
  vm.runInContext('state.snapshot.source = { chapters:5 }; refreshChapterNavigationControls()', ui.context);
  assert.equal(ui.nodes.get("chapter-position").textContent, "Chapter 4 of 5");
  input.value = "99";
  await button.events.click();
  assert.deepEqual(calls, [["get_translated_chapter", {projectRoot:"/project/a", chapterIndex:4}]]);
  assert.equal(input.value,"5");
  assert.equal(ui.nodes.get("chapter-position").textContent, "Chapter 5 of 5");
  assert.equal(button.disabled,true);
  await button.events.click();
  assert.equal(calls.length,1);
});

test("keyboard chapter navigation recovers lost focus without stealing another control's focus", async () => {
  let reply;
  const ui = batchHarness((name, args) => new Promise(resolve => {
    assert.equal(name, "get_translated_chapter");
    reply = () => resolve({
      generation: "next-generation", chapter_index: args.chapterIndex, title: "Next",
      style_profile: "literary", paragraphs: [],
    });
  }));
  const document = vm.runInContext("document", ui.context);
  document.body = {};
  const next = ui.nodes.get("chapter-next");
  const title = ui.nodes.get("editor-chapter-title");
  const jump = ui.nodes.get("editor-chapter-index");
  next.closest = selector => selector === '[data-view-panel="editor"].active' ? {} : null;
  next.focus = () => { document.activeElement = next; };
  title.focus = () => { document.activeElement = title; };
  vm.runInContext('state.snapshot.source = { chapters:8 }; refreshChapterNavigationControls()', ui.context);

  async function pressNext(during, expected) {
    document.activeElement = next;
    const pending = next.events.click();
    await Promise.resolve();
    assert.equal(next.disabled, true);
    assert.equal(ui.nodes.get("chapter-position").textContent, `Loading chapter ${Number(jump.value) + 1}…`);
    document.activeElement = during;
    reply();
    await pending;
    assert.equal(ui.nodes.get("chapter-position").textContent, `Chapter ${jump.value} of 8`);
    assert.equal(document.activeElement, expected);
  }

  await pressNext(document.body, next);
  await pressNext(jump, jump);
  await pressNext({ closest: selector => selector === "#discard-editor-drafts:not([open])" ? {} : null }, next);
  await pressNext(document.body, title);
  assert.equal(next.disabled, true);
});

test("approved jump captures the requested index and rejects a different response without losing drafts", async () => {
  const calls = [];
  const ui = batchHarness(async (name, args) => {
    calls.push([name, {...args}]);
    return {chapter_index:1, title:"Wrong result", paragraphs:[]};
  });
  const modal = draftModal(ui);
  ui.rows[0][0].value = "پیش‌نویسِ هنوز ذخیره‌نشده";
  const input = ui.nodes.get("editor-chapter-index");
  input.value = "3";
  const loading = ui.nodes.get("load-chapter").events.click();
  assert.equal(input.readOnly,true);
  input.value = "7";
  modal.respond("discard");
  await loading;
  assert.deepEqual(calls, [["get_translated_chapter", {projectRoot:"/project/a", chapterIndex:2}]]);
  assert.equal(input.readOnly,false);
  assert.equal(ui.rows[0][0].value,"پیش‌نویسِ هنوز ذخیره‌نشده");
  assert.match(ui.nodes.get("notice").textContent,/displayed chapter was kept/);
  assert.equal(ui.nodes.get("chapter-position").textContent, "Chapter 4");
});

test("draft review exposes only edited Unicode fields, including a layout-only edit, without saving", async () => {
  const calls = [];
  const { context, nodes } = batchHarness((name) => {
    calls.push(name);
    throw {code: "edit_conflict", message: "Reload before saving."};
  });
  vm.runInContext(`
    state.snapshot.source = {format:"txt"};
    const existing = state.chapterEditor.chapter;
    existing.paragraphs.push({paragraph_id:"third", source:"Private source", translated:"Unchanged", revisions:[]});
    renderChapter(existing, null, "/project/a");
  `, context);
  const review = nodes.get("view-chapter-drafts");
  assert.equal(review.disabled, true);
  const dialog = nodes.get("chapter-drafts");
  dialog.showModal = () => { dialog.open = true; };
  dialog.close = () => { dialog.open = false; dialog.events.close(); };
  const draftTitle = nodes.get("editor-chapter-title");
  const revised = "می‌رود ISBN 978-1\n\nاین هم ادامه";
  const first = nodes.get("paragraph-editor").children[0].children[1];
  const split = nodes.get("paragraph-editor").children[1].children[4].children[0];
  draftTitle.value = "فصلِ تازه";
  draftTitle.events.input();
  first.value = revised;
  first.events.input();
  split.checked = true;
  split.events.change();
  await nodes.get("save-chapter-revisions").events.click();
  assert.equal(nodes.get("save-chapter-revisions").disabled, true);
  assert.equal(review.disabled, false);
  review.events.click();
  assert.equal(dialog.open, true);
  assert.equal(nodes.get("chapter-drafts-title").textContent, "Unsaved edits in Chapter 4");
  let items = nodes.get("chapter-draft-items").children;
  assert.deepEqual(items.map(item => item.children[0].children[0].textContent),
    ["Chapter title", "Paragraph 1 · output split off", "Paragraph 2 · output split on"]);
  const fields = items.map(item => item.children[0].children[1]);
  assert.deepEqual(fields.map(field => field.value), ["فصلِ تازه", revised, "دوم"]);
  assert.ok(fields.every(field => field.readOnly && field.dir === "auto"));
  fields[1].select = () => { fields[1].selected = true; };
  items[1].children[1].events.click();
  assert.ok(fields[1].selected && fields[1].focused);
  assert.deepEqual(calls, ["apply_chapter_save"]);
  dialog.close();
  assert.deepEqual(nodes.get("chapter-draft-items").children, []);
  assert.equal(first.value, revised);
  review.events.click();
  vm.runInContext("clearChapterEditor()", context);
  assert.equal(dialog.open, false);
  assert.deepEqual(nodes.get("chapter-draft-items").children, []);
  assert.equal(review.disabled, true);
});

function draftRefreshHarness(invoke) {
  const ui = batchHarness(invoke);
  vm.runInContext(`
    state.snapshot.source = {format:"txt"};
    const basis = state.chapterEditor.chapter;
    basis.paragraphs[0].translated = "اول\\n\\nپایان";
    renderChapter(basis, null, "/project/a");
  `, ui.context);
  const {nodes, context} = ui;
  const dialog = nodes.get("chapter-drafts");
  dialog.showModal = () => { dialog.open = true; };
  dialog.close = () => { dialog.open = false; dialog.events.close(); };
  const editor = () => vm.runInContext("state.chapterEditor", context);
  const reopen = () => nodes.get("view-chapter-drafts").events.click();
  const refresh = nodes.get("refresh-keep-chapter-drafts");
  const status = nodes.get("chapter-drafts-refresh-status");
  const latest = () => JSON.parse(JSON.stringify(editor().chapter));
  return {...ui, dialog, editor, reopen, refresh, status, latest};
}

test("refresh carries non-overlapping title and split as drafts, accepting a newer untouched paragraph", async () => {
  const calls = [];
  let fresh;
  const ui = draftRefreshHarness(async (name,args) => {
    calls.push({name, args});
    if (name === "get_translated_chapter") return fresh;
    throw {code:"edit_conflict", message:"Another revision arrived."};
  });
  const title = ui.nodes.get("editor-chapter-title");
  const draftTitle = "عنوانِ می‌رود";
  title.value = draftTitle;
  ui.editor().rows[0].layoutCheckbox.checked = true;
  fresh = ui.latest();
  fresh.paragraphs[1].translated = "بند همکار";
  fresh.paragraphs[1].revisions.push({});
  ui.reopen();
  await ui.refresh.events.click();
  assert.equal(ui.dialog.open,false);
  assert.equal(ui.editor().savedTitle,"Test");
  assert.equal(title.value,draftTitle);
  assert.equal(ui.editor().rows[0].textarea.value,"اول\n\nپایان");
  assert.equal(ui.editor().rows[0].layoutCheckbox.checked,true);
  assert.equal(ui.editor().rows[1].textarea.value,"بند همکار");
  assert.deepEqual(calls.map(c=>c.name),["get_translated_chapter"]);
  assert.equal(calls[0].args.chapterIndex,3);
  assert.equal(calls[0].args.projectRoot,"/project/a");
  await ui.batch.events.click();
  assert.equal(calls[1].name,"apply_chapter_save");
  const checked = calls[1].args;
  assert.equal(checked.generation,"batch-generation");
  assert.equal(checked.input.title.expected_title,"Test");
  assert.equal(checked.input.prose.edits.length,1);
  assert.equal(checked.input.prose.edits[0].publication_split,true);
  assert.equal(title.value,draftTitle);
  assert.equal(ui.editor().rows[0].layoutCheckbox.checked,true);
});

test("refresh refuses overlapping revision history or a different run without replacing any drafts", async () => {
  const calls = [];
  let fresh;
  const ui = draftRefreshHarness(async (name) => {calls.push(name);return fresh;});
  const old = ui.editor();
  old.rows[0].textarea.value = "پیش‌نویس\n\nعه";
  fresh = ui.latest();
  fresh.paragraphs[0].revisions.push({});
  ui.reopen();
  await ui.refresh.events.click();
  assert.match(ui.status.textContent,/also changed: paragraph 1/);
  assert.equal(ui.editor(),old);
  assert.equal(old.rows[0].textarea.value,"پیش‌نویس\n\nعه");
  assert.equal(ui.dialog.open,true);
  fresh = ui.latest();
  fresh.generation = "new-generation";
  await ui.refresh.events.click();
  assert.match(ui.status.textContent,/source, translation run, or paragraph identities changed/);
  assert.equal(ui.editor(),old);
  assert.deepEqual(calls,["get_translated_chapter","get_translated_chapter"]);
});

test("closing and reopening draft review ignores an in-flight reply to the old dialog", async () => {
  let finish;
  const ui = draftRefreshHarness(() => new Promise(resolve=>{finish=resolve;}));
  const old = ui.editor();
  old.rows[0].textarea.value = "می‌رود";
  const fresh = ui.latest();
  fresh.paragraphs[1].translated = "ویرایش بیرونی";
  ui.reopen();
  const pending = ui.refresh.events.click();
  assert.equal(ui.refresh.disabled,true);
  ui.dialog.close();
  ui.reopen();
  finish(fresh);
  await pending;
  assert.equal(ui.dialog.open,true);
  assert.equal(ui.editor(),old);
  assert.equal(old.rows[1].textarea.value,"دوم");
  assert.equal(ui.status.textContent,"");
});

test("conflict review exposes only original and current saved values for overlapping fields", async () => {
  const calls = [];
  let fresh;
  const ui = draftRefreshHarness(async name => { calls.push(name); return fresh; });
  const original = ui.editor();
  const heading = ui.nodes.get("editor-chapter-title");
  const prose = "می‌رود ISBN 978-1\n\nپیش‌نویس دوم";
  heading.value = "عنوانِ من";
  original.rows[0].textarea.value = prose;
  fresh = ui.latest();
  fresh.translated_title = "عنوانِ دیگر";
  fresh.title_revisions = [{}];
  fresh.paragraphs[0].publication_split = true;
  fresh.paragraphs[0].revisions.push({});
  fresh.paragraphs[1].translated = "Unrelated outside edit";
  ui.reopen();
  await ui.refresh.events.click();
  const area = ui.nodes.get("chapter-draft-conflicts");
  assert.deepEqual(area.children.slice(1).map(d => d.children[0].textContent),
    ["Compare saved versions: chapter title", "Compare saved versions: paragraph 1"]);
  const values = area.children.slice(1).flatMap(d => d.children.find(child => child.className === "chapter-draft-comparison").children
    .map(p => p.children[0].children[1]).map(f => [f["aria-label"], f.value, f.readOnly]));
  assert.deepEqual(values, [
    ["chapter title originally opened", "Test", true],
    ["chapter title saved now", "عنوانِ دیگر", true],
    ["paragraph 1 originally opened · output split off", "اول\n\nپایان", true],
    ["paragraph 1 saved now · output split on", "اول\n\nپایان", true],
  ]);
  assert.equal(heading.value, "عنوانِ من");
  assert.equal(original.rows[0].textarea.value, prose);
  assert.equal(original.rows[1].textarea.value, "دوم");
  assert.equal(ui.editor(), original);
  fresh.generation = "different";
  await ui.refresh.events.click();
  assert.deepEqual(area.children, []);
  assert.equal(original.rows[0].textarea.value, prose);
  assert.deepEqual(calls, ["get_translated_chapter", "get_translated_chapter"]);
});

test("every conflicting field requires an explicit choice and re-reading before drafts move", async () => {
  const calls = [];
  let fresh;
  const ui = draftRefreshHarness(async (name, args) => {
    calls.push({name, args});
    if (name === "get_translated_chapter") return JSON.parse(JSON.stringify(fresh));
    return {saved_paragraphs:2, plain_text_refreshed:true};
  });
  const title = ui.nodes.get("editor-chapter-title");
  const original = ui.editor();
  title.value = "عنوانِ من";
  original.rows[0].textarea.value = "می‌رود ISBN 978-1\n\nبند تازه";
  original.rows[1].textarea.value = "پیش‌نویسِ دیگری";
  fresh = ui.latest();
  fresh.translated_title = "عنوانِ تازه";
  fresh.title_revisions = [{}];
  fresh.paragraphs[0].publication_split = true;
  fresh.paragraphs[0].revisions.push({});
  ui.reopen();
  await ui.refresh.events.click();
  const apply = ui.nodes.get("apply-chapter-draft-choices");
  const choose = (index, value) => {
    const select = ui.nodes.get("chapter-draft-conflicts").children[index + 1].children.at(-1).children[1];
    select.value = value;
    select.events.change();
  };
  assert.equal(apply.disabled, true);
  choose(0, "saved");
  assert.equal(apply.disabled, true);
  await apply.events.click();
  assert.equal(calls.length, 1);
  choose(1, "draft");
  assert.equal(apply.disabled, false);
  await apply.events.click();
  assert.equal(ui.dialog.open, false);
  assert.equal(title.value, "عنوانِ تازه");
  assert.equal(ui.editor().savedTitle, "عنوانِ تازه");
  assert.equal(ui.editor().rows[0].textarea.value, "می‌رود ISBN 978-1\n\nبند تازه");
  assert.equal(ui.editor().rows[0].layoutCheckbox.checked, false);
  assert.equal(ui.editor().rows[0].paragraph.publication_split, true);
  assert.equal(ui.editor().rows[1].textarea.value, "پیش‌نویسِ دیگری");
  assert.deepEqual(calls.map(c => c.name), ["get_translated_chapter", "get_translated_chapter"]);
  await ui.batch.events.click();
  assert.equal(calls[2].name, "apply_chapter_revisions");
  const p = calls[2].args.input.edits[0];
  assert.equal(p.expected_revision_count, 1);
  assert.equal(p.publication_split, false);
  assert.match(p.new_text, /می‌رود/);
});

test("applying choices refuses a new saved revision even when its visible text did not change", async () => {
  let fresh;
  const ui = draftRefreshHarness(async () => JSON.parse(JSON.stringify(fresh)));
  const old = ui.editor();
  old.rows[0].textarea.value = "پیش‌نویس من";
  fresh = ui.latest();
  fresh.paragraphs[0].translated = "ویرایش بیرونی";
  fresh.paragraphs[0].revisions.push({});
  ui.reopen();
  await ui.refresh.events.click();
  const first = ui.nodes.get("chapter-draft-conflicts").children[1];
  const select = first.children.at(-1).children[1];
  select.value = "saved";
  select.events.change();
  fresh.paragraphs[0].revisions.push({});
  await ui.nodes.get("apply-chapter-draft-choices").events.click();
  assert.equal(ui.editor(), old);
  assert.equal(old.rows[0].textarea.value, "پیش‌نویس من");
  assert.equal(ui.dialog.open, true);
  assert.deepEqual(ui.nodes.get("chapter-draft-conflicts").children, []);
  assert.match(ui.status.textContent, /nothing was applied/);
  assert.equal(ui.refresh.disabled, false);
});

test("private manuscript fields opt out of browser text assistance without rewriting the draft", () => {
  const {input, nodes, context} = harness(async () => {});
  const fields = ["autocomplete", "autocapitalize", "autocorrect", "spellcheck", "writingsuggestions"];
  const values = ["off", "off", "off", "false", "false"];
  assert.equal(input.translate, "no");
  assert.deepEqual(fields.map(name => input[name]), values);
  assert.equal(input.value,"بازبینی");
  assert.equal(nodes.get("paragraph-editor").children[0].children[0].translate, "no");
  const readOnly = vm.runInContext('chapterDraftField("draft label", "پیش‌نویس").children[0].children[1]',context);
  assert.equal(readOnly.readOnly,true);
  assert.deepEqual(fields.map(name => readOnly[name]),values);
  assert.equal(readOnly.value,"پیش‌نویس");
  const html = fs.readFileSync(path.join(__dirname, "../ui/index.html"), "utf8");
  for (const id of ["editor-chapter-title","chapter-find-text"]) {
    const field = html.match(new RegExp(`<input[^>]*id="${id}"[^>]*>`))[0];
    assert.match(field,/translate="no"/);
    fields.forEach((name,index) => assert.ok(field.includes(`${name}="${values[index]}"`)));
  }
});

test("Unicode line separators never submit a title-only or atomic chapter save", async () => {
  const calls = [];
  const ui = batchHarness((name, args) => {
    calls.push({name,args});
    return Promise.resolve({title_revision_count:1,saved_paragraphs:1,plain_text_refreshed:true});
  });
  const title = ui.nodes.get("editor-chapter-title");
  const save = ui.nodes.get("save-chapter-title");
  ui.rows[0][0].value = "بندِ من\u2028سطر دوم";
  for (const code of ["\u2028", "\u2029"]) {
    title.value = "عنوان" + code + "دوم";
    await save.events.click();
    await ui.batch.events.click();
    assert.equal(calls.length, 0);
    assert.equal(title.value, "عنوان" + code + "دوم");
    assert.equal(ui.rows[0][0].value, "بندِ من\u2028سطر دوم");
  }
  title.value = "عنوانِ نیم‌فاصله‌دار";
  await ui.batch.events.click();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].name, "apply_chapter_save");
  assert.equal(calls[0].args.input.title.new_title, "عنوانِ نیم‌فاصله‌دار");
  assert.equal(calls[0].args.input.prose.edits[0].new_text, "بندِ من\u2028سطر دوم");
});
