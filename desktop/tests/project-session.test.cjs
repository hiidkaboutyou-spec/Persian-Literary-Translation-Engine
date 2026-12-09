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
  let intervalId = 0, anonymous = 0;
  const element = (id) => {
    if (!nodes.has(id)) nodes.set(id, {
      events: {}, textContent: "", value: id === "export-format" ? "docx" : "", placeholder: "", disabled: false, style: {},
      setAttribute(name, value) { (this.attributes ??= {})[name] = value; },
      addEventListener(event, callback) { this.events[event] = callback; },
      children: [], append(...children) { this.children.push(...children); }, replaceChildren() { this.children = []; },
    });
    return nodes.get(id);
  };
  const ctx = vm.createContext({
    document: { getElementById: element, createElement: () => element("anonymous-" + ++anonymous), querySelectorAll: () => [] },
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
  return { click, element, select, intervals, ctx };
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
  const source = {format:"md", state:"fresh", fingerprint:"ab", original_filename:"book.md"};
  const book = (name) => ({...snapshot(name), source});
  const h = setup((command) => {
    if (command === "pick_source_file") return oldPick.promise;
    if (command === "verify_source") {
      return ++checks === 1 ? oldVerify.promise : Promise.resolve("fresh");
    }
    if (command === "pick_project_folder") return "/book-a";
    if (command === "open_project") return book("Reopened A");
    throw new Error(command);
  });
  h.select("/book-a", book("Old A"));
  const picking = h.click("pick-import-source"), verifying = h.click("verify-source");
  await h.click("pick-open-root");
  oldPick.resolve("/private/old-source.txt");
  oldVerify.reject(new Error("Earlier source could not be verified."));
  await Promise.all([picking, verifying]);
  assert.equal(h.element("source-path").textContent, "No file selected");
  assert.equal(h.element("import-source").disabled, true);
  assert.equal(h.element("notice").textContent, "Project opened.");
  assert.equal(h.element("source-verification-status").textContent, "");
  await h.click("verify-source");
  assert.match(h.element("source-verification-status").textContent, /matched the imported file/);
  assert.equal(checks,2);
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
  assert.equal(h.element("progress-label").textContent, "Completed · 3 of 3 chapters saved");
  assert.equal(h.element("notice").textContent, "Translation run completed.");
  assert.equal(h.intervals.size, 0);
});

test("an older status read cannot clear the previous-copy warning from a saved edit", async () => {
  const request = deferred();
  const old = {...snapshot("Book A"),status:"exported",
    export:{format:"docx",relative_path:"old.docx",exists:true,stale:false}};
  const h = setup(command => {
    assert.equal(command,"open_project");
    return request.promise;
  });
  h.select("/book-a",old);
  const reading = h.click("refresh-project");
  vm.runInContext('markPublicationOlder("/book-a")',h.ctx);
  assert.equal(vm.runInContext("state.snapshot.export.stale",h.ctx),true);
  request.resolve(old);
  await reading;
  assert.equal(vm.runInContext("state.snapshot.export.stale",h.ctx),true);
});

test("a late status error does not replace the message from a newer successful refresh", async () => {
  const older = deferred(), newer = deferred();
  let requests = 0;
  const h = setup(command => {
    assert.equal(command,"open_project");
    return (++requests === 1 ? older : newer).promise;
  });
  h.select("/book-a",snapshot("Book A"));
  const first = h.click("refresh-project"), second = h.click("refresh-project");
  newer.resolve(snapshot("Fresh status"));
  await second;
  older.reject(new Error("Earlier refresh failed."));
  await first;
  assert.equal(h.element("current-project").textContent,"Fresh status");
  assert.doesNotMatch(h.element("notice").textContent,/Earlier refresh failed/);
});

test("a fresh explicit export clears a stale warning, despite an older pending read", async () => {
  const older = deferred(), after = deferred();
  let reads = 0;
  const previous = {...snapshot("Book A"),status:"ready_to_export",
    export:{format:"docx",relative_path:"old.docx",exists:true,stale:true}};
  const current = {...snapshot("Book A"),status:"exported",
    export:{format:"docx",relative_path:"fresh.docx",exists:true,stale:false}};
  const h = setup(command => {
    if (command === "export_project") return current.export;
    assert.equal(command,"open_project");
    return (++reads === 1 ? older : after).promise;
  });
  h.select("/book-a",previous);
  const oldRead = h.click("refresh-project"), exporting = h.click("export-project");
  await new Promise(setImmediate);
  after.resolve(current);
  await exporting;
  older.resolve(previous);
  await oldRead;
  assert.equal(vm.runInContext("state.snapshot.export.stale",h.ctx),false);
  assert.equal(h.element("export-result").textContent,"fresh.docx");
});

test("saved changes also supersede an export-status read, keeping the generated file untouched", async () => {
  const status = deferred();
  const previous = {...snapshot("Book A"),status:"exported",
    export:{format:"docx",relative_path:"old.docx",exists:true,stale:false}};
  const h = setup(command => {
    if (command === "export_project") return previous.export;
    assert.equal(command,"open_project");
    return status.promise;
  });
  h.select("/book-a",previous);
  const exporting = h.click("export-project");
  await new Promise(setImmediate);
  vm.runInContext('markPublicationOlder("/book-a")',h.ctx);
  status.resolve(previous);
  await exporting;
  assert.equal(vm.runInContext("state.snapshot.export.stale",h.ctx),true);
  assert.equal(h.element("export-result").textContent,"");
});

