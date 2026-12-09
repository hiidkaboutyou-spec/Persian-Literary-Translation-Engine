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
      setAttribute(name, value) { (this.attributes ??= {})[name] = value; },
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

test("return keyboard focus after the browser-workspace picker only in the same project and view", async () => {
  let finish;
  const { ctx, element } = harness(() => new Promise(resolve => { finish = resolve; }));
  const save = element("save-browser-workspace");
  const body = {};
  const other = {};
  ctx.document.body = body;
  let activeView = true;
  save.closest = () => ({classList:{contains: () => activeView}});
  save.focus = options => {
    assert.equal(options.preventScroll, true);
    ctx.document.activeElement = save;
  };
  vm.runInContext('state.snapshot = { translation: { state:"completed", completed_chapters:1, total_chapters:1 } }; updateBrowserWorkspaceControl();',ctx);
  for (const scenario of ["cancel", "move", "view", "project"]) {
    ctx.document.activeElement = save;
    const pending = save.events.click();
    ctx.document.activeElement = scenario === "move" ? other : body;
    if (scenario === "view") activeView = false;
    if (scenario === "project") vm.runInContext('state.projectSelectionEpoch++;',ctx);
    finish(false);
    await pending;
    assert.equal(ctx.document.activeElement, scenario === "cancel" ? save : scenario === "move" ? other : body);
    activeView = true;
  }
});
test("late desktop editor transfers do not relabel a replacement source in the same folder", async () => {
  for (const [id, outcome] of [
    ["save-editor-file", "saved"], ["apply-editor-packet", "applied"], ["apply-editor-packet", "failed"],
  ]) {
    let finish, fail;
    const { ctx, element } = harness(() => new Promise((ok, no) => { finish = ok; fail = no; }));
    const button = element(id);
    element("editor-chapter-index").value = "1";
    const pending = button.events.click();
    assert.equal(button.disabled,true);
    vm.runInContext('state.projectSelectionEpoch++; showNotice("Source replaced.");',ctx);
    element("export-result").textContent = "new source export";
    element("pilot-summary-grid").textContent = "new source review";
    if (outcome === "failed") fail(new Error("Earlier editor transfer failed."));
    else finish(outcome === "saved" ? true : {chapter_index:0,saved_paragraphs:1,plain_text_refreshed:true});
    await pending;
    assert.equal(element("notice").textContent,"Source replaced.");
    assert.equal(element("export-result").textContent,"new source export");
    assert.equal(element("pilot-summary-grid").textContent,"new source review");
    assert.equal(button.disabled,false);
  }
});

test("the print-layout control describes local HTML and warns about Persian text in browser PDFs", () => {
  const html = fs.readFileSync(path.join(__dirname, "../ui/index.html"), "utf8");
  for (const id of ["preview-print-profile", "save-book-preview"]) {
    assert.match(html, new RegExp(`id="${id}" aria-describedby="print-preview-help print-preview-limit"`));
  }
  assert.match(html, /id="print-preview-help"[^>]*>Save an HTML file.*keep it private/);
  assert.match(html, /id="print-preview-limit"[^>]*>This is not a PDF export.*Persian text.*DOCX or EPUB/);
  assert.doesNotMatch(html, /<option[^>]*value="pdf"/i);
});

test("a book over the workspace chapter limit can go directly to the single-chapter editor", async () => {
  const calls = [];
  const { ctx, element } = harness(async (command, args) => { calls.push([command,args]); return false; });
  const assets = path.join(__dirname, "../../engine/crates/project-engine/src/application/offline_editor_html.rs");
  const limit = Number(/const MAX_WORKSPACE_CHAPTERS: usize = (\d+);/.exec(fs.readFileSync(assets,"utf8"))[1]);
  const button = element("save-browser-workspace");
  const fallback = element("browser-workspace-single-chapter");
  const help = element("browser-workspace-help");
  const offlineTools = element("chapter-offline-tools");
  offlineTools.open = false;
  let focused = false;
  element("editor-chapter-index").focus = () => { focused = true; };
  const setCount = (n) => vm.runInContext(`state.snapshot = {translation:{
    state:"completed", completed_chapters:${n}, total_chapters:${n}
  }}; updateBrowserWorkspaceControl();`,ctx);
  setCount(limit + 1);
  assert.equal(button.disabled,true);
  assert.equal(fallback.hidden,false);
  assert.match(help.textContent,new RegExp("up to " + limit));
  await button.events.click();
  assert.deepEqual(calls,[]);
  fallback.events.click();
  assert.equal(focused,true);
  assert.equal(offlineTools.open,true, "large-book fallback reveals single-chapter offline actions");
  assert.deepEqual(calls,[], "navigating alone does not open a picker or write files");
  assert.equal(element("view-title").textContent,"Translation Editor");
  setCount(limit);
  assert.equal(button.disabled,false);
  assert.equal(fallback.hidden,true);
  assert.match(help.textContent,/Choose a folder/);
  offlineTools.open = false;
  fallback.events.click();
  assert.equal(offlineTools.open,false, "within the limit, no fallback opens");
  await button.events.click();
  assert.deepEqual(calls.map(([cmd])=>cmd),["save_local_browser_workspace"]);
});

