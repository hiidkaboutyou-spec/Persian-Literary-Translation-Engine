"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const asset = path.resolve(__dirname,
  "../../engine/crates/project-engine/src/application/offline_editor_html/editor.js");
const editor = fs.readFileSync(asset, "utf8");

function stage(count = 4, models = {}) {
  const snapshot = {
    project_id: "synthetic-project",
    chapter_index: 0,
    project_name: "کتاب",
    title: "فصل",
    paragraphs: Array.from({length:count}, (_, index) => ({
      paragraph_id: `paragraph-${index}`, basis:`${index}`.padStart(64,"0"),
      source:`English ${index}`, translated:`اصل ${index}`, ...models[index],
    })),
  };
  class Element {
    constructor() {
      this.children = [];
      this.events = {};
      this.value = this.textContent = "";
      this.checked = false;
      this.disabled = true;
      this.files = [];
    }
    get options() { return this.children; }
    append(...elements) {
      this.children.push(...elements.flatMap(e => e.fragment ? e.children : [e]));
    }
    addEventListener(event, callback) { this.events[event] = callback; }
    replaceChildren() { this.children = []; }
    focus() {}
  }
  const elements = new Map();
  const byId = id => {
    if (!elements.has(id)) elements.set(id,new Element());
    return elements.get(id);
  };
  byId("snapshot").textContent = JSON.stringify(snapshot);
  const eventHandlers = {};
  const context = vm.createContext({ TextEncoder, TextDecoder, window:{
    addEventListener(event,callback) { eventHandlers[event] = callback; },
  }, document:{
    getElementById:byId, createElement:() => new Element(),
    createDocumentFragment:() => Object.assign(new Element(),{fragment:true}),
  } });
  vm.runInContext(editor,context,{filename:asset});
  const edits = pairs => pairs.map(([i,text]) => ({
    paragraph_id:snapshot.paragraphs[i].paragraph_id,
    basis:snapshot.paragraphs[i].basis, new_text:text,
  }));
  function packet(pairs) {
    return {version:2, project_id:snapshot.project_id, chapter_index:0, edits:edits(pairs)};
  }
  const raw = pairs => JSON.stringify(packet(pairs));
  const captured = () => JSON.parse(vm.runInContext("JSON.stringify(bundle())",context));
  const pending = () => captured().edits;
  const field = byId("restore-file");
  const file = bytes => {
    const payload = typeof bytes === "string" ? new TextEncoder().encode(bytes) : bytes;
    return {size:payload.length, arrayBuffer:async () => payload.buffer};
  };
  const load = async bytes => {
    field.value = "private-name-not-for-UI.json";
    field.files = [file(bytes)];
    await field.events.change();
    assert.equal(field.value,"");
    return byId("restore-status").textContent;
  };
  function edit(index,text) {
    byId("paragraph").value = String(index);
    byId("paragraph").events.change();
    byId("draft").value = text;
    byId("draft").events.input();
  }
  return {byId, packet, raw, captured, pending, file, field, load, edit, edits, eventHandlers};
}

test("restores local packets exactly, keeps disjoint work, and reopens the same packet idempotently", async () => {
  const s = stage();
  s.edit(1,"تغییر محلی");
  const filter = s.byId("dirty-only");
  filter.checked = true;
  filter.events.change();
  const restored = "می‌رود؛\n\n\thttps://example.invalid/a <script>🙂</script>";
  const raw = s.raw([[0,restored],[3,"پایان"]]);
  assert.match(await s.load(raw),/به‌صورت پیش‌نویس باز شد/);
  assert.deepEqual(s.pending(),s.edits([[0,restored],[1,"تغییر محلی"],[3,"پایان"]]));
  assert.equal(s.byId("paragraph").value,"1");
  assert.equal(s.byId("draft").value,"تغییر محلی");
  assert.deepEqual(s.byId("paragraph").options.map(x=>x.value),["0","1","3"]);
  assert.match(await s.load(raw),/از قبل/);
  assert.equal(s.pending().length,3);
  assert.equal(s.byId("download").disabled,false);
  let protectedDraft = false;
  s.eventHandlers.beforeunload({preventDefault() { protectedDraft = true; }});
  assert.equal(protectedDraft,true);
});

test("rejects whole packet on a conflicting draft even after a valid first entry", async () => {
  const s = stage();
  s.edit(2,"نسخهٔ فعلی");
  assert.match(await s.load(s.raw([[0,"بند تازه"],[2,"نسخهٔ دیگر"]])),/فرق دارد/);
  assert.deepEqual(s.pending(),s.edits([[2,"نسخهٔ فعلی"]]));
  assert.equal(s.byId("draft").value,"نسخهٔ فعلی");
});

test("rejects wrong chapter, project, paragraph and saved basis with no partial changes", async () => {
  const s = stage();
  const changes = [
    p => {p.chapter_index = 1;}, p => {p.project_id = "elsewhere";},
    p => {p.edits[1].basis = "different";}, p => {p.edits[1].paragraph_id = "other-id";},
  ];
  for (const change of changes) {
    const packet = s.packet([[0,"first"],[1,"second"]]);
    change(packet);
    assert.match(await s.load(JSON.stringify(packet)),/هم‌خوان نیست/);
    assert.deepEqual(s.pending(),[]);
  }
});