test("failed replacement retains the previous export label; successful replacement clears it", async () => {
  let failing = true;
  const h = setup((command) => {
    if (command === "pick_source_file") return "/source-revision.txt";
    if (command === "import_book") {
      if (failing) throw new Error("Could not import");
      return { ...snapshot("New edition"), status: "imported", next_action: "run_analysis" };
    }
    throw new Error(command);
  });
  h.select("/book-a", snapshot("Published edition"));
  h.element("export-result").textContent = "manuscript.docx";
  await h.click("pick-import-source");
  await h.click("import-source");
  assert.equal(h.element("export-result").textContent, "manuscript.docx");
  assert.equal(h.element("current-project").textContent, "Published edition");
  failing = false;
  await h.click("import-source");
  assert.equal(h.element("current-project").textContent, "New edition");
  assert.equal(h.element("export-result").textContent, "");
});

test("an edit marks the Word and EPUB copies old and refreshing one format does not hide the other", async () => {
  const word = { format: "docx", relative_path: "manuscript.docx", stale: false, exists: true };
  const epub = { format: "epub", relative_path: "manuscript.epub", stale: false, exists: true };
  const h = setup((command) => {
    if (command === "export_project") return word;
    if (command === "open_project") {
      return { ...snapshot("Book"), status: "exported", export: word, exports: [word, { ...epub, stale: true }] };
    }
    throw new Error(command);
  });
  const item = { ...snapshot("Book"), status: "exported", export: epub, exports: [epub, word] };
  h.select("/book", item);
  vm.runInContext('markPublicationOlder("/book")', h.ctx);
  assert.equal(vm.runInContext('state.snapshot.exports.filter(entry => entry.stale).length', h.ctx), 2);
  h.element("export-format").value = "docx";
  await h.click("export-project");
  assert.equal(vm.runInContext('state.snapshot.exports[0].stale', h.ctx), false);
  assert.equal(vm.runInContext('state.snapshot.exports[1].stale', h.ctx), true);
  assert.match(vm.runInContext('publicationSnapshotValue(state.snapshot.exports[1])', h.ctx), /epub.*Previous copy/);
});

test("overview uses clear workflow language while retaining the engine state", () => {
  const ui = setup(() => assert.fail("status display must not dispatch a native action"));
  const state = {
    ...snapshot("کتاب نمونه", { state:"paused", completed_chapters:1, total_chapters:2, percent:0.5 }),
    status:"needs_review", next_action:"review_intelligence",
  };
  ui.select("/book", state);
  assert.equal(ui.element("status-pill").textContent, "Review needed");
  assert.equal(ui.element("progress-label").textContent, "Paused · 1 of 2 chapters saved");
  assert.deepEqual(ui.element("snapshot-grid").children[1].children.map(node => node.textContent),
    ["Next action", "Review literary details"]);
  assert.equal(vm.runInContext("state.snapshot.next_action", ui.ctx), "review_intelligence");
  ui.select("/book", {...state,status:"ready_to_export",next_action:"export"});
  assert.equal(ui.element("status-pill").textContent, "Ready to export");
  ui.select("/book", {...state,status:"exported",next_action:"none"});
  assert.equal(ui.element("status-pill").textContent, "Exported");
});

test("choosing a nonempty create destination leaves the book selected and gives inline recovery", async () => {
  const calls = [];
  let pick = "/documents";
  const h = setup((command, data) => {
    calls.push([command, data?.projectRoot ?? null]);
    if (command === "pick_project_folder") return pick;
    if (command === "create_project") throw { code: "project_create_folder_not_empty" };
    assert.fail(command);
  });
  h.select("/book-a", snapshot("Book A"));
  await h.click("create-project");
  assert.deepEqual(calls, [["pick_project_folder", null], ["create_project", "/documents"]]);
  assert.equal(h.element("current-project").textContent, "Book A");
  assert.match(h.element("project-entry-status").textContent, /Choose or make an empty folder/);
  assert.match(h.element("project-entry-status").textContent, /Open project/);
  assert.doesNotMatch(h.element("notice").textContent, /project_create_folder_not_empty/);
  pick = null;
  await h.click("create-project");
  assert.equal(h.element("project-entry-status").textContent, "");
  assert.equal(calls.length, 3);
});

test("source title follows the manuscript's direction without changing the English label", () => {
  const title = "شب‌های تهران (Volume 2)";
  const h = setup(() => { throw new Error("rendering must not invoke a native operation"); });
  h.select("/synthetic-book", snapshot(title));
  const card = h.element("snapshot-grid").children.find(item => item.children[0]?.textContent === "Source");
  assert.ok(card);
  assert.equal(card.children[0].dir, undefined);
  assert.equal(card.children[1].textContent, title);
  assert.equal(card.children[1].dir, "auto");
});

test("first source picker receives focus only if successful create still owns focus", async () => {
  for (const moveFocus of [false, true]) {
    const created = deferred();
    const h = setup((command) => {
      if (command === "pick_project_folder") return "/synthetic-new";
      if (command === "create_project") return created.promise;
      throw new Error(command);
    });
    const create = h.element("create-project");
    const source = h.element("pick-import-source");
    const elsewhere = h.element("other-control");
    const doc = vm.runInContext("document", h.ctx);
    doc.activeElement = create;
    source.closest = (selector) => selector === ".view.active" ? {} : null;
    source.focus = () => { doc.activeElement = source; };
    const pending = h.click("create-project");
    if (moveFocus) doc.activeElement = elsewhere;
    created.resolve({ ...snapshot("New book"), source: null });
    await pending;
    assert.equal(doc.activeElement, moveFocus ? elsewhere : source);
    assert.equal(h.element("import-source").disabled, true, "focus does not import anything");
  }
});
