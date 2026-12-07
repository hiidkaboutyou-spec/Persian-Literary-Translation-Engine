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
      events: {}, textContent: "", value: "", disabled: false,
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
  assert.equal(button.disabled, true);
  await button.events.click();
  vm.runInContext('state.projectSelectionEpoch += 1; state.snapshot = null;', ctx);
  finish([{ relative_path: "manuscript.docx", state: "verified" }]);
  await first;
  assert.equal(calls, 1);
  assert.equal(button.disabled, true);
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
