"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function deferred() {
  let resolve, reject;
  const promise = new Promise((ok, no) => { resolve = ok; reject = no; });
  return { promise, resolve, reject };
}

function snapshot(name, progress = null, title = name) {
  return {
    name, status: "translated", next_action: "edit", target_language: "fa",
    source: { title: name }, review: { total: 0, pending: 0 },
    canon: { characters: 0, glossary_entries: 0 }, translation: progress,
    publication_metadata: {
      basis: { project_id: name, imported_at: name, source_fingerprint: name, revision: 1 },
      title, author: name, inherited_title: name,
    },
  };
}

function setup(invoke) {
  const ui = path.join(__dirname, "../ui/app.js");
  const nodes = new Map(), intervals = new Map();
  let intervalId = 0;
  const element = (id) => {
    if (!nodes.has(id)) nodes.set(id, {
      events: {}, textContent: "", value: "", placeholder: "", disabled: false, style: {},
      addEventListener(event, callback) { this.events[event] = callback; },
      append() {}, replaceChildren() {},
    });
    return nodes.get(id);
  };
  const ctx = vm.createContext({
    document: { getElementById: element, createElement: element, querySelectorAll: () => [] },
    window: {
      __TAURI__: { core: { invoke } }, clearTimeout() {}, setTimeout() {},
      setInterval(fn) { intervals.set(++intervalId, fn); return intervalId; },
      clearInterval(id) { intervals.delete(id); },
    },
  });
  vm.runInContext(fs.readFileSync(ui, "utf8"), ctx);
  const click = (id) => element(id).events.click();
  const select = (name, data) => vm.runInContext(
    `state.projectRoot = ${JSON.stringify(name)}; state.projectSelectionEpoch++; renderSnapshot(${JSON.stringify(data)});`, ctx,
  );
  return { click, element, select, intervals };
}

test("late analysis from another book cannot replace the selected book or its publishing details", async () => {
  const old = deferred(), roots = [];
  const h = setup((command, data) => {
    if (command === "analyze_project") { roots.push(data.projectRoot); return old.promise; }
    if (command === "pick_project_folder") return "/book-b";
    if (command === "open_project") return snapshot("Book B", null, "کتاب دوم");
    throw new Error(command);
  });
  h.select("/book-a", snapshot("Book A", null, "کتاب نخست"));
  const waiting = h.click("run-analysis");
  await h.click("pick-open-root");
  old.resolve(snapshot("Book A after analysis", null, "عنوان کتاب نخست"));
  await waiting;
  assert.deepEqual(roots, ["/book-a"]);
  assert.equal(h.element("current-project").textContent, "Book B");
  assert.equal(h.element("publication-title").value, "کتاب دوم");
  assert.equal(h.element("notice").textContent, "Project opened.");
});

test("reopening the same folder still rejects a late source picker or verify result", async () => {
  const oldPick = deferred(), oldVerify = deferred();
  let checks = 0;
  const h = setup((command) => {
    if (command === "pick_source_file") return oldPick.promise;
    if (command === "verify_source") {
      return ++checks === 1 ? oldVerify.promise : Promise.resolve("fresh");
    }
    if (command === "pick_project_folder") return "/book-a";
    if (command === "open_project") return snapshot("Reopened A");
    throw new Error(command);
  });
  h.select("/book-a", snapshot("Old A"));
  const picking = h.click("pick-import-source"), verifying = h.click("verify-source");
  await h.click("pick-open-root");
  oldPick.resolve("/private/old-source.txt");
  oldVerify.reject(new Error("Earlier source could not be verified."));
  await Promise.all([picking, verifying]);
  assert.equal(h.element("source-path").textContent, "No file selected");
  assert.equal(h.element("import-source").disabled, true);
  assert.equal(h.element("notice").textContent, "Project opened.");
  await h.click("verify-source");
  assert.equal(h.element("notice").textContent, "Source verification: fresh");
});

test("late translation and its poll cannot mislabel the current project's progress", async () => {
  const run = deferred(), polled = deferred();
  const requests = [];
  const h = setup((command, data) => {
    requests.push([command, data?.projectRoot ?? null]);
    if (command === "start_translation") return run.promise;
    if (command === "get_progress") return polled.promise;
    if (command === "pick_project_folder") return "/book-b";
    if (command === "open_project") return snapshot("Book B");
    throw new Error(command);
  });
  h.select("/book-a", snapshot("Book A", { state: "running", percent: 0.4, completed_chapters: 2, total_chapters: 5 }));
  const waiting = h.click("start-translation");
  assert.equal(h.intervals.size, 1);
  const poll = [...h.intervals.values()][0];
  const pendingPoll = poll();
  await h.click("pick-open-root");
  assert.equal(h.element("progress-label").textContent, "Not started");
  await poll();
  run.resolve({ state: "completed", percent: 1, completed_chapters: 5, total_chapters: 5 });
  polled.resolve({ state: "running", percent: 0.6, completed_chapters: 3, total_chapters: 5 });
  await Promise.all([waiting, pendingPoll]);
  assert.equal(h.intervals.size, 0);
  assert.equal(h.element("progress-label").textContent, "Not started");
  assert.equal(h.element("progress-bar").style.width, "0%");
  assert.equal(h.element("notice").textContent, "Project opened.");
  assert.deepEqual(requests, [
    ["start_translation", "/book-a"], ["get_progress", "/book-a"],
    ["pick_project_folder", null], ["open_project", "/book-b"],
  ]);
});

test("an accepted source import invalidates in-flight old snapshots in the same folder", async () => {
  const old = deferred();
  const h = setup((command) => {
    if (command === "open_project") return old.promise;
    if (command === "pick_source_file") return "/new-source.txt";
    if (command === "import_book") return snapshot("New source", null, "عنوان جدید");
    throw new Error(command);
  });
  h.select("/book-a", snapshot("Old source"));
  const refreshing = h.click("refresh-project");
  await h.click("pick-import-source");
  await h.click("import-source");
  old.resolve(snapshot("Old source", null, "عنوان قدیم"));
  await refreshing;
  assert.equal(h.element("current-project").textContent, "New source");
  assert.equal(h.element("publication-title").value, "عنوان جدید");
});

test("the selected book still receives completion and old polling cannot roll it back", async () => {
  const running = deferred(), waitingPoll = deferred();
  const result = { state: "completed", percent: 1, completed_chapters: 3, total_chapters: 3 };
  const h = setup((name) => {
    if (name === "start_translation") return running.promise;
    if (name === "get_progress") return waitingPoll.promise;
    if (name === "open_project") return snapshot("Book A", result);
    throw new Error(name);
  });
  h.select("/book-a", snapshot("Book A"));
  const finished = h.click("start-translation");
  const poll = [...h.intervals.values()][0]();
  running.resolve(result);
  await finished;
  waitingPoll.resolve({ state: "running", percent: 0.4, completed_chapters: 1, total_chapters: 3 });
  await poll;
  assert.equal(h.element("progress-label").textContent, "completed · 3/3");
  assert.equal(h.element("notice").textContent, "Translation run completed.");
  assert.equal(h.intervals.size, 0);
});
