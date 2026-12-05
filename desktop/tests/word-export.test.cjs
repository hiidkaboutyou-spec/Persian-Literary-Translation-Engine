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
  assert.match(markup, /<option value="docx">DOCX<\/option>\s*<option value="word-contents">[^<]+<\/option>\s*<option value="epub">/);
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
  const { element, markup } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    if (command === "open_project") return { name: "Book", status: "translated", review: { total: 0, pending: 0 }, canon: { characters: 0, glossary_entries: 0 }, warnings: [] };
    return { format: "epub", relative_path: "manuscript-vazirmatn.epub" };
  });
  assert.match(markup, /<option value="epub">[^<]+<\/option>\s*<option value="epub-vazirmatn">[^<]+plain TXT source only/);
  element("export-format").value = "epub-vazirmatn";
  await element("export-project").events.click();
  assert.deepEqual(calls[0], ["export_project", { projectRoot: "/project/book", format: "epub-vazirmatn" }]);
  assert.equal(element("export-result").textContent, "manuscript-vazirmatn.epub");
  assert.match(element("notice").textContent, /Vazirmatn/);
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