test("rejects noncanonical or malformed packets and invalid exact text without displaying it", async () => {
  const s = stage();
  const secret = "PRIVATE-NOT-FOR-STATUS";
  const raw = s.raw([[0,secret]]);
  const malformed = [
    raw.replace('"version":2','"version":2,"version":2'), ` ${raw}`, `\uFEFF${raw}`,
    s.raw([[1,"right"],[0,"out-of-order"]]), s.raw([[0,"first"],[0,"again"]]),
    s.raw([[0,"line\r\nnext"]]), s.raw([[0,"\u0001text"]]), s.raw([[0,"x\uD800y"]]),
    s.raw([[0,"\u0085\u00A0"]]), s.raw([[0,"اصل 0"]]), s.raw([[0,"x".repeat(262145)]]),
    JSON.stringify({...s.packet([[0,secret]]),unknown:secret}),
  ];
  for (const value of malformed) {
    const status = await s.load(value);
    assert.match(status,/هیچ پیش‌نویسی تغییر نکرد/);
    assert.ok(!status.includes(secret) && !status.includes("private-name"));
    assert.deepEqual(s.pending(),[]);
  }
  assert.match(await s.load(Uint8Array.from([0xc3,0x28])),/خواندن فایل/);
  for (const length of [0,2*1024*1024+1]) {
    assert.match(await s.load(new Uint8Array(length)),/۲ میبی‌بایت/);
    assert.deepEqual(s.pending(),[]);
  }
});

test("bounds the merged packet by count and actual serialized bytes", async () => {
  const a = stage(70);
  a.edit(69,"پیش‌نویس قبلی");
  const many = Array.from({length:64},(_,i)=>[i,"پیش‌نویس"]);
  assert.match(await a.load(a.raw(many)),/از حد مجاز می‌گذرند/);
  assert.deepEqual(a.pending(),a.edits([[69,"پیش‌نویس قبلی"]]));
  const b = stage(10);
  const text = "\t".repeat(180000)+"ن";
  b.edit(9,text);
  const large = b.raw(Array.from({length:5},(_,i)=>[i,text]));
  assert.ok(Buffer.byteLength(large)<2*1024*1024);
  assert.match(await b.load(large),/از حد مجاز می‌گذرند/);
  assert.deepEqual(b.pending(),b.edits([[9,text]]));
});

test("consults current drafts after an asynchronous file read and never overwrites a newer edit", async () => {
  const s = stage();
  let resolve;
  const bytes = s.file(s.raw([[0,"پیش‌نویس در فایل"],[1,"یک متن"]]));
  s.field.files = [{size:bytes.size,arrayBuffer:()=>new Promise(r=>{resolve=r;})}];
  const loading = s.field.events.change();
  assert.equal(s.field.disabled,true);
  s.edit(0,"تازه تایپ شد");
  resolve(await bytes.arrayBuffer());
  await loading;
  assert.equal(s.field.disabled,false);
  assert.match(s.byId("restore-status").textContent,/فرق دارد/);
  assert.deepEqual(s.pending(),s.edits([[0,"تازه تایپ شد"]]));
});

test("records an explicit split without changing prose, validates blank lines, and restores the exact layout", async () => {
  const text = "اول می‌رود.\n\nبعد می‌ماند.";
  const s = stage(4,{0:{translated:text, can_change_publication_split:true}});
  const split = s.byId("split-output");
  assert.equal(split.disabled,false);
  split.checked = true;
  split.events.change();
  assert.equal(s.captured().version,3);
  assert.deepEqual(s.pending(),[{...s.edits([[0,text]])[0],publication_split:true}]);
  s.edit(0,"فقط یک خط");
  assert.equal(s.byId("download").disabled,true);
  s.edit(0,text);
  assert.equal(s.byId("download").disabled,false);
  s.edit(1,"بند دوم");
  assert.equal(split.disabled,true);
  const packet = JSON.stringify(s.captured());
  const reopened = stage(4,{0:{translated:text, can_change_publication_split:true}});
  assert.match(await reopened.load(packet),/به‌صورت پیش‌نویس باز شد/);
  assert.equal(reopened.byId("split-output").checked,true);
  assert.deepEqual(reopened.captured(),s.captured());
  const protectedParagraph = stage(4,{0:{translated:text}});
  assert.match(await protectedParagraph.load(packet),/هیچ پیش‌نویسی تغییر نکرد/);
  assert.deepEqual(protectedParagraph.pending(),[]);
});

test("join is layout-only and text-only drafts still use version 2 from a saved split", async () => {
  const text = "یک.\n\nدو.";
  const s = stage(4,{0:{translated:text, publication_split:true, can_change_publication_split:true}});
  const split = s.byId("split-output");
  assert.equal(split.checked,true);
  s.edit(0,"یک بار.\n\nدو بار.");
  assert.equal(s.captured().version,2);
  assert.equal(Object.hasOwn(s.pending()[0],"publication_split"),false);
  s.edit(0,text);
  assert.deepEqual(s.pending(),[]);
  split.checked = false;
  split.events.change();
  assert.equal(s.captured().version,3);
  assert.deepEqual(s.pending(),[{...s.edits([[0,text]])[0],publication_split:false}]);
});
