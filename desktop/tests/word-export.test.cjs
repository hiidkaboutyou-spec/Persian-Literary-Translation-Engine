"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function harness(invoke) {
  const ui = path.join(__dirname, "../ui");
  const nodes = new Map();
  const element = (id) => {
    if (!nodes.has(id)) nodes.set(id, {
      events: {}, attrs: {}, textContent: "", value: "", disabled: false,
      setAttribute(name, value) { this.attrs[name] = value; },
      addEventListener(event, callback) { this.events[event] = callback; },
      append() {}, replaceChildren() {},
    });
    return nodes.get(id);
  };
  const ctx = vm.createContext({
    document: { getElementById: element, createElement: element, querySelectorAll: () => [] },
    window: { __TAURI__: { core: { invoke } }, clearTimeout() {}, setTimeout() {} },
  });
  vm.runInContext(fs.readFileSync(path.join(ui, "app.js"), "utf8"), ctx);
  vm.runInContext('state.projectRoot = "/project/book";', ctx);
  return { ctx, element, markup: fs.readFileSync(path.join(ui, "index.html"), "utf8") };
}

test("plain Word remains first; Word contents is an explicit choice using saved project text", async () => {
  const calls = [];
  const { element, markup } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    if (command === "open_project") return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [] };
    return { format: "docx", relative_path: "manuscript-with-contents.docx" };
  });
  assert.match(markup, /<option value="docx">DOCX<\/option>\s*<option value="word-contents">[^<]+<\/option>\s*<option [^>]*value="epub"[^>]*>/);
  assert.match(markup, /saved translation, not unsaved editor drafts/i);
  element("export-format").value = "word-contents";
  await element("export-project").events.click();
  assert.deepEqual(calls, [
    ["export_project", { projectRoot: "/project/book", format: "word-contents" }],
    ["open_project", { projectRoot: "/project/book" }],
  ]);
  assert.equal(element("export-result").textContent, "manuscript-with-contents.docx");
  assert.match(element("notice").textContent, /contents/i);
  assert.equal(element("export-project").disabled, false);
});

test("in-flight export cannot dispatch twice or display previous project's result", async () => {
  const calls = [];
  let finish;
  const { ctx, element } = harness((command) => {
    calls.push(command);
    return new Promise((resolve) => { finish = resolve; });
  });
  const button = element("export-project");
  element("export-format").value = "word-contents";
  const pending = button.events.click();
  assert.equal(button.disabled, true);
  await button.events.click();
  vm.runInContext('state.projectSelectionEpoch += 1;', ctx); // reopened the same path
  finish({ format: "docx", relative_path: "manuscript-with-contents.docx" });
  await pending;
  assert.deepEqual(calls, ["export_project"]);
  assert.equal(element("export-result").textContent, "");
  assert.equal(element("notice").textContent, "");
  assert.equal(button.disabled, false);
});

test("export failure does not display prior path or prevent retry", async () => {
  const { element } = harness(async () => { throw { message: "Chapter 2 is not translated yet" }; });
  element("export-format").value = "word-contents";
  element("export-result").textContent = "previous.docx";
  await element("export-project").events.click();
  assert.equal(element("export-result").textContent, "");
  assert.match(element("notice").textContent, /not translated yet/);
  assert.equal(element("export-project").disabled, false);
});

test("embedded-font EPUB is opt-in and reports its separate export file", async () => {
  const calls = [];
  const { ctx, element, markup } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    if (command === "open_project") return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [] };
    return { format: "epub", relative_path: "manuscript-vazirmatn.epub" };
  });
  assert.match(markup, /<option [^>]*value="epub"[^>]*>[^<]+<\/option>\s*<option [^>]*value="epub-vazirmatn"[^>]*>[^<]+TXT or prose Markdown/);
  vm.runInContext('state.snapshot = { source: { format: "txt" }, translation: { target_language: "fa-IR" } };', ctx);
  element("export-format").value = "epub-vazirmatn";
  await element("export-project").events.click();
  assert.deepEqual(calls[0], ["export_project", { projectRoot: "/project/book", format: "epub-vazirmatn" }]);
  assert.equal(element("export-result").textContent, "manuscript-vazirmatn.epub");
  assert.match(element("notice").textContent, /Vazirmatn/);
});

