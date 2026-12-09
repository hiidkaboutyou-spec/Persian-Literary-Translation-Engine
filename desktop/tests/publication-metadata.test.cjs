"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function setup(invoke) {
  const ui = path.join(__dirname, "../ui");
  const nodes = new Map();
  const element = (id) => {
    if (!nodes.has(id)) nodes.set(id, {
      events: {}, textContent: "", value: "", placeholder: "", disabled: false,
      setAttribute(name, value) { (this.attributes ??= {})[name] = value; },
      addEventListener(event, callback) { this.events[event] = callback; },
      append() {}, replaceChildren() {},
    });
    return nodes.get(id);
  };
  const document = { getElementById: element, createElement: element, querySelectorAll: () => [], body: {} };
  const ctx = vm.createContext({
    document,
    window: { __TAURI__: { core: { invoke } }, clearTimeout() {}, setTimeout() {} },
  });
  vm.runInContext(fs.readFileSync(path.join(ui, "app.js"), "utf8"), ctx);
  vm.runInContext('state.projectRoot = "/project/book";', ctx);
  return { ctx, document, element, render: (view) => vm.runInContext(`renderPublicationMetadata(${JSON.stringify(view)});`, ctx) };
}

const view = (revision, title = null, author = null) => ({
  basis: { project_id: "p", source_fingerprint: "sha", imported_at: "2026-01-02T03:04:05Z", revision },
  inherited_title: "Workspace",
  title,
  author,
});

const plain = (obj) => JSON.parse(JSON.stringify(obj));

test("refresh never relabels a dirty publication draft; the paired save keeps its original basis", async () => {
  const calls = [];
  const { element, render } = setup(async (name, args) => {
    calls.push([name, plain(args)]);
    throw { message: "Publication metadata changed since you loaded it." };
  });
  render(view(1, "Saved", "Writer"));
  element("publication-title").value = "عنوان تازه";
  element("publication-author").value = "نویسنده";
  element("publication-title").events.input();
  assert.equal(element("save-publication-metadata").disabled, false);
  render(view(2, "Other window", "Other writer"));
  await element("save-publication-metadata").events.click();
  assert.deepEqual(calls, [["save_publication_metadata", {
    projectRoot: "/project/book",
    edit: { basis: view(1).basis, title: "عنوان تازه", author: "نویسنده" },
  }]]);
  assert.equal(element("publication-title").value, "عنوان تازه");
  assert.equal(element("publication-author").value, "نویسنده");
  assert.match(element("notice").textContent, /changed since/);
  assert.equal(element("save-publication-metadata").disabled, false);
  await element("pick-open-root").events.click();
  assert.equal(calls.length, 1, "switching projects would discard the draft");
});

test("successful save adopts the checked basis and blank fields request inherited metadata", async () => {
  const calls = [];
  const { element, render } = setup(async (name, args) => {
    calls.push([name, plain(args)]);
    return view(2);
  });
  render(view(1, "Earlier title", "Earlier author"));
  element("publication-title").value = "";
  element("publication-author").value = "";
  element("publication-title").events.input();
  await element("save-publication-metadata").events.click();
  assert.deepEqual(calls[0][1].edit, { basis: view(1).basis, title: null, author: null });
  assert.equal(element("publication-title").placeholder, "Workspace");
  assert.equal(element("save-publication-metadata").disabled, true);
  assert.match(element("notice").textContent, /details saved/);
  render(view(1, "Earlier title", "Earlier author"));
  assert.equal(element("publication-title").value, "", "an older refresh must not replace the new revision");
});

test("unavailable metadata does not write or offer inputs", async () => {
  const { element, render } = setup(async () => { throw new Error("unexpected write"); });
  render(null);
  assert.equal(element("publication-title").disabled, true);
  assert.equal(element("publication-author").disabled, true);
  assert.equal(element("save-publication-metadata").disabled, true);
  await element("save-publication-metadata").events.click();
  assert.match(element("publication-metadata-status").textContent, /other than EPUB/);
});

