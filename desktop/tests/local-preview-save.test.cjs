"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function harness(invoke) {
  function node() {
    return {
      events: {}, textContent: "", value: "", disabled: false,
      replaceChildren() {}, append() {},
      addEventListener(event, callback) { this.events[event] = callback; },
    };
  }
  const nodes = new Map();
  const element = (id) => {
    if (!nodes.has(id)) nodes.set(id, node());
    return nodes.get(id);
  };
  const ctx = vm.createContext({
    document: { getElementById: element, querySelectorAll: () => [] },
    window: { __TAURI__: { core: { invoke } }, clearTimeout() {}, setTimeout() {} },
  });
  vm.runInContext(fs.readFileSync(path.join(__dirname, "../ui/app.js"), "utf8"), ctx);
  vm.runInContext('state.projectRoot = "/project/book";', ctx);
  return { ctx, element };
}

test("save sends only the captured project and fixed preview choices, and cancellation is silent", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  element("preview-print-profile").value = "large-reading";
  element("preview-font").value = "vazirmatn";
  element("preview-chapter-layout").value = "print-book";
  await element("save-book-preview").events.click?.();
  assert.deepEqual(calls, [
    ["save_local_book_preview", { projectRoot: "/project/book", profile: "large-reading", font: "vazirmatn", chapterLayout: "print-book" }],
  ]);
  assert.equal(element("notice").textContent, "");
  assert.equal(element("save-book-preview").disabled, false);
});

test("first-line indent only crosses IPC for an explicitly selected paper", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const paragraphs = element("preview-paragraph-style");
  paper.value = "compact-paperback";
  paper.events.change();
  assert.equal(paragraphs.disabled, false);
  paragraphs.value = "first-line";
  await element("save-book-preview").events.click();
  assert.equal(calls[0][1].paragraphStyle, "first-line");
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(paragraphs.disabled, true);
  assert.equal(paragraphs.value, "spaced");
  await element("save-book-preview").events.click();
  assert.equal(Object.hasOwn(calls[1][1], "paragraphStyle"), false);
});

test("tighter print line spacing is opt-in for B5 and never leaks onto other paper", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const text = element("preview-print-text");
  paper.value = "large-reading";
  paper.events.change();
  assert.equal(element("preview-tighter-b5").disabled, false);
  text.value = "tighter-b5";
  await element("save-book-preview").events.click();
  assert.deepEqual(calls[0][1].printAppearance, { textSize: "tighter-b5" });
  paper.value = "compact-paperback";
  paper.events.change();
  assert.equal(element("preview-tighter-b5").disabled, true);
  assert.equal(text.value, "profile-default");
  text.value = "tighter-b5";
  await element("save-book-preview").events.click();
  assert.equal(Object.hasOwn(calls[1][1], "printAppearance"), false);
});

test("switching to browser paper resets chapter flow, but keeps the selected font", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const layout = element("preview-chapter-layout");
  paper.value = "compact-paperback";
  paper.events.change();
  assert.equal(layout.disabled, false);
  layout.value = "print-book";
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(layout.disabled, true);
  assert.equal(layout.value, "continuous");
  element("preview-font").value = "vazirmatn";
  await element("save-book-preview").events.click();
  assert.deepEqual(calls, [
    ["save_local_book_preview", { projectRoot: "/project/book", profile: "browser-default",
      font: "vazirmatn", chapterLayout: "continuous" }],
  ]);
});

test("in-flight preview cannot open a second dialog or surface a stale success", async () => {
  const calls = [];
  let finish;
  const { ctx, element } = harness((command, args) => {
    calls.push(command);
    return new Promise((resolve) => { finish = resolve; });
  });
  element("preview-print-profile").value = "compact-paperback";
  const button = element("save-book-preview");
  const pending = button.events.click?.();
  assert.equal(button.disabled, true);
  assert.equal(element("preview-font").disabled, true);
  assert.equal(element("preview-chapter-layout").disabled, true);
  assert.equal(element("preview-paragraph-style").disabled, true);
  await button.events.click?.();
  assert.equal(calls.length, 1);
  vm.runInContext('state.projectRoot = "/other/project";', ctx);
  finish(true);
  await pending;
  assert.equal(element("notice").textContent, "");
  assert.equal(button.disabled, false);
});

test("editor file dialog only receives captured project and chapter, and cancel is silent", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  element("editor-chapter-index").value = "3";
  const save = element("save-editor-file");
  assert.equal(typeof save.events.click, "function");
  await save.events.click();
  assert.deepEqual(calls, [
    ["save_local_chapter_editor", { projectRoot: "/project/book", chapterIndex: 2 }],
  ]);
  assert.equal(element("notice").textContent, "");
  assert.equal(save.disabled, false);
});