test("authored Markdown EPUB is offered for Persian with an explicit verification warning", () => {
  const { ctx } = harness();
  for (const format of ["md", "markdown"]) {
    const snapshot = (target_language) => JSON.stringify({source:{format}, translation:{target_language}});
    const enabled = vm.runInContext(`exportFormatAvailability(${snapshot("fa-IR")})`, ctx);
    assert.deepEqual([...enabled.options], ["docx", "word-contents", "epub", "epub-vazirmatn"]);
    assert.match(enabled.hint, /not flattened/);
    const unavailable = vm.runInContext(`exportFormatAvailability(${snapshot("en")})`, ctx);
    assert.deepEqual([...unavailable.options], ["docx", "word-contents"]);
  }
});

test("repeat export shows the new filename and confirms earlier files were kept", async () => {
  const relative_path = "manuscript-with-contents-cafe.docx";
  const { element } = harness(async (command) => {
    if (command === "open_project") return { name: "Book", status: "exported", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [] };
    return { format: "docx", relative_path, default_path: "manuscript-with-contents.docx" };
  });
  element("export-format").value = "word-contents";
  await element("export-project").events.click();
  assert.equal(element("export-result").textContent, relative_path);
  assert.match(element("notice").textContent, /Earlier files were kept/);
});

test("explicit check distinguishes externally changed Word from verified EPUB", async () => {
  const calls = [];
  const { ctx, element, markup } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return [
      { relative_path: "manuscript.docx", state: "changed_outside_project" },
      { relative_path: "manuscript.epub", state: "verified" },
    ];
  });
  assert.match(markup, /id="verify-export-copies" disabled/);
  const results = [];
  element("export-copy-results").append = (p) => results.push(p.textContent);
  vm.runInContext('state.snapshot = { exports: [{ relative_path: "manuscript.docx" }] };', ctx);
  await element("verify-export-copies").events.click();
  assert.deepEqual(calls, [["verify_export_copies", { projectRoot: "/project/book" }]]);
  assert.deepEqual(results, [
    "manuscript.docx · Changed outside the project", "manuscript.epub · Matches the generated file",
  ]);
  assert.equal(element("verify-export-copies").disabled, false);
});

test("copy check announces progress and distinguishes matching bytes from an older edition", async () => {
  let finish;
  const { ctx, element, markup } = harness(() => new Promise((resolve) => { finish = resolve; }));
  const status = element("export-copy-status");
  const results = [];
  element("export-copy-results").append = (p) => results.push(p.textContent);
  vm.runInContext(`state.snapshot = { exports: [
    { relative_path: "manuscript.docx", stale: true },
    { relative_path: "manuscript.epub", stale: false },
  ] };`, ctx);
  const pending = element("verify-export-copies").events.click();
  assert.match(status.textContent, /Checking.*copies/);
  assert.match(markup, /id="export-copy-status"[^>]*role="status"[^>]*aria-atomic="true"/);
  finish([{ relative_path: "manuscript.docx", state: "verified" },
    { relative_path: "manuscript.epub", state: "missing" }]);
  await pending;
  assert.equal(status.textContent, "Checked 2 exported copies.");
  assert.deepEqual(results, [
    "manuscript.docx · Matches the generated file · Older edition; export again for saved edits",
    "manuscript.epub · Missing",
  ]);
});

test("saved edits invalidate a pending copy check for the same filenames", async () => {
  let finish;
  const { ctx, element } = harness(() => new Promise((resolve) => { finish = resolve; }));
  element("export-copy-results").append = () => assert.fail("outdated export results must not appear");
  vm.runInContext(`state.snapshot = { name: "Book", status: "translated", warnings: [],
    review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 },
    exports: [{ relative_path: "manuscript.docx", stale: false }] };`, ctx);
  const pending = element("verify-export-copies").events.click();
  vm.runInContext('markPublicationOlder(state.projectRoot);', ctx);
  finish([{ relative_path: "manuscript.docx", state: "verified" }]);
  await pending;
  assert.equal(element("export-copy-status").textContent, "");
  assert.equal(element("verify-export-copies").disabled, false);
});

