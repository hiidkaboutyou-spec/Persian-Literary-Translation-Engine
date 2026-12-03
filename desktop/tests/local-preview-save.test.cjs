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

test("save sends only the captured project and paper profile, and cancellation is silent", async () => {
  const calls = [];
  const { element } = harness(async (command, args) => {
    calls.push([command, JSON.parse(JSON.stringify(args))]);
    return false;
  });
  element("preview-print-profile").value = "large-reading";
  await element("save-book-preview").events.click?.();
  assert.deepEqual(calls, [
    ["save_local_book_preview", { projectRoot: "/project/book", profile: "large-reading" }],
  ]);
  assert.equal(element("notice").textContent, "");
  assert.equal(element("save-book-preview").disabled, false);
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
  await button.events.click?.();
  assert.equal(calls.length, 1);
  vm.runInContext('state.projectRoot = "/other/project";', ctx);
  finish(true);
  await pending;
  assert.equal(element("notice").textContent, "");
  assert.equal(button.disabled, false);
});