test("applying a packet keeps visible unsaved drafts and suppresses duplicate dialogs", async () => {
  let finish;
  const calls = [];
  const { element } = harness((command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return new Promise((resolve) => { finish = resolve; });
  });
  element("paragraph-editor").textContent = "unsaved draft";
  const apply = element("apply-editor-packet");
  assert.equal(typeof apply.events.click, "function");
  const pending = apply.events.click();
  assert.equal(element("save-editor-file").disabled, true);
  await apply.events.click();
  assert.deepEqual(calls, [["apply_local_editor_packet", { projectRoot: "/project/book" }]]);
  finish({ chapter_index: 2, saved_paragraphs: 2, plain_text_refreshed: false });
  await pending;
  assert.equal(element("paragraph-editor").textContent, "unsaved draft");
  assert.match(element("notice").textContent, /2 paragraphs saved/);
  assert.match(element("notice").textContent, /do not apply the packet again/i);
  assert.equal(apply.disabled, false);
});

test("a completed transfer for a previously selected project does not change the new view", async () => {
  let finish;
  const { ctx, element } = harness(() => new Promise((resolve) => { finish = resolve; }));
  const apply = element("apply-editor-packet");
  assert.equal(typeof apply.events.click, "function");
  const pending = apply.events.click();
  vm.runInContext('state.projectRoot = "/project/other";', ctx);
  finish({ chapter_index: 0, saved_paragraphs: 1, plain_text_refreshed: true });
  await pending;
  assert.equal(element("notice").textContent, "");
});

test("an old preview cannot overwrite the notice after a source change in the same folder", async () => {
  for (const fail of [false, true]) {
    let finish, reject;
    const { ctx, element } = harness(() => new Promise((ok, no) => { finish = ok; reject = no; }));
    const button = element("save-book-preview");
    const pending = button.events.click();
    vm.runInContext('state.projectSelectionEpoch++; showNotice("Source imported.");', ctx);
    if (fail) reject(new Error("Earlier preview failed."));
    else finish(true);
    await pending;
    assert.equal(element("notice").textContent, "Source imported.");
    assert.equal(button.disabled, false);
  }
});

test("larger print text is opt-in and resets when browser paper is selected", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const type = element("preview-print-text");
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(type.disabled, true);
  assert.equal(type.value, "profile-default");
  paper.value = "compact-paperback";
  paper.events.change();
  assert.equal(type.disabled, false);
  type.value = "larger";
  await element("save-book-preview").events.click();
  assert.deepEqual(calls[0][1].printAppearance, { textSize: "larger" });
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(type.disabled, true);
  assert.equal(type.value, "profile-default");
  await element("save-book-preview").events.click();
  assert.equal(Object.hasOwn(calls[1][1], "printAppearance"), false);
});

test("print scene rule can be combined with larger text and resets outside A5/B5", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const rule = element("preview-scene-break");
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(rule.disabled, true);
  assert.equal(rule.value, "as-authored");
  paper.value = "large-reading";
  paper.events.change();
  assert.equal(rule.disabled, false);
  rule.value = "short-rule";
  element("preview-print-text").value = "larger";
  await element("save-book-preview").events.click();
  assert.deepEqual(calls[0][1].printAppearance, {
    sceneBreak: "short-rule", textSize: "larger"
  });
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(rule.value, "as-authored");
  await element("save-book-preview").events.click();
  assert.equal(Object.hasOwn(calls[1][1], "printAppearance"), false);
});

test("facing-page binding margins are only sent with a physical trim", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const gutter = element("preview-print-margins");
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(gutter.disabled, true);
  assert.equal(gutter.value, "balanced");
  paper.value = "compact-paperback";
  paper.events.change();
  assert.equal(gutter.disabled, false);
  gutter.value = "binding";
  element("preview-scene-break").value = "short-rule";
  await element("save-book-preview").events.click();
  assert.deepEqual(calls[0][1].printAppearance, {
    sceneBreak: "short-rule", margins: "binding"
  });
  paper.value = "browser-default";
  paper.events.change();
  assert.equal(gutter.disabled, true);
  assert.equal(gutter.value, "balanced");
  await element("save-book-preview").events.click();
  assert.equal(Object.hasOwn(calls[1][1], "printAppearance"), false);
});