test("single-chapter save and review announce the chooser and restore lost focus without stealing it", async () => {
  for (const [id, label] of [
    ["save-editor-file", /Choose where to save/],
    ["apply-editor-packet", /Choose a downloaded draft/],
  ]) {
    let finish;
    const { ctx, element } = harness(() => new Promise(resolve => { finish = resolve; }));
    const button = element(id);
    const status = element("editor-transfer-status");
    element("editor-chapter-index").value = "1";
    ctx.document.body = {};
    let visible = true;
    button.closest = () => ({classList:{contains:()=>visible}});
    button.focus = ({preventScroll}) => {
      assert.equal(preventScroll,true);
      ctx.document.activeElement = button;
    };
    for (const fate of ["lost","moved","elsewhere","different-book"]) {
      ctx.document.activeElement = button;
      const pending = button.events.click();
      assert.match(status.textContent,label);
      assert.equal(button.disabled,true);
      const target = fate==="moved" ? element("editor-chapter-index") : ctx.document.body;
      ctx.document.activeElement = target;
      if (fate==="elsewhere") visible = false;
      if (fate==="different-book") {
        vm.runInContext('state.projectSelectionEpoch++; updateEditorTransferButtons(true);',ctx);
        assert.equal(status.textContent,"");
      }
      finish(null);
      await pending;
      assert.equal(status.textContent,"");
      assert.equal(ctx.document.activeElement,fate==="lost"?button:target);
      visible = true;
    }
  }
});

test("secondary navigation follows window width without hiding the keyboard focus or active tool", () => {
  const { ctx, element } = harness(() => assert.fail("layout must not invoke a native command"));
  const tools = element("secondary-nav");
  tools.open = true;
  let activeTool = false;
  const focused = {};
  tools.querySelector = (selector) => {
    assert.equal(selector, '[aria-current="page"]');
    return activeTool ? {} : null;
  };
  tools.contains = (el) => el === focused;
  let resize;
  const media = { matches: true, addEventListener(event, callback) {
    assert.equal(event, "change");
    resize = callback;
  } };
  ctx.window.matchMedia = (query) => {
    assert.equal(query, "(max-width: 720px)");
    return media;
  };
  vm.runInContext("fitSecondaryNavigation();", ctx);
  assert.equal(tools.open, false, "start with only book navigation in narrow windows");
  assert.equal(typeof resize, "function");

  media.matches = false;
  resize();
  assert.equal(tools.open, true, "wide windows have all sections immediately available");
  activeTool = true;
  media.matches = true;
  resize();
  assert.equal(tools.open, true, "do not hide the selected tool on resize");
  activeTool = false;
  ctx.document.activeElement = focused;
  resize();
  assert.equal(tools.open, true, "do not hide the focused tool on resize");
  ctx.document.activeElement = null;
  resize();
  assert.equal(tools.open, false);
});

test("the browser workspace byte limit offers a local chapter editor only for the current book", async () => {
  let failure = { code: "browser_workspace_size_limit", message: "workspace is too large" };
  const calls = [];
  const { ctx, element } = harness(async (command, args) => {
    calls.push([command,args.projectRoot]);
    throw failure;
  });
  const button = element("save-browser-workspace");
  const fallback = element("browser-workspace-single-chapter");
  const help = element("browser-workspace-help");
  const status = element("browser-workspace-status");
  const controls = element("chapter-offline-tools");
  let focuses = 0;
  element("editor-chapter-index").focus = () => { focuses++; };
  vm.runInContext('state.snapshot={translation:{state:"completed",total_chapters:36,completed_chapters:36}}; updateBrowserWorkspaceControl();',ctx);
  assert.equal(fallback.hidden,true);
  await button.events.click();
  assert.equal(fallback.hidden,false);
  assert.match(status.textContent,/too large/i);
  assert.match(help.textContent,/one translated chapter/i);
  fallback.events.click();
  assert.equal(focuses,1);
  assert.equal(controls.open,true);
  assert.deepEqual(calls,[["save_local_browser_workspace","/project/book"]]);
  vm.runInContext('state.projectSelectionEpoch++; updateBrowserWorkspaceControl();',ctx);
  assert.equal(fallback.hidden,true);
  assert.equal(status.textContent,"");
  fallback.events.click();
  assert.equal(focuses,1);
  failure = { code: "offline_editor_file", message: "workspace is too large" };
  await button.events.click();
  assert.equal(fallback.hidden,true,"message text alone does not trigger special recovery");
  assert.match(status.textContent,/could not save/i);
});