test("in-flight copy check neither duplicates nor displays results after switching project", async () => {
  let finish;
  let calls = 0;
  const { ctx, element } = harness(() => {
    calls++;
    return new Promise((resolve) => { finish = resolve; });
  });
  const result = element("export-copy-results");
  result.append = () => assert.fail("stale result must not announce another project's files");
  vm.runInContext('state.snapshot = { exports: [{ relative_path: "manuscript.docx" }] };', ctx);
  const button = element("verify-export-copies");
  const first = button.events.click();
  assert.equal(button.disabled, false, "pending check keeps the button focusable");
  assert.equal(button.attrs["aria-disabled"], "true");
  await button.events.click();
  vm.runInContext('state.projectSelectionEpoch += 1; state.snapshot = null;', ctx);
  finish([{ relative_path: "manuscript.docx", state: "verified" }]);
  await first;
  assert.equal(calls, 1);
  assert.equal(button.disabled, true);
});


test("an old project's copy check never blocks or clears the active project's check", async () => {
  const pending = new Map();
  const calls = [];
  const { ctx, element } = harness((command, { projectRoot }) => {
    assert.equal(command, "verify_export_copies");
    calls.push(projectRoot);
    return new Promise((resolve) => pending.set(projectRoot, resolve));
  });
  const results = [];
  element("export-copy-results").append = (row) => results.push(row.textContent);
  const button = element("verify-export-copies");
  const select = (root, relativePath) => vm.runInContext(`
    state.projectRoot = ${JSON.stringify(root)};
    state.projectSelectionEpoch += 1;
    state.snapshot = { exports: [{ relative_path: ${JSON.stringify(relativePath)} }] };
    clearExportCopyCheck();
    updateExportCopyCheck();
  `, ctx);
  select("/project/a", "a.docx");
  const oldResult = button.events.click();
  select("/project/b", "b.docx");
  assert.equal(button.disabled, false);
  const newResult = button.events.click();
  assert.equal(button.disabled, false);
  assert.equal(button.attrs["aria-disabled"], "true");
  pending.get("/project/a")([{ relative_path: "a.docx", state: "verified" }]);
  await oldResult;
  assert.equal(button.disabled, false);
  assert.equal(button.attrs["aria-disabled"], "true");
  assert.match(element("export-copy-status").textContent, /Checking exported copies/);
  assert.deepEqual(results, []);
  await button.events.click();
  assert.deepEqual(calls, ["/project/a", "/project/b"]);
  pending.get("/project/b")([{ relative_path: "b.docx", state: "verified" }]);
  await newResult;
  assert.equal(button.disabled, false);
  assert.equal(button.attrs["aria-disabled"], "false");
  assert.deepEqual(results, ["b.docx · Matches the generated file"]);
});

test("source and saved translation constrain the offered EPUB editions", () => {
  const { ctx, element } = harness(async () => assert.fail("no native request"));
  const set = (format, language) => {
    vm.runInContext(`state.snapshot = { source: { format: ${JSON.stringify(format)} },
      target_language: "fa", translation: { target_language: ${JSON.stringify(language)} } };
      updatePublicationControls(true);`, ctx);
    return [element("export-epub").disabled, element("export-epub-vazirmatn").disabled];
  };
  assert.deepEqual(set("TXT", "fa-IR"), [false, false]);
  assert.deepEqual(set("txt", "en"), [true, true]);
  assert.deepEqual(set("epub", "en"), [false, true]);
  assert.match(element("export-format-hint").textContent, /preserve the imported ebook/i);
  assert.deepEqual(set("md", "fa"), [false, false]);
  for (const format of ["docx", "pdf"]) assert.deepEqual(set(format, "fa"), [true, true]);
});

test("incompatible selection after changing sources never dispatches a substitute export", async () => {
  const calls = [];
  const { ctx, element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    if (command === "open_project") return { name: "Book", source: { format: "epub" }, review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 } };
    return { format: "epub", relative_path: "manuscript.epub" };
  });
  const button = element("export-project");
  const select = element("export-format");
  select.value = "epub-vazirmatn";
  vm.runInContext(`state.snapshot = { source: { format: "epub" } };
    updatePublicationControls(true);`, ctx);
  assert.equal(select.value, "");
  assert.equal(button.disabled, true);
  await button.events.click();
  select.value = "epub-vazirmatn"; // stale or programmatically set option
  await button.events.click();
  assert.equal(calls.length, 0);
  assert.equal(button.disabled, true);
  select.value = "epub";
  select.events.change();
  assert.equal(button.disabled, false);
  await button.events.click();
  assert.deepEqual(calls[0], ["export_project", { projectRoot: "/project/book", format: "epub" }]);
});

