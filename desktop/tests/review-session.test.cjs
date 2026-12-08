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

const sample = title => ({
  stale: false,
  artifact: {
    title, chapter_index: 0,
    report: { findings: [{
      id: "shared-id", dimension: "fidelity", severity: "low", summary: title,
      revision_proposal: { suggested_text: "بازبینی می‌شود" }, target_indices: [0],
    }] },
  },
});
const target = { target_id: "stable-target", target: { chapter_index: 0, reasons: ["sample"] } };
const pilot = { audit: { mechanically_export_ready: true }, targets: [target] };
const chapter = { title: "فصل", paragraphs: [{ source: "Source", translated: "نیمه‌شب" }] };

test("switching books removes visible proposals and cannot dispatch an old finding against the new book", async () => {
  const h = harness();
  const load = h.click("load-literary-review");
  h.next("get_literary_review").resolve(sample("Book A only"));
  await load;
  const panel = h.byId("literary-output");
  assert.equal(panel.children[0].textContent, "Book A only");
  const oldAccept = panel.children[2].children.at(-1).events.click;
  await h.click("pick-open-root");
  assert.equal(panel.textContent, "No review loaded.");
  assert.equal(panel.children.length, 0);
  await oldAccept();
  assert.equal(h.pending.length, 0);
});

test("late literary success or failure cannot replace the current review, including a same-root reimport", async () => {
  const h = harness();
  const old = h.click("load-literary-review");
  const first = h.next("get_literary_review");
  const fresh = h.click("load-literary-review");
  h.next("get_literary_review").resolve(sample("Latest request"));
  await fresh;
  first.resolve(sample("Older result"));
  await old;
  assert.equal(h.byId("literary-output").children[0].textContent, "Latest request");
  const stillPending = h.click("load-literary-review");
  const stale = h.next("get_literary_review");
  vm.runInContext('state.sourcePath = "/replacement.txt";', h.ctx);
  await h.click("import-source");
  stale.reject(new Error("Old manuscript failed"));
  await stillPending;
  assert.doesNotMatch(h.byId("notice").textContent, /Old manuscript failed/);
  assert.equal(h.byId("literary-output").textContent, "No review loaded.");
});

test("late pilot summary cannot reintroduce the previous book's target and review note", async () => {
  const h = harness();
  h.byId("pilot-note").value = "یادداشت کتاب پیشین";
  const request = h.click("refresh-pilot-review");
  h.next("get_pilot_review_summary").resolve(pilot);
  await request;
  const row = h.byId("pilot-target-list").children[0];
  const oldInspect = row.children.at(-1).children[0].events.click;
  const late = h.click("refresh-pilot-review");
  const lateCall = h.next("get_pilot_review_summary");
  await h.click("pick-open-root");
  lateCall.resolve(pilot);
  await late;
  assert.equal(h.byId("pilot-target-list").children.length, 0);
  assert.equal(h.byId("pilot-note").value, "");
  await oldInspect();
  assert.equal(h.pending.length, 0);
});

test("in-flight human record stays in its original project and cannot erase a new draft", async () => {
  const h = harness();
  const refresh = h.click("refresh-pilot-review");
  h.next("get_pilot_review_summary").resolve(pilot);
  await refresh;
  const inspect = h.byId("pilot-target-list").children[0].children.at(-1).children[0].events.click();
  h.next("get_translated_chapter").resolve(chapter);
  await inspect;
  h.byId("pilot-note").value = "یادداشت الف";
  const record = h.click("record-pilot-review");
  const write = h.next("record_pilot_review");
  assert.equal(write.args.projectRoot, "/book/a");
  assert.equal(write.args.submission.note, "یادداشت الف");
  await h.click("pick-open-root");
  h.byId("pilot-note").value = "پیش‌نویس کتاب ب";
  write.resolve({});
  await new Promise(setImmediate);
  assert.equal(h.pending.length, 0);
  await record;
  assert.equal(h.byId("pilot-note").value, "پیش‌نویس کتاب ب");
  assert.equal(h.pending.length, 0);
});

test("the newest pilot query wins, and an in-flight write does not clear a newer note", async () => {
  const h = harness();
  const early = h.click("refresh-pilot-review");
  const earlyCall = h.next("get_pilot_review_summary");
  const later = h.click("refresh-pilot-review");
  h.next("get_pilot_review_summary").resolve(pilot);
  await later;
  earlyCall.resolve({ ...pilot, targets: [] });
  await early;
  const inspect = h.byId("pilot-target-list").children[0].children.at(-1).children[0].events.click();
  h.next("get_translated_chapter").resolve(chapter);
  await inspect;
  h.byId("pilot-note").value = "یادداشت ارسالی";
  const record = h.click("record-pilot-review");
  const write = h.next("record_pilot_review");
  await h.click("record-pilot-review");
  assert.equal(h.pending.length, 0);
  h.byId("pilot-note").value = "پیش‌نویس تازه";
  write.resolve({});
  await new Promise(resolve => setImmediate(resolve));
  h.next("get_pilot_review_summary").resolve(pilot);
  await new Promise(resolve => setImmediate(resolve));
  h.next("get_translated_chapter").resolve(chapter);
  await record;
  assert.equal(h.byId("pilot-note").value, "پیش‌نویس تازه");
  assert.match(h.byId("notice").textContent, /Human pilot review recorded/);
});

test("keep editing preserves the current book and its unsaved review decision", async () => {
  const h = harness();
  h.byId("pilot-outcome").value = "needs_revision";
  h.byId("pilot-note").value = "یادداشت ناتمام";
  h.byId("discard-editor-drafts").decision = "keep";
  await h.click("pick-open-root");
  assert.match(h.byId("discard-editor-detail").textContent, /pilot review/);
  assert.equal(vm.runInContext("state.projectRoot", h.ctx), "/book/a");
  assert.equal(h.byId("pilot-note").value, "یادداشت ناتمام");
  assert.equal(h.byId("pilot-outcome").value, "needs_revision");
});

test("accepting a literary edit marks only its own previous export as outdated", async () => {
  const snapshot = '({name:"Current",status:"exported",review:{total:0,pending:0},canon:{characters:0,glossary_entries:0},warnings:[],export:{stale:false}})';
  for (const changeBook of [false,true]) {
    const h = harness();
    vm.runInContext("state.snapshot = "+snapshot, h.ctx);
    const load = h.click("load-literary-review");
    h.next("get_literary_review").resolve(sample("Book A only"));
    await load;
    const accept = h.byId("literary-output").children[2].children.at(-1).events.click();
    const write = h.next("accept_literary_review_revision");
    assert.equal(write.args.projectRoot, "/book/a");
    if (changeBook) {
      await h.click("pick-open-root");
      vm.runInContext("state.snapshot = "+snapshot, h.ctx);
      h.byId("export-result").textContent = "Book B last output";
    }
    write.resolve({});
    await new Promise(setImmediate);
    if (!changeBook) h.next("get_literary_review").resolve({...sample("Book A updated"), stale:true});
    await accept;
    assert.equal(vm.runInContext("state.snapshot.export.stale", h.ctx), !changeBook);
    if (changeBook) assert.equal(h.byId("export-result").textContent, "Book B last output");
    assert.equal(h.pending.length, 0);
  }
});
