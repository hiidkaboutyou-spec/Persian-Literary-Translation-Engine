"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function element() {
  let content = "";
  return {
    children: [], events: {}, style: {}, value: "", disabled: false,
    get textContent() { return content; },
    set textContent(value) { content = value; this.children = []; },
    append(...children) { this.children.push(...children); },
    replaceChildren(...children) { this.textContent = ""; this.children = children; },
    setAttribute(name, value) { (this.attributes ??= {})[name] = value; },
    addEventListener(event, callback) { this.events[event] = callback; },
    showModal() { this.returnValue = this.decision || "discard"; this.events.close(); },
  };
}

function harness() {
  const ui = path.join(__dirname, "../ui");
  const nodes = new Map(), pending = [];
  const byId = (id) => {
    if (!nodes.has(id)) nodes.set(id, element());
    return nodes.get(id);
  };
  const ctx = vm.createContext({
    document: { getElementById: byId, createElement: element, querySelectorAll: () => [] },
    window: {
      __TAURI__: { core: { invoke(command, args) {
        if (command === "pick_project_folder") return "/book/b";
        if (command === "open_project" || command === "import_book") return {
          name: "Book B", status: "translated", review: { total: 0, pending: 0 },
          canon: { characters: 0, glossary_entries: 0 }, warnings: [],
        };
        return new Promise((resolve, reject) => pending.push({ command, args, resolve, reject }));
      } } }, clearTimeout() {}, setTimeout() {},
    },
  });
  vm.runInContext(fs.readFileSync(path.join(ui, "app.js"), "utf8"), ctx);
  vm.runInContext('state.projectRoot = "/book/a";', ctx);
  const click = id => byId(id).events.click();
  const next = command => {
    const call = pending.shift();
    assert.equal(call?.command, command);
    return call;
  };
  return { byId, click, next, pending, ctx };
}

test("switching books removes the previous intelligence decision and disables its old handler", async () => {
  const h = harness();
  const read = h.click("refresh-review");
  h.next("list_review_items").resolve([{id:"same-id",subject:"Book A only",status:"pending",kind:"entity",revision:1,evidence_count:0}]);
  await read;
  const list = h.byId("review-list");
  const oldApprove = list.children[0].children.at(-1).children[0].events.click;
  await h.click("pick-open-root");
  const write = oldApprove();
  assert.equal(h.pending.length, 0, "an old control must not dispatch a decision into another book");
  await write;
  assert.equal(list.children.length, 0, "previous-book items must not remain visible");
});

test("late history response cannot reveal an older book after navigation", async () => {
  const h = harness();
  const read = h.click("refresh-history");
  const late = h.next("project_history");
  await h.click("pick-open-root");
  late.resolve([{event:"Book A private history",detail:"A only",timestamp:"2026-12-04"}]);
  await read;
  assert.equal(h.byId("history-list").children.length, 0);
});

test("a previous book's canon profile cannot populate a new book's edit form", async () => {
  const h = harness();
  const read = h.click("refresh-characters");
  h.next("list_characters").resolve([{name:"Book A character",voice_notes:"A only",personality_notes:"A only"}]);
  await read;
  const oldSelect = h.byId("character-list").children[0].events.click;
  await h.click("pick-open-root");
  oldSelect();
  assert.equal(h.byId("character-name").value, "");
});

test("latest review filter wins, even while the older response succeeds", async () => {
  const h = harness();
  const old = h.click("refresh-review");
  const early = h.next("list_review_items");
  h.byId("review-status-filter").value = "approved";
  const recent = h.byId("review-status-filter").events.change();
  const latest = h.next("list_review_items");
  assert.equal(latest.args.statusFilter, "approved");
  latest.resolve([{id:"fresh",subject:"Latest only",status:"approved",kind:"entity",revision:2,evidence_count:0}]);
  await recent;
  early.resolve([{id:"old",subject:"Old only",status:"pending",kind:"entity",revision:1,evidence_count:0}]);
  await old;
  assert.equal(h.byId("review-list").children[0].children[0].textContent, "Latest only");
});

test("cancel keeps an edited glossary entry; confirmed successful navigation clears it", async () => {
  const h = harness();
  const request = h.click("refresh-glossary");
  h.next("list_glossary_entries").resolve([{source_term:"Harbor",preferred_translation:"بندر",context:"A only"}]);
  await request;
  await h.byId("glossary-list").children[0].events.click();
  h.byId("glossary-target").value = "لنگرگاه";
  h.byId("discard-editor-drafts").decision = "keep";
  await h.click("pick-open-root");
  assert.match(h.byId("discard-editor-detail").textContent, /canon/);
  assert.equal(h.byId("glossary-target").value, "لنگرگاه");
  assert.equal(vm.runInContext("state.projectRoot", h.ctx), "/book/a");
  h.byId("discard-editor-drafts").decision = "discard";
  await h.click("pick-open-root");
  assert.equal(vm.runInContext("state.projectRoot", h.ctx), "/book/b");
  assert.equal(h.byId("glossary-target").value, "");
});

test("a submitted canon write stays with A and does not erase the next book's draft", async () => {
  const h = harness();
  h.byId("character-name").value = "Book A character";
  const save = h.click("save-character");
  const write = h.next("upsert_character");
  assert.equal(write.args.projectRoot, "/book/a");
  await h.click("pick-open-root");
  h.byId("character-name").value = "Book B draft";
  write.resolve({});
  await save;
  assert.equal(h.byId("character-name").value, "Book B draft");
  assert.equal(h.pending.length, 0);
});

test("same-root source replacement retires in-flight local review responses", async () => {
  const h = harness();
  const history = h.click("refresh-history");
  const late = h.next("project_history");
  vm.runInContext('state.sourcePath = "/replacement.txt";', h.ctx);
  await h.click("import-source");
  assert.equal(vm.runInContext("state.projectRoot", h.ctx), "/book/a");
  late.reject(new Error("Old history unavailable"));
  await history;
  assert.doesNotMatch(h.byId("notice").textContent, /Old history unavailable/);
  assert.equal(h.byId("history-list").children.length, 0);
});