test("Word reports flattened EPUB footnotes immediately and on reopened export status", async () => {
  const record = { format: "docx", relative_path: "manuscript.docx", epub_footnotes_as_text: true };
  const { ctx, element } = harness(async (command) => {
    if (command === "export_project") return record;
    assert.equal(command, "open_project");
    return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [], export: record };
  });
  element("export-format").value = "docx";
  await element("export-project").events.click();
  assert.equal(element("export-result").textContent, "manuscript.docx");
  assert.match(element("notice").textContent, /EPUB footnotes stay in the document text.*Export EPUB to keep the original note structure and links/);
  assert.match(vm.runInContext("publicationSnapshotValue(state.snapshot.export)", ctx), /EPUB footnotes stay in (?:the document )?text/);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"docx", relative_path:"old.docx"})', ctx), /footnotes/i);
});

test("Word reports confirmed missing images immediately and in its saved status", async () => {
  const { ctx, element } = harness(async (command) => {
    if (command === "open_project") return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [] };
    return { format: "docx", relative_path: "manuscript-with-contents.docx", epub_figures_omitted: 2, epub_footnotes_as_text: true };
  });
  element("export-format").value = "word-contents";
  await element("export-project").events.click();
  const notice = element("notice");
  assert.match(notice.textContent, /EPUB footnotes stay in (?:the document )?text/);
  assert.match(notice.textContent, /2 EPUB images were not included/);
  assert.match(notice.textContent, /Export EPUB to retain the original artwork/);
  assert.match(notice.className, /warning/);
  assert.match(vm.runInContext('publicationSnapshotValue({format:"docx",relative_path:"old.docx",epub_figures_omitted:1,stale:true})',ctx), /1 EPUB image omitted.*Previous copy/);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"epub",relative_path:"book.epub",epub_figures_omitted:2})',ctx), /image omitted/);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"docx",relative_path:"legacy.docx"})',ctx), /image omitted/);
});

test("Word reports recovered endnotes as text now and after reopening", async () => {
  const record = { format: "docx", relative_path: "manuscript-with-contents.docx", docx_endnotes_as_text: true };
  const { ctx, element } = harness(async (command) => {
    if (command === "export_project") return record;
    assert.equal(command, "open_project");
    return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [], export: record };
  });
  element("export-format").value = "word-contents";
  await element("export-project").events.click();
  const notice = element("notice");
  assert.match(notice.textContent, /Endnotes are plain text.*Keep the original Word file/);
  assert.match(notice.className, /warning/);
  assert.match(vm.runInContext("publicationSnapshotValue(state.snapshot.export)", ctx), /Endnotes are plain text/);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"docx",relative_path:"old.docx"})', ctx), /endnotes/i);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"epub",relative_path:"book.epub",docx_endnotes_as_text:true})', ctx), /endnotes/i);
});

test("Word reports recovered native footnotes without changing the EPUB notice", async () => {
  const record = { format: "docx", relative_path: "manuscript.docx", docx_footnotes_as_text: true };
  const { ctx, element } = harness(async (command) => {
    if (command === "export_project") return record;
    assert.equal(command, "open_project");
    return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [], export: record };
  });
  element("export-format").value = "docx";
  await element("export-project").events.click();
  const notice = element("notice");
  assert.match(notice.textContent, /Recovered Word footnotes are plain text.*Keep the original Word file/);
  assert.doesNotMatch(notice.textContent, /Export EPUB/);
  assert.match(notice.className, /warning/);
  assert.match(vm.runInContext("publicationSnapshotValue(state.snapshot.export)", ctx), /Recovered Word footnotes are plain text/);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"docx",relative_path:"old.docx"})', ctx), /Recovered Word footnotes/);
  assert.doesNotMatch(vm.runInContext('publicationSnapshotValue({format:"epub",relative_path:"book.epub",docx_footnotes_as_text:true})', ctx), /Recovered Word footnotes/);
});