test("changing the title or byline keeps the old file identifiable as a previous edition", async () => {
  const { ctx, element } = setup(async (name) => {
    assert.equal(name, "save_publication_metadata");
    return view(2, "عنوان تازه", "نویسنده");
  });
  const published = {
    name: "Workspace", status: "exported", next_action: "none", target_language: "fa", source: null,
    review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, translation: null,
    publication_metadata: view(1, "Earlier title", "Writer"),
    export: { format: "epub", relative_path: "manuscript.epub", exists: true, stale: false },
  };
  vm.runInContext(`renderSnapshot(${JSON.stringify(published)});`, ctx);
  element("export-result").textContent = "manuscript.epub";
  element("publication-title").value = "عنوان تازه";
  element("publication-title").events.input();
  await element("save-publication-metadata").events.click();
  const status = plain(vm.runInContext("state.snapshot", ctx));
  assert.equal(status.status, "ready_to_export");
  assert.equal(status.next_action, "export");
  assert.equal(status.export.relative_path, "manuscript.epub");
  assert.equal(status.export.stale, true);
  assert.equal(status.publication_metadata.basis.revision, 2);
  assert.equal(element("export-result").textContent, "");
  assert.match(vm.runInContext("publicationSnapshotValue(state.snapshot.export)", ctx), /Previous copy/);
});
test("publication warns about open unsaved chapter and publication details without initiating export", () => {
  const { ctx, element, render } = setup(() => assert.fail("draft warning is display-only"));
  const warn = element("export-draft-warning");
  render(view(1,"Saved title","Author"));
  assert.equal(warn.textContent,"");
  element("publication-title").value = "عنوان تازه";
  element("publication-title").events.input();
  assert.match(warn.textContent,/Save title and author/);
  assert.doesNotMatch(warn.textContent,/عنوان تازه/);
  vm.runInContext(`state.chapterEditor = {projectRoot:state.projectRoot,savedTitle:"Saved chapter",rows:[
    {textarea:{value:"متنِ باز"},paragraph:{translated:"متنِ ذخیره‌شده"}}
  ]};`,ctx);
  element("editor-chapter-title").value = "Saved chapter";
  element("editor-chapter-title").events.input();
  assert.match(warn.textContent,/unsaved chapter edits.*title and author/i);
  element("publication-title").value = "Saved title";
  element("publication-title").events.input();
  assert.match(warn.textContent,/Save all edits/);
  assert.doesNotMatch(warn.textContent,/title and author/);
  vm.runInContext('state.chapterEditor = null; refreshChapterDraftControl();',ctx);
  assert.equal(warn.textContent,"");
});

test("cancelling reload keeps the draft and returns keyboard focus to the visible Reload control", async () => {
  const { document, element, render } = setup(() => assert.fail("cancel must not read saved details"));
  render(view(1, "Saved", "Writer"));
  element("publication-title").value = "عنوان تازه";
  const trigger = element("reload-publication-metadata");
  trigger.closest = () => ({ classList: { contains: name => name === "active" } });
  trigger.focus = () => { document.activeElement = trigger; };
  const dialog = element("discard-editor-drafts");
  const dialogButton = element("keep-editing");
  dialog.contains = target => target === dialogButton;
  dialog.showModal = () => { dialog.open = true; document.activeElement = dialogButton; };
  document.activeElement = trigger;
  const waiting = trigger.events.click();
  dialog.open = false;
  dialog.events.close();
  await waiting;
  assert.equal(trigger.disabled, false);
  assert.equal(element("publication-title").value, "عنوان تازه");
  assert.equal(document.activeElement, trigger);
});

test("reloading publication details does not steal focus moved while waiting", async () => {
  let finish;
  const { document, element, render } = setup(() => new Promise(resolve => { finish = resolve; }));
  render(view(1, "Saved", "Writer"));
  const trigger = element("reload-publication-metadata");
  trigger.closest = () => ({ classList: { contains: name => name === "active" } });
  trigger.focus = () => assert.fail("must not move focus");
  document.activeElement = trigger;
  const waiting = trigger.events.click();
  const next = element("export-format");
  document.activeElement = next;
  finish({ publication_metadata: view(2, "New saved title", "Writer") });
  await waiting;
  assert.equal(element("publication-title").value, "New saved title");
  assert.equal(document.activeElement, next);
});
