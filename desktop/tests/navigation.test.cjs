"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function element() {
  const attrs = new Map(), classes = new Set(), events = new Map();
  return {
    attrs, classes, events, dataset: {}, textContent: "", value: "",
    addEventListener(name, callback) { events.set(name, callback); },
    setAttribute(name, val) { attrs.set(name, val); },
    removeAttribute(name) { attrs.delete(name); },
    replaceChildren() {},
    classList: {
      toggle(name, on) { if (on) classes.add(name); else classes.delete(name); },
    },
  };
}

test("only the shown project section is current to assistive navigation", () => {
  const ui = path.join(__dirname, "../ui");
  const lookup = new Map();
  const byId = id => {
    if (!lookup.has(id)) lookup.set(id, element());
    return lookup.get(id);
  };
  const names = ["home", "editor", "workflow"];
  const buttons = names.map(view => Object.assign(element(), { dataset: { view } }));
  const panels = names.map(viewPanel => Object.assign(element(), { dataset: { viewPanel } }));
  assert.match(fs.readFileSync(path.join(ui, "index.html"), "utf8"),
    /<nav id="nav" aria-label="Project sections">[\s\S]*data-view="home" aria-current="page"/);
  const ctx = vm.createContext({
    document: {
      getElementById: byId,
      querySelectorAll: selector => selector === ".nav-item" ? buttons : panels,
    },
    window: { __TAURI__: { core: { invoke() { throw new Error("Navigation must stay local."); } } } },
  });
  vm.runInContext(fs.readFileSync(path.join(ui, "app.js"), "utf8"), ctx);
  for (const index of [1, 2, 0]) {
    buttons[index].events.get("click")();
    assert.deepEqual(buttons.map(b => b.attrs.get("aria-current") ?? null),
      names.map((_, n) => n === index ? "page" : null));
    assert.deepEqual(panels.map(p => p.classes.has("active")), names.map((_, n) => n === index));
  }
});