test("the EPUB prose guide shows only for the selected Persian Markdown edition", () => {
  const { ctx, element, markup } = harness(async () => assert.fail("no native request"));
  const combo = element("export-format");
  const help = element("export-markdown-help");
  assert.match(markup, /<details id="export-markdown-help" hidden>/);
  assert.match(markup, /---\ntitle: A Blue Cup\n---\n\n# Chapter One/);
  const select = (source, target, format) => {
    vm.runInContext(`state.snapshot = { source: { format: "${source}" }, translation: { target_language: "${target}" } };`, ctx);
    combo.value = format;
    combo.events.change();
  };
  select("md", "fa", "docx");
  assert.equal(help.hidden, true);
  select("markdown", "fa-IR", "epub");
  assert.equal(help.hidden, false);
  help.open = true;
  select("md", "fa", "epub-vazirmatn");
  assert.equal(help.open, true);
  select("txt", "fa", "epub");
  assert.equal(help.hidden, true);
  assert.equal(help.open, false);
  select("md", "en", "epub");
  assert.equal(help.hidden, true);
});

test("Markdown structure errors reveal the guide without switching format or attempting a different export", async () => {
  const calls = [];
  let release;
  const { ctx, element } = harness((command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return new Promise((resolve, reject) => { release = reject; });
  });
  const button = element("export-project");
  const select = element("export-format");
  const help = element("export-markdown-help");
  const malformed = {
    code: "export_unavailable",
    message: "Export unavailable: invalid document structure: Markdown prose line 1: start with a title header delimited by ---",
  };
  vm.runInContext('state.snapshot = { source: { format: "md" }, translation: { target_language: "fa" } };', ctx);
  select.value = "epub";
  select.events.change();
  const first = button.events.click();
  release(malformed);
  await first;
  assert.equal(help.open, true);
  assert.match(element("notice").textContent, /Markdown prose line 1/);
  assert.equal(select.value, "epub");
  assert.equal(button.disabled, false);
  assert.deepEqual(calls, [["export_project", { projectRoot: "/project/book", format: "epub" }]]);
  help.open = false;
  const stale = button.events.click();
  vm.runInContext("state.projectSelectionEpoch++;", ctx);
  release(malformed);
  await stale;
  assert.equal(help.open, false);
});

test("publication explains the next step from the saved project without changing format choices", () => {
  const { ctx, element, markup } = harness();
  const readiness = element("export-readiness");
  const select = element("export-format");
  select.value = "word-contents";
  const update = (model) => {
    vm.runInContext(`state.snapshot = ${JSON.stringify(model)}; updatePublicationControls(true);`, ctx);
    return readiness.textContent;
  };
  assert.match(markup, /id="export-project"[^>]*aria-describedby="export-readiness export-draft-warning"/);
  assert.match(markup, /id="export-readiness"[^>]*role="status"[^>]*aria-atomic="true"/);
  assert.match(update({next_action:"import_book"}), /Import.*source.*Project/);
  const source = {format:"txt"};
  assert.match(update({source,next_action:"reimport_source"}), /Reimport.*source.*Project/);
  assert.match(update({source,next_action:"run_analysis"}), /Run deterministic analysis/);
  assert.match(update({source,next_action:"review_intelligence"}), /review.*Intelligence Review/i);
  assert.match(update({source,next_action:"start_translation"}), /Start.*Translation/);
  assert.match(update({source,next_action:"resume_translation",translation:{state:"paused",
    completed_chapters:2,total_chapters:5}}), /Resume.*2 of 5 chapters/);
  assert.match(update({source,next_action:"resume_translation",translation:{state:"running",
    completed_chapters:2,total_chapters:5}}), /still running.*2 of 5 chapters/);
  assert.equal(update({source,next_action:"export",translation:{state:"completed",
    completed_chapters:5,total_chapters:5}}),"");
  assert.equal(select.value,"word-contents");
  assert.equal(element("export-project").disabled,false);
});

test("the native Markdown EPUB chapter limit leaves both Word formats available without redirecting export", async () => {
  const calls = [];
  const { ctx, element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    throw Error("synthetic explicit export");
  });
  const native = fs.readFileSync(path.join(__dirname,
    "../../engine/crates/document-engine/src/book_epub.rs"),"utf8");
  const maximum = Number(/markdown_prose && starts\.len\(\) > (\d+)/.exec(native)[1]);
  const availability = (format, chapters, state = "fresh") => vm.runInContext(
    `exportFormatAvailability(${JSON.stringify({source:{format,chapters,state},target_language:"fa-IR"})})`,ctx);
  assert.deepEqual([...availability("md",maximum).options],["docx","word-contents","epub","epub-vazirmatn"]);
  for (const ext of ["md","markdown","MD"]) {
    const over=availability(ext,maximum+1);
    assert.deepEqual([...over.options],["docx","word-contents"]);
    assert.match(over.hint,new RegExp("up to " + maximum + " chapters"));
  }
  assert.ok(availability("md",undefined).options.has("epub"));
  assert.ok(availability("md",maximum+1,"stale").options.has("epub"));
  assert.ok(availability("txt",maximum+1).options.has("epub-vazirmatn"));
  assert.ok(availability("epub",maximum+1).options.has("epub"));
  vm.runInContext(`state.snapshot = {source:{format:"md",chapters:${maximum+1},state:"fresh"},target_language:"fa"};`,ctx);
  const select=element("export-format"), button=element("export-project");
  select.value="epub";
  select.events.change();
  assert.equal(select.value,"");
  assert.equal(button.disabled,true);
  await button.events.click();
  select.value="epub-vazirmatn";
  await button.events.click();
  assert.deepEqual(calls,[]);
  select.value="word-contents";
  select.events.change();
  await button.events.click();
  assert.deepEqual(calls,[["export_project",{projectRoot:"/project/book",format:"word-contents"}]]);
});


