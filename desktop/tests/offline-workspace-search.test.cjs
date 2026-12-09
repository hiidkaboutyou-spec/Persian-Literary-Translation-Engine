"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const dir = path.join(__dirname, "../../engine/crates/project-engine/src/application/offline_editor_html");
function workspace(titles) {
  const script = fs.readFileSync(path.join(dir, "workspace.js"), "utf8");
  const opened = [];
  const rows = titles.map((title, index) => ({ hidden: false,
    querySelector(selector) {
      if (selector === "a") return {click: () => opened.push(index + 1)};
      return selector === "span" ? {textContent:`Chapter ${index+1}`} : {textContent:title};
    },
  }));
  const search = { value:"", focused:false, events:{},
    focus() { this.focused = true; },
    addEventListener(name, callback) { this.events[name] = callback; },
  };
  const clear = {hidden:true, events:{}, addEventListener(name, callback) { this.events[name] = callback; } };
  const filter = {hidden:true};
  const status = {textContent:""};
  const elements = { "workspace-chapters-list":{children:rows}, "workspace-search":search,
    "workspace-filter":filter, "workspace-search-result":status, "workspace-clear-search":clear };
  vm.runInNewContext(script,{document:{getElementById:id=>elements[id]}});
  const input = value => { search.value=value; search.events.input(); };
  const key = (key, options = {}) => {
    let prevented = false;
    search.events.keydown?.({key, preventDefault() { prevented = true; }, ...options});
    return prevented;
  };
  return {rows,search,clear,filter,status,input,opened,key};
}

test("workspace long-book search filters case-insensitive titles and keeps Persian half-spaces", () => {
  const titles = Array.from({length:100}, (_,i)=>`Stop ${i+1}`);
  titles[72] = "نیمه‌شب (Blue Cup)";
  const ui = workspace(titles);
  assert.equal(ui.filter.hidden,false);
  ui.input("  BLUE cup ");
  assert.deepEqual(ui.rows.flatMap((row,i)=>row.hidden?[]:[i]),[72]);
  assert.match(ui.status.textContent,/1 of 100 chapters/);
  ui.input("نیمه‌شب");
  assert.deepEqual(ui.rows.flatMap((row,i)=>row.hidden?[]:[i]),[72]);
  ui.input("not present");
  assert.equal(ui.rows.every(row=>row.hidden),true);
  assert.match(ui.status.textContent,/No matching chapters/);
  const event={key:"Escape",isComposing:true,preventDefault(){assert.fail("must not intercept IME");}};
  ui.search.events.keydown(event);
  assert.equal(ui.search.value,"not present");
  ui.search.events.keydown({key:"Escape",isComposing:false,preventDefault(){}});
  assert.equal(ui.search.value,"");
  assert.equal(ui.rows.some(row=>row.hidden),false);
  assert.equal(ui.status.textContent,"");
});

test("small workspaces keep their static chapter list without extra controls", () => {
  const ui=workspace(["First","Second","Third"]);
  assert.equal(ui.filter.hidden,true);
  assert.equal(ui.rows.some(row=>row.hidden),false);
});

test("chapter search tolerates Persian keyboard variants and matches an exact chapter number", () => {
  const titles = Array.from({length:100}, (_,i)=>`Stop ${i+1}`);
  titles[6] = "کتاب نیمه‌شب (Blue Cup)";
  titles[17] = "نسخهٔ ۱۴۰۵";
  const ui = workspace(titles);
  const hits = (query) => {
    ui.input(query);
    return ui.rows.flatMap((row,i)=>row.hidden?[]:[i]);
  };
  for (const q of ["كتاب نيمه شب", "کتاب نیمهشب", "نيمه‌شب", "Blue Cup", "فصل ۷", "Chapter ٧", "۷", "7"]) {
    assert.deepEqual(hits(q),[6],q);
  }
  assert.deepEqual(hits("1405"),[17]);
  assert.deepEqual(hits("BlueCup"),[]); // Joining Persian words must not join Latin words.
  assert.equal(titles[6],"کتاب نیمه‌شب (Blue Cup)");
});

test("Enter opens the only visible chapter after a normalized Persian search", () => {
  const ui = workspace(["A blue cup", "A blue sky", "نیمه‌شب", "The winter garden", "فنجان", "آینه", "سایه", "بهار"]);
  ui.input("نيمه شب");
  assert.deepEqual(ui.rows.flatMap((row, i) => row.hidden ? [] : [i + 1]), [3]);
  assert.equal(ui.key("Enter"), true);
  assert.deepEqual(ui.opened, [3]);
  assert.match(ui.status.textContent, /Press Enter to open/);
});

test("Enter ignores multiple, empty, missing, modified, repeated and composing searches", () => {
  const ui = workspace(["A blue cup", "A blue sky", "نیمه‌شب", "The winter garden", "فنجان", "آینه", "سایه", "بهار"]);
  for (const q of ["", "blue", "missing"]) {
    ui.input(q);
    assert.equal(ui.key("Enter"), false);
  }
  ui.input("فصل ۳");
  for (const key of ["isComposing", "ctrlKey", "metaKey", "altKey", "shiftKey", "repeat", "defaultPrevented"]) {
    assert.equal(ui.key("Enter", { [key]: true }), false);
  }
  assert.equal(ui.key("Enter", { keyCode: 229 }), false);
  assert.equal(ui.key("Escape"), true);
  assert.equal(ui.rows.every(row => !row.hidden), true);
  assert.equal(ui.key("Enter"), false);
  assert.deepEqual(ui.opened, []);
});

test("visible clear control restores the whole chapter list and returns focus to search", () => {
  const ui = workspace(Array.from({length:8}, (_,i)=>`Chapter title ${i+1}`));
  assert.equal(ui.clear.hidden, true);
  ui.input("not present");
  assert.equal(ui.clear.hidden, false);
  assert.equal(ui.rows.every(row=>row.hidden), true);
  ui.clear.events.click();
  assert.equal(ui.search.value, "");
  assert.equal(ui.search.focused, true);
  assert.equal(ui.clear.hidden, true);
  assert.equal(ui.rows.every(row=>!row.hidden), true);
  assert.equal(ui.status.textContent, "");
  assert.deepEqual(ui.opened, []);
});
