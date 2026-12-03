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
  vm.runInContext('state.projectRoot = "/project/a"; renderChapter({ chapter_index: 3, title: "Test", style_profile: "literary", paragraphs: [{paragraph_id: "stable-id", source: "Original", translated: "بازبینی", revisions: [{revision_id: "older-fix"}]}] }, null, "/project/a");', context);
  vm.runInContext("$('editor-chapter-index').value = '9'", context);
  const [, input, save] = nodes.get("paragraph-editor").children[0].children;
  return { context, nodes, input, save };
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
  assert.equal(calls[0].chapterIndex, 3);
  assert.equal(calls[0].projectRoot, "/project/a");
  assert.equal(calls[0].paragraphId, "stable-id");
  assert.equal(calls[0].expectedText, "بازبینی");
  assert.equal(calls[0].expectedRevisionCount, 1);
  assert.equal(calls[0].newText, "ویرایش اول");
  assert.equal(disabledWhileSaving, true);
  await save.events.click();
  assert.equal(calls[1].expectedText, "ویرایش اول");
  assert.equal(calls[1].expectedRevisionCount, 2);
  assert.equal(calls[1].newText, "ویرایش دوم");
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