test("outer page numbers are only offered and sent for physical Book layout", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  const paper = element("preview-print-profile");
  const layout = element("preview-chapter-layout");
  const folios = element("preview-print-folios");
  paper.value = "compact-paperback";
  layout.value = "continuous";
  paper.events.change();
  assert.equal(folios.disabled, true);
  layout.value = "print-book";
  layout.events.change();
  assert.equal(folios.disabled, false);
  folios.value = "outer";
  element("preview-print-margins").value = "binding";
  await element("save-book-preview").events.click();
  assert.deepEqual(calls[0][1].printAppearance, { margins: "binding", folios: "outer" });
  layout.value = "continuous";
  layout.events.change();
  assert.equal(folios.value, "centered");
  assert.equal(folios.disabled, true);
  await element("save-book-preview").events.click();
  assert.deepEqual(calls[1][1].printAppearance, { margins: "binding" });
});

test("a title-only offline receipt says what was saved without claiming any prose revision", async () => {
  const { element } = harness(async () => ({
    chapter_index:0, saved_title:true, saved_paragraphs:0, plain_text_refreshed:true,
  }));
  await element("apply-editor-packet").events.click();
  assert.match(element("notice").textContent, /Title saved in chapter 1/);
  assert.doesNotMatch(element("notice").textContent, /0 paragraphs/);
});

test("the private browser workspace sends only the selected book and shares the native save dialog guard", async () => {
  const calls = [];
  let finish;
  const { ctx, element } = harness((command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return new Promise(resolve => { finish = resolve; });
  });
  const button = element("save-browser-workspace");
  assert.equal(button.disabled, true);
  await button.events.click();
  assert.equal(calls.length, 0);
  vm.runInContext('state.snapshot = { translation: { state:"completed", completed_chapters:2, total_chapters:2, context_stale:true } }; updateBrowserWorkspaceControl();',ctx);
  assert.equal(button.disabled, true);
  vm.runInContext('state.snapshot.translation.context_stale = false; updateBrowserWorkspaceControl();',ctx);
  assert.equal(button.disabled, false);
  const pending = button.events.click();
  assert.equal(button.disabled, true);
  assert.equal(element("save-book-preview").disabled, true);
  await element("save-book-preview").events.click();
  await button.events.click();
  assert.deepEqual(calls, [["save_local_browser_workspace",{projectRoot:"/project/book"}]]);
  finish(false);
  await pending;
  assert.equal(button.disabled, false);
  assert.equal(element("notice").textContent, "");
  const stale = button.events.click();
  vm.runInContext('state.projectRoot = "/other/book"; state.projectSelectionEpoch++; state.snapshot = null;',ctx);
  finish(true);
  await stale;
  assert.equal(button.disabled, true);
  assert.equal(element("browser-workspace-status").textContent, "");
  assert.equal(element("notice").textContent, "");
});

test("the browser handoff explains the local folder, then retains next steps after a successful save", async () => {
  let finish;
  const { ctx, element } = harness(() => new Promise(resolve => { finish = resolve; }));
  const status = element("browser-workspace-status");
  const button = element("save-browser-workspace");
  vm.runInContext('state.snapshot = { translation: { state:"completed", completed_chapters:2, total_chapters:2 } }; updateBrowserWorkspaceControl();',ctx);
  assert.match(element("browser-workspace-help").textContent, /choose a folder/i);
  const pending = button.events.click();
  assert.match(status.textContent, /choose.*folder/i);
  finish(true);
  await pending;
  assert.match(status.textContent, /saved.*literary-browser-workspace.*index\.html/i);
  assert.match(status.textContent, /Review offline edit/);
  vm.runInContext("updateBrowserWorkspaceControl();", ctx);
  assert.match(status.textContent, /saved/i);
  vm.runInContext("state.projectSelectionEpoch++; updateBrowserWorkspaceControl();", ctx);
  assert.equal(status.textContent, "");
});

test("cancel and failure never claim that a private copy was saved", async () => {
  let failure = false;
  const { ctx, element } = harness(async () => {
    if (failure) throw new Error("The folder already exists.");
    return false;
  });
  const button = element("save-browser-workspace");
  const status = element("browser-workspace-status");
  vm.runInContext('state.snapshot = { translation: { state:"completed", completed_chapters:1, total_chapters:1 } }; updateBrowserWorkspaceControl();',ctx);
  await button.events.click();
  assert.equal(status.textContent, "");
  failure = true;
  await button.events.click();
  assert.match(status.textContent, /could not save.*folder already exists/i);
  assert.equal(button.disabled, false);
});