test("an absent or visibly changed source blocks new export without removing the selected format or old copies", async () => {
  const calls = [];
  const { ctx, element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    if (command === "export_project") return { format: "docx", relative_path: "new.docx" };
    return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [] };
  });
  const button = element("export-project");
  const format = element("export-format");
  const hint = element("export-readiness");
  format.value = "word-contents";
  for (const [source, action, message] of [
    [null, "import_book", /Import the source book from Project/],
    [{ format: "md", state: "missing" }, "reimport_source", /source copy is missing.*restore.*or reimport/i],
    [{ format: "md", state: "stale" }, "reimport_source", /source copy changed.*restore.*or reimport/i],
  ]) {
    vm.runInContext(`state.snapshot = ${JSON.stringify({ source, next_action: action, exports: [{relative_path:"old.docx"}] })}; updatePublicationControls(true); updateExportCopyCheck();`,ctx);
    assert.equal(button.disabled, true);
    assert.match(hint.textContent, message);
    assert.equal(format.value, "word-contents");
    assert.equal(element("verify-export-copies").disabled,false);
    await button.events.click(); // native keyboard events also cannot enqueue impossible work
  }
  assert.deepEqual(calls, []);
  vm.runInContext('state.snapshot = { source: { format: "md", state: "fresh" }, next_action: "export" }; updatePublicationControls(true);', ctx);
  assert.equal(button.disabled,false);
  assert.equal(hint.textContent,"");
  await button.events.click();
  assert.deepEqual(calls[0],["export_project",{projectRoot:"/project/book",format:"word-contents"}]);
});


test("Verify source holds a known mismatch through refresh until verified again", async () => {
  const calls = [];
  let result = "stale";
  const { ctx, element } = harness(async (command, args) => {
    calls.push([command,args.projectRoot]);
    if (command === "verify_source") {
      if (result === "error") throw Error("synthetic read failure");
      return result;
    }
    assert.fail("Unexpected " + command);
  });
  const switchSnapshot = `state.snapshot = { source:{format:"md",state:"fresh", fingerprint:"ab", original_filename:"book.md"}, next_action:"export" }; updatePublicationControls(true);`;
  vm.runInContext(switchSnapshot,ctx);
  const check=element("verify-source");
  const button=element("export-project");
  element("export-format").value="word-contents";
  await check.events.click();
  assert.match(element("source-verification-status").textContent,/does not match the imported file/i);
  assert.equal(button.disabled,true);
  vm.runInContext(switchSnapshot,ctx);
  await button.events.click();
  assert.equal(button.disabled,true);
  assert.match(element("export-readiness").textContent,/check it again/i);
  result="error";
  await check.events.click();
  assert.equal(button.disabled,true);
  assert.match(element("source-verification-status").textContent,/could not verify/i);
  result="fresh";
  await check.events.click();
  assert.equal(button.disabled,false);
  assert.equal(element("export-format").value,"word-contents");
  assert.match(element("source-verification-status").textContent,/matched the imported file/i);
  assert.deepEqual(calls,Array(3).fill(["verify_source","/project/book"]));
});

test("in-flight source verification is announced without disabling keyboard focus or dispatching twice", async () => {
  let finish;
  const calls = [];
  const { ctx, element } = harness((command, args) => {
    calls.push([command, args.projectRoot]);
    return new Promise((resolve) => { finish = resolve; });
  });
  const button = element("verify-source");
  vm.runInContext('updatePublicationControls(true);', ctx);
  assert.equal(button.disabled, true);
  vm.runInContext('state.snapshot = { source:{format:"md",state:"fresh",fingerprint:"abc",original_filename:"sample.md"} }; updatePublicationControls(true);', ctx);
  assert.equal(button.disabled, false);
  const pending = button.events.click();
  assert.equal(button.disabled, false);
  assert.equal(button.attrs["aria-disabled"], "true");
  assert.match(element("source-verification-status").textContent, /checking/i);
  await button.events.click();
  assert.deepEqual(calls, [["verify_source", "/project/book"]]);
  finish("fresh");
  await pending;
  assert.equal(button.disabled, false);
  assert.equal(button.attrs["aria-disabled"], "false");
  assert.match(element("source-verification-status").textContent, /matched/i);
});

test("a late source verification cannot block a reopened project or new import", async () => {
  const requests=[];
  const { ctx, element } = harness((command,args) => {
    assert.equal(command,"verify_source");
    return new Promise(resolve=>requests.push([args.projectRoot,resolve]));
  });
  element("export-format").value="docx";
  const start = () => element("verify-source").events.click();
  const ticket = 'state.snapshot = { source:{format:"md",state:"fresh", fingerprint:"ab", original_filename:"book.md"}, next_action:"export" }; updatePublicationControls(true);';
  vm.runInContext(ticket,ctx);
  const late=start();
  assert.match(element("source-verification-status").textContent,/Checking/i);
  await start();
  assert.equal(requests.length,1);
  vm.runInContext('state.projectSelectionEpoch++;'+ticket,ctx);
  const now=start();
  assert.equal(requests.length,2);
  requests[0][1]("stale");
  await late;
  assert.match(element("source-verification-status").textContent,/Checking/i);
  assert.equal(element("export-project").disabled,false);
  requests[1][1]("fresh");
  await now;
  assert.match(element("source-verification-status").textContent,/matched/i);
  assert.equal(element("export-project").disabled,false);
});

test("oversized Markdown EPUB offers an explicit DOCX choice without rewriting the book", async () => {
  const calls = [];
  let rejection = { code: "markdown_epub_chapter_too_long", message: "Chapter too long" };
  const { ctx, element } = harness(async (command, args) => {
    calls.push([command,args.format]);
    throw rejection;
  });
  const button = element("export-project"), format = element("export-format");
  const fallback = element("export-use-docx"), status = element("export-recovery-status");
  fallback.hidden = true; // Matches the initially hidden HTML button.
  let focus = 0;
  button.focus = () => { focus += 1; };
  vm.runInContext('state.snapshot={source:{format:"markdown"},translation:{target_language:"fa"}};',ctx);
  format.value = "epub-vazirmatn";
  format.events.change();
  assert.equal(fallback.hidden,true);
  await button.events.click();
  assert.equal(fallback.hidden,false);
  assert.match(status.textContent,/one chapter is too long.*No new EPUB was saved/i);
  assert.equal(format.value,"epub-vazirmatn");
  fallback.events.click();
  assert.equal(format.value,"docx");
  assert.equal(focus,1);
  assert.equal(fallback.hidden,true);
  assert.equal(status.textContent,"");
  assert.deepEqual(calls,[["export_project","epub-vazirmatn"]]);
  format.value = "epub";
  await button.events.click();
  assert.equal(fallback.hidden,false);
  vm.runInContext("state.projectSelectionEpoch++; updatePublicationControls(true);",ctx);
  assert.equal(fallback.hidden,true);
  assert.equal(status.textContent,"");
  fallback.events.click();
  assert.equal(format.value,"epub");
  rejection = {code:"export_unavailable",message:"Chapter too long"};
  await button.events.click();
  assert.equal(fallback.hidden,true,"unrelated errors never offer this recovery");
});
