"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const asset = path.resolve(__dirname,
  "../../engine/crates/project-engine/src/application/offline_editor_html/editor.js");
const editor = fs.readFileSync(asset, "utf8");

function stage(count = 4, models = {}, heading = null, locale = 'fa', workspace = false) {
  const snapshot = {
    project_id: "synthetic-project",
    chapter_index: 0,
    project_name: "کتاب",
    title: "فصل",
    ...(heading ? {title_edit_basis:heading} : {}),
    paragraphs: Array.from({length:count}, (_, index) => ({
      paragraph_id: `paragraph-${index}`, basis:`${index}`.padStart(64,"0"),
      source:`English ${index}`, translated:`اصل ${index}`, ...models[index],
    })),
  };
  const downloads = [];
  const navigation = [];
  const timers = [];
  const urls = new Map();
  class Element {
    constructor() {
      this.children = [];
      this.events = {};
      this.value = this.textContent = "";
      this.checked = false;
      this.disabled = true;
      this.files = [];
      this.attrs = new Map();
    }
    get options() { return this.children; }
    setAttribute(name,value) { this.attrs.set(name,value); }
    removeAttribute(name) { this.attrs.delete(name); }
    append(...elements) {
      this.children.push(...elements.flatMap(e => e.fragment ? e.children : [e]));
    }
    addEventListener(event, callback) { this.events[event] = callback; }
    replaceChildren() { this.children = []; }
    focus() { this.focused = true; }
    click() { downloads.push({name:this.download,blob:urls.get(this.href)}); }
    remove() {}
  }
  const elements = new Map();
  const byId = id => {
    if (!elements.has(id)) elements.set(id,new Element());
    return elements.get(id);
  };
  if (workspace) {
    byId("workspace-return").href = "file:///synthetic/index.html";
    const dialog = byId("workspace-leave-dialog");
    dialog.open = false;
    dialog.showModal = () => { dialog.open = true; };
    dialog.close = () => { dialog.open = false; dialog.events.close(); };
  }
  byId("source-toggle").setAttribute("aria-expanded", "false");
  byId("snapshot").textContent = JSON.stringify(snapshot);
  const eventHandlers = {};
  const document = {
    documentElement:{lang:locale},
    body:new Element(), getElementById:byId, createElement:() => new Element(),
    createDocumentFragment:() => Object.assign(new Element(),{fragment:true}),
  };
  const context = vm.createContext({ TextEncoder, TextDecoder, Blob, setTimeout(callback) { timers.push(callback); }, URL:{
    createObjectURL(blob) { const url = `blob:synthetic-${urls.size}`; urls.set(url,blob); return url; },
    revokeObjectURL(url) { urls.delete(url); },
  }, window:{
    addEventListener(event,callback) { eventHandlers[event] = callback; },
    location: { assign(url) { navigation.push(url); } },
  }, document });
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
  const loadFiles = async (...files) => {
    field.value = "private-name-not-for-UI.json";
    field.files = files;
    await field.events.change();
    assert.equal(field.value,"");
    return byId("restore-status").textContent;
  };
  const load = bytes => loadFiles(file(bytes));
  function edit(index,text) {
    byId("paragraph").value = String(index);
    byId("paragraph").events.change();
    byId("draft").value = text;
    byId("draft").events.input();
  }
  return {document, byId, packet, raw, captured, pending, file, field, load, loadFiles, edit, edits, eventHandlers, downloads, navigation, timers};
}

test("draft-file loading restores lost keyboard focus without moving focus back from another control", async () => {
  const ui = stage(4, {}, null, "en");
  const file = ui.file(ui.raw([[0, "پیش‌نویس"]]));
  ui.field.focus = () => { ui.document.activeElement = ui.field; };
  async function restoreWithFocus(during, expected) {
    let finish;
    ui.field.focus();
    const pending = ui.loadFiles({...file, arrayBuffer: () => new Promise(resolve => { finish = resolve; })});
    assert.equal(ui.field.disabled, true);
    assert.equal(ui.byId("restore-status").textContent, "Opening draft files…");
    ui.document.activeElement = during;
    finish(await file.arrayBuffer());
    await pending;
    assert.equal(ui.field.disabled, false);
    assert.equal(ui.document.activeElement, expected);
    assert.equal(ui.byId("draft").value, "پیش‌نویس");
  }
  await restoreWithFocus(ui.document.body, ui.field);
  await restoreWithFocus(ui.byId("paragraph"), ui.byId("paragraph"));
});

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

test("exports and restores an exact title plus layout and paragraph edits in one v4 packet", async () => {
  const basis = "b".repeat(64);
  const a = stage(4,{0:{can_change_publication_split:true}},basis);
  const title = a.byId("title-draft");
  assert.equal(title.disabled,false);
  title.value = "سرآغاز؛ نامِ می‌رود";
  title.events.input();
  assert.equal(a.captured().version,4);
  assert.deepEqual(a.captured().title,{basis,new_title:title.value});
  assert.deepEqual(a.pending(),[]);
  assert.equal(a.byId("download").disabled,false);
  a.edit(0,"خط اول.\n\nخط دوم.");
  const split = a.byId("split-output");
  split.checked = true;
  split.events.change();
  a.edit(2,"پیش‌نویس متن");
  assert.equal(a.captured().version,4);
  assert.equal(a.pending()[0].publication_split,true);
  const b = stage(4,{0:{can_change_publication_split:true}},basis);
  b.edit(3,"پیش‌نویس مستقل");
  assert.match(await b.load(JSON.stringify(a.captured())),/عنوان و .* پیش‌نویس باز شد/);
  assert.equal(b.byId("title-draft").value,title.value);
  assert.equal(b.pending().length,3);
  assert.equal(b.captured().title.new_title,title.value);
  const stale = stage(4,{0:{can_change_publication_split:true}},"c".repeat(64));
  assert.match(await stale.load(JSON.stringify(a.captured())),/هم‌خوان نیست/);
  assert.equal(stale.byId("title-draft").value,"فصل");
  assert.deepEqual(stale.pending(),[]);
});

test("title-only works without any prose and protects the unsaved title on close", async () => {
  const basis = "d".repeat(64);
  const a = stage(0,{},basis);
  const title = a.byId("title-draft");
  title.value = "نوبتِ تازه";
  title.events.input();
  assert.equal(a.byId("download").disabled,false);
  let blocked = false;
  a.eventHandlers.beforeunload({preventDefault() { blocked = true; }});
  assert.equal(blocked,true);
  const b = stage(0,{},basis);
  assert.match(await b.load(JSON.stringify(a.captured())),/عنوان فصل به‌صورت پیش‌نویس/);
  assert.equal(b.byId("title-draft").value,title.value);
  title.value = "\u0007";
  title.events.input();
  assert.equal(a.byId("download").disabled,true);
  title.value = "فصل";
  title.events.input();
  assert.equal(a.captured().version,2);
  assert.equal(a.byId("download").disabled,true);
});

test("a single title or paragraph clash blocks mixed restoration with no partial application", async () => {
  const basis = "e".repeat(64);
  const incoming = stage(3,{},basis);
  const input = incoming.byId("title-draft");
  input.value = "عنوان دیگر";
  input.events.input();
  incoming.edit(0,"یک متن");
  const branch = stage(3,{},basis);
  const own = branch.byId("title-draft");
  own.value = "عنوان باز";
  own.events.input();
  assert.match(await branch.load(JSON.stringify(incoming.captured())),/فرق دارد/);
  assert.deepEqual(branch.pending(),[]);
  assert.equal(own.value,"عنوان باز");
  const clash = stage(3,{},basis);
  clash.edit(0,"متن من");
  assert.match(await clash.load(JSON.stringify(incoming.captured())),/فرق دارد/);
  assert.equal(clash.byId("title-draft").value,"فصل");
  assert.deepEqual(clash.pending(),clash.edits([[0,"متن من"]]));
});

test("overlap exposes a deliberate focus jump without changing the selected draft or importing any edits", async () => {
  const s = stage();
  s.edit(1,"بند در حال نگارش");
  s.edit(2,"بند در تعارض");
  s.byId("dirty-only").checked = true;
  s.byId("dirty-only").events.change();
  s.byId("paragraph").value = "1";
  s.byId("paragraph").events.change();
  assert.match(await s.load(s.raw([[0,"تغییر دیگر"],[2,"متن مغایر"]])),/فرق دارد/);
  const jump = s.byId("restore-conflict-target");
  assert.equal(jump.hidden,false);
  assert.match(jump.textContent,/۳/);
  assert.equal(s.byId("draft").value,"بند در حال نگارش");
  jump.events.click();
  assert.equal(s.byId("paragraph").value,"2");
  assert.equal(s.byId("draft").value,"بند در تعارض");
  assert.equal(s.byId("draft").focused,true);
  assert.deepEqual(s.pending(),s.edits([[1,"بند در حال نگارش"],[2,"بند در تعارض"]]));
  s.edit(2,"دوباره تایپ شد");
  assert.equal(jump.hidden,true);
});

test("a bad or stale entry later in a packet takes precedence over an apparent conflict", async () => {
  const s = stage();
  s.edit(0,"تعارض محلی");
  const packet = s.packet([[0,"متن فایل"],[1,"بند بعد"]]);
  packet.edits[1].basis = "different";
  assert.match(await s.load(JSON.stringify(packet)),/هم‌خوان نیست/);
  const jump = s.byId("restore-conflict-target");
  assert.equal(jump.hidden,true);
  assert.equal(jump.textContent,"");
  assert.deepEqual(s.pending(),s.edits([[0,"تعارض محلی"]]));
});

test("a title clash makes the local title focusable without silently discarding prose", async () => {
  const s = stage(3,{},"a".repeat(64));
  const field = s.byId("title-draft");
  field.value = "عنوانِ من";
  field.events.input();
  s.edit(1,"بند من");
  const original = s.captured();
  const heading = {...original,title:{...original.title,new_title:"عنوانِ فایل"}};
  assert.match(await s.load(JSON.stringify(heading)),/فرق دارد/);
  const jump = s.byId("restore-conflict-target");
  assert.match(jump.textContent,/عنوان فصل/);
  jump.events.click();
  assert.equal(field.focused,true);
  assert.deepEqual(s.captured(),original);
});

test("download availability follows escaped UTF-8 JSON bytes at the exact packet boundary", async () => {
  const s = stage(9, {0:{can_change_publication_split:true}}, "heading-basis");
  const title = s.byId("title-draft");
  title.value = 'فصل "نیم‌فاصله" 🙂';
  title.events.input();
  s.edit(0,"آغاز\n\nپایان");
  s.byId("split-output").checked=true;
  s.byId("split-output").events.change();
  // Each input paragraph is well below 256 KiB. A JSON escape uses two
  // bytes even though the original tab or quote occupies only one byte.
  const escaped = '\t"\\'.repeat(49_000);
  for(let i=1;i<=7;i++) s.edit(i,"می‌رود "+escaped);
  s.edit(8,"متن");
  const packetSize = () => Buffer.byteLength(JSON.stringify(s.captured()));
  const limit = 2*1024*1024;
  const filler = "a".repeat(limit-packetSize());
  s.edit(8,"متن"+filler);
  assert.equal(packetSize(),limit);
  assert.equal(s.byId("download").disabled,false);
  const recoverable = JSON.stringify(s.captured());
  s.edit(8,"متن"+filler+"b");
  assert.equal(packetSize(),limit+1);
  assert.equal(s.byId("download").disabled,true);
  assert.match(s.byId("status").textContent,/۲ میبی‌بایت/);
  s.edit(8,"متن"+filler);
  assert.equal(s.byId("download").disabled,false);
  assert.equal(JSON.stringify(s.captured()),recoverable);

  const restore = stage(9,{0:{can_change_publication_split:true}},"heading-basis");
  assert.match(await restore.load(recoverable),/به‌صورت پیش‌نویس/);
  assert.equal(restore.byId("download").disabled,false);
  assert.deepEqual(restore.captured(),s.captured());
});

test("independent title and paragraph downloads preserve all pending work, including an invalid neighbor", async () => {
  const s=stage(4,{0:{can_change_publication_split:true}},"heading-basis");
  const title=s.byId("title-draft");
  title.value='عنوانِ نیم‌فاصله "آزمون"';
  title.events.input();
  s.edit(0,"بخش اول\n\nبخش دوم");
  s.byId("split-output").checked=true;
  s.byId("split-output").events.change();
  s.edit(1,"\t");
  assert.equal(s.byId("download").disabled,true);
  assert.equal(s.byId("download-paragraph").disabled,true);
  assert.equal(s.byId("download-title").disabled,false);
  s.byId("download-paragraph").events.click();
  assert.equal(s.downloads.length,0);
  s.byId("download-title").events.click();
  const t=s.downloads[0];
  assert.equal(t.name,"book-edits-c1-title.json");
  assert.deepEqual(JSON.parse(await t.blob.text()), {...s.captured(),edits:[]});
  s.byId("paragraph").value="0";
  s.byId("paragraph").events.change();
  assert.equal(s.byId("download-paragraph").disabled,false);
  const before=s.captured();
  s.byId("download-paragraph").events.click();
  const p=s.downloads[1];
  assert.equal(p.name,"book-edits-c1-p1.json");
  const sub=JSON.parse(await p.blob.text());
  assert.equal(sub.version,3);
  assert.equal(Object.hasOwn(sub,"title"),false);
  assert.deepEqual(sub.edits,[before.edits[0]]);
  assert.equal(s.byId("download").disabled,true);
  assert.deepEqual(s.captured(),before);
  let warn=false;
  s.eventHandlers.beforeunload({preventDefault(){warn=true;}});
  assert.equal(warn,true);
  const fresh=stage(4,{0:{can_change_publication_split:true}},"heading-basis");
  assert.match(await fresh.load(await p.blob.text()),/به‌صورت پیش‌نویس/);
  assert.match(await fresh.load(await t.blob.text()),/به‌صورت پیش‌نویس/);
  assert.equal(fresh.captured().title.new_title,title.value);
  assert.deepEqual(fresh.captured().edits,sub.edits);
  title.value="";
  title.events.input();
  assert.equal(s.byId("download-title").disabled,true);
  assert.equal(s.byId("download-paragraph").disabled,false);
});

test("jumps to the first invalid draft without retargeting until requested or losing other drafts", () => {
  const s = stage(5, {0:{can_change_publication_split:true}}, "a".repeat(64));
  const picker = s.byId("paragraph");
  const title = s.byId("title-draft");
  const fix = s.byId("fix-draft");
  const save = s.byId("download");
  const status = s.byId("status");
  s.edit(4,"‌می‌رود");
  s.edit(3," ");
  s.edit(2,"\t");
  s.edit(0,"یک بند بدون جداکننده");
  const split=s.byId("split-output");
  split.checked=true;
  split.events.change();
  title.value="";
  title.events.input();
  const filter=s.byId("dirty-only");
  filter.checked=true;
  filter.events.change();
  const initial=s.captured();
  assert.equal(picker.value,"0");
  assert.match(fix.textContent,/عنوان/);
  assert.equal(save.disabled,true);
  fix.events.click();
  assert.equal(title.focused,true);
  assert.equal(picker.value,"0");
  assert.deepEqual(s.captured(),initial);
  title.value="عنوان درست";
  title.events.input();
  assert.match(status.textContent,/بند ۳/);
  assert.equal(picker.value,"0");
  fix.events.click();
  assert.equal(picker.value,"2");
  assert.equal(s.byId("draft").focused,true);
  assert.equal(filter.checked,true);
  s.edit(2,"بند سوم");
  assert.match(fix.textContent,/بند ۴/);
  fix.events.click();
  assert.equal(picker.value,"3");
  s.edit(3,"بند چهارم");
  assert.match(status.textContent,/بند ۱/);
  fix.events.click();
  assert.equal(picker.value,"0");
  s.edit(0,"پارهٔ اول\n\nپارهٔ دوم");
  assert.equal(fix.hidden,true);
  assert.equal(save.disabled,false);
  assert.equal(s.pending().at(-1).new_text,"‌می‌رود");
  assert.equal(s.downloads.length,0);
});

test("opens several packets atomically, in canonical download order, with identical overlaps counted once", async () => {
  const s = stage(5, {0:{can_change_publication_split:true}}, "a".repeat(64));
  s.edit(4,"کارِ قبلی");
  const filter=s.byId("dirty-only");
  filter.checked=true;
  filter.events.change();
  const third=s.raw([[2,"می‌رود https://example.invalid/"]]);
  const heading=JSON.stringify({version:4,project_id:"synthetic-project",chapter_index:0,
    title:{basis:"a".repeat(64),new_title:"عنوانِ تازه"},edits:[]});
  const split=JSON.stringify({...s.packet([[0,"جزء اول\n\nجزء دوم"]]),version:3,
    edits:[{...s.edits([[0,"جزء اول\n\nجزء دوم"]])[0],publication_split:true}]});
  assert.match(await s.loadFiles(...[third,heading,split,third].map(s.file)),/عنوان و ۲ بند/);
  assert.equal(s.byId("paragraph").value,"4");
  assert.equal(filter.checked,true);
  assert.equal(s.byId("draft").value,"کارِ قبلی");
  assert.deepEqual(s.captured(),{version:4,project_id:"synthetic-project",chapter_index:0,
    title:{basis:"a".repeat(64),new_title:"عنوانِ تازه"},
    edits:[JSON.parse(split).edits[0],...s.edits([[2,"می‌رود https://example.invalid/"],[4,"کارِ قبلی"]])]});
  assert.match(await s.loadFiles(...[heading,split].map(s.file)),/فایل‌ها از قبل/);
});

test("rejects all selected drafts on a later invalid, unreadable, stale or overlapping file", async () => {
  const s=stage();
  s.edit(3,"کار قبلی");
  const start=s.captured();
  const first=s.file(s.raw([[0,"تازه"]]));
  const stale=s.packet([[1,"تازه‌تر"]]);
  stale.edits[0].basis="stale";
  for (const [last,message] of [
    [s.file("{"),/همین ویرایشگر|دانلودشده/],
    [s.file(JSON.stringify(stale)),/هم‌خوان نیست/],
    [s.file(Uint8Array.from([0xc3,0x28])),/خواندن فایل/],
    [{size:3,arrayBuffer:async()=>new Uint8Array(2).buffer},/خواندن فایل/],
    [s.file(s.raw([[0,"تغییر دیگر"]])),/بند ۱ دو تغییر متفاوت/],
  ]) {
    assert.match(await s.loadFiles(first,last),message);
    assert.deepEqual(s.captured(),start);
    assert.equal(s.byId("paragraph").value,"3");
    assert.equal(s.byId("restore-conflict-target").hidden,true);
    assert.equal(s.field.disabled,false);
  }
  assert.match(await s.loadFiles(first,s.file(s.raw([[3,"تغییرِ متعارض"]]))),/پیش‌نویس‌های باز فرق دارد/);
  assert.equal(s.byId("restore-conflict-target").hidden,false);
  assert.deepEqual(s.captured(),start);
});

test("rejects unbounded selection before reading and compares files to edits made while they were reading", async () => {
  const s=stage(70);
  const never={size:100,arrayBuffer:async()=>assert.fail("read beyond cap")};
  assert.match(await s.loadFiles(...Array(65).fill(never)),/۶۴ فایل/);
  assert.match(await s.loadFiles(...Array(3).fill({...never,size:2*1024*1024})),/۴ میبی‌بایت/);
  const files=[s.file(s.raw(Array.from({length:60},(_,i)=>[i,"بند"]))),
    s.file(s.raw(Array.from({length:5},(_,i)=>[60+i,"بند"])))];
  assert.match(await s.loadFiles(...files),/روی‌هم از حد مجاز/);
  assert.deepEqual(s.pending(),[]);
  const full=s.file(s.raw([[0,"نمونه"],[1,"بند تازه"]]));
  let read;
  const pending=s.loadFiles({...full,arrayBuffer:()=>new Promise(r=>{read=r;})});
  assert.equal(s.field.disabled,true);
  s.edit(1,"تغییر تازه‌ای که هنوز باز است");
  read(await full.arrayBuffer());
  assert.match(await pending,/پیش‌نویس‌های باز فرق دارد/);
  assert.deepEqual(s.pending(),s.edits([[1,"تغییر تازه‌ای که هنوز باز است"]]));
});

test("reports batch errors by selection number without revealing local names or staging edits", async () => {
  const s = stage(5, {}, "a".repeat(64));
  s.edit(4,"کار محلی");
  const start=s.captured();
  const secretName="PRIVATE-FILE-WITH-PERSON-NAME.json";
  const make=raw=>({...s.file(raw),name:secretName});
  const two=make(s.raw([[1,"بند دوم"]]));
  const title=raw=>make(JSON.stringify({version:4,project_id:"synthetic-project",chapter_index:0,
    title:{basis:"a".repeat(64),new_title:raw},edits:[]}));
  const wrong=s.packet([[0,"متن دیگر"]]);wrong.chapter_index=42;
  const cases=[
    [[two,make("{")],/^فایل ۲:.*دانلودشده/],
    [[two,make(JSON.stringify(wrong))],/^فایل ۲:.*هم‌خوان نیست/],
    [[two,make(new Uint8Array(0))],/^فایل ۲:.*۲ میبی‌بایت/],
    [[two,make(Uint8Array.from([0xc3,0x28]))],/^فایل ۲:.*خواندن فایل/],
    [[two,title("قبلی"),title("قبلی"),title("بعدی")],/فایل‌های ۲ و ۴ برای عنوان فصل/],
    [[title("عنوان"),two,two,make(s.raw([[1,"متعارض"]]))],/فایل‌های ۲ و ۴ برای بند ۲/],
    [[two,make(s.raw([[4,"متعارض"]]))],/^فایل ۲:.*پیش‌نویس‌های باز فرق دارد/],
  ];
  for (const [files, pattern] of cases) {
    const message=await s.loadFiles(...files);
    assert.match(message,pattern);
    assert.ok(!message.includes(secretName));
    assert.deepEqual(s.captured(),start);
  }
  assert.equal(s.byId("restore-conflict-target").hidden,false);
  assert.equal(s.byId("paragraph").value,"4");
  assert.equal(s.field.disabled,false);
});

test("associates field-local errors without relying on the global first error or clearing drafts", () => {
  const s=stage(3,{0:{can_change_publication_split:true}},"a".repeat(64));
  const title=s.byId("title-draft");
  const prose=s.byId("draft");
  const split=s.byId("split-output");
  const issue=id=>s.byId(id+"-field-error");
  title.value="";
  title.events.input();
  s.edit(0," ");
  assert.match(s.byId("status").textContent,/عنوان/);
  assert.equal(title.attrs.get("aria-invalid"),"true");
  assert.equal(prose.attrs.get("aria-invalid"),"true");
  assert.match(issue("draft").textContent,/خالی/);
  assert.equal(issue("split").hidden,true);
  s.edit(0,"یک بخش");
  split.checked=true;
  split.events.change();
  assert.equal(prose.attrs.get("aria-invalid"),"true");
  assert.equal(split.attrs.get("aria-invalid"),"true");
  assert.match(issue("draft").textContent,/سطر خالی/);
  assert.equal(issue("draft").textContent,issue("split").textContent);
  s.edit(1,"پیش‌نویسِ دیگر");
  assert.equal(prose.attrs.has("aria-invalid"),false);
  assert.equal(issue("draft").hidden,true);
  assert.equal(title.attrs.get("aria-invalid"),"true");
  const p=s.byId("paragraph");
  p.value="0";
  p.events.change();
  assert.equal(prose.attrs.get("aria-invalid"),"true");
  s.edit(0,"بخش یک\n\nبخش دو");
  title.value="عنوانِ تازه";
  title.events.input();
  assert.equal(title.attrs.has("aria-invalid"),false);
  assert.equal(split.attrs.has("aria-invalid"),false);
  assert.equal(prose.attrs.has("aria-invalid"),false);
  assert.equal(issue("draft").hidden,true);
  assert.equal(s.captured().edits.length,2);
});

test("a title cannot contain a Unicode line or paragraph separator, including in an imported batch", async () => {
  const basis = "c".repeat(64);
  const s = stage(3, {}, basis);
  const title = s.byId("title-draft");
  s.edit(0, "این بند\u2028عمداً چندسطره است.");
  const original = s.pending();
  for (const code of ["\u2028", "\u2029"]) {
    const broken = "عنوان" + code + "دوم";
    title.value = broken;
    title.events.input();
    assert.equal(title.attrs.get("aria-invalid"), "true");
    assert.equal(s.byId("download").disabled, true);
    assert.equal(s.byId("download-title").disabled, true);
    assert.equal(s.byId("download-paragraph").disabled, false);
    assert.match(await s.load(JSON.stringify({
      version:4, project_id:"synthetic-project", chapter_index:0,
      title:{basis,new_title:broken}, edits:[],
    })), /هیچ پیش‌نویسی تغییر نکرد/);
    assert.equal(title.value, broken);
    assert.deepEqual(s.pending(), original);
  }
  title.value = "عنوانِ نیم‌فاصله‌دار؛ ۲۰۲۶";
  title.events.input();
  assert.equal(title.attrs.has("aria-invalid"), false);
  assert.equal(s.captured().title.new_title, title.value);
  assert.deepEqual(s.pending(), original);
});

test("English controls report the next action without changing Persian transfer bytes", async () => {
  const basis = "a".repeat(64);
  const title = "عنوانِ نیم‌فاصله‌دار";
  const text = "او می‌رود؛ test@example.invalid بعد از نیم‌روز.";
  const en = stage(3, {}, basis, "en");
  const fa = stage(3, {}, basis, "fa");
  for (const screen of [en, fa]) {
    const field = screen.byId("title-draft");
    field.value = title;
    field.events.input();
    screen.edit(0, text);
  }
  assert.equal(en.byId("paragraph").options[0].textContent, "Paragraph 1 (edited)");
  assert.match(en.byId("status").textContent, /Not saved to the project/);
  assert.deepEqual(en.captured(), fa.captured());
  const clean = stage(3, {}, basis, "en");
  const json = JSON.stringify(en.captured());
  assert.match(await clean.loadFiles(clean.file(json), clean.file("{")), /File 2: .*No drafts changed/);
  assert.deepEqual(clean.pending(), []);
  assert.match(await clean.load(json), /The project has not changed/);
  assert.deepEqual(clean.captured(), en.captured());
  clean.edit(0, "");
  assert.equal(clean.byId("draft-field-error").textContent, "Enter some text for this paragraph.");
});

test("workspace navigation protects drafts while keeping real local link behavior", () => {
  const s = stage(4, {}, null, "en", true);
  const a = s.byId("workspace-return");
  const dialog = s.byId("workspace-leave-dialog");
  const click = (props = {}) => {
    const event = {button:0, defaultPrevented:false, preventDefault() { this.defaultPrevented = true; }, ...props};
    a.events.click(event);
    return event.defaultPrevented;
  };
  const nativeWarning = () => {
    let prompted = false;
    s.eventHandlers.beforeunload({preventDefault() { prompted = true; }});
    return prompted;
  };
  assert.equal(click(), false);
  assert.equal(dialog.open, false);
  s.edit(0, "پیش‌نویس");
  assert.equal(click({ctrlKey:true}), false);
  assert.equal(click({button:1}), false);
  assert.equal(click(), true);
  assert.equal(dialog.open, true);
  s.byId("workspace-keep-editing").events.click();
  assert.equal(dialog.open, false);
  assert.equal(a.focused, true);
  assert.deepEqual(s.pending(), s.edits([[0, "پیش‌نویس"]]));
  assert.equal(nativeWarning(), true);
  assert.equal(click(), true);
  s.byId("workspace-leave-chapter").events.click();
  assert.deepEqual(s.navigation, ["file:///synthetic/index.html"]);
  assert.equal(nativeWarning(), false, "confirmed navigation consumes one native warning");
  assert.equal(nativeWarning(), true);
  assert.equal(click(), true);
  s.byId("workspace-leave-chapter").events.click();
  s.timers.at(-1)();
  assert.equal(nativeWarning(), true, "failed navigation rearms the native warning");
});

test("the source disclosure preserves the Persian edit and selected paragraph in both locales", () => {
  for (const locale of ["en", "fa"]) {
    const s = stage(3, {}, null, locale);
    const toggle = s.byId("source-toggle");
    const panel = s.byId("source-panel");
    const text = "نسخهٔ دوم را در فصل ۳ می‌خوانم (Chapter 3).";
    s.edit(1, text);
    assert.equal(toggle.attrs.get("aria-expanded"), "false");
    assert.equal(panel.attrs.has("data-collapsed"), true);
    toggle.events.click();
    assert.equal(toggle.attrs.get("aria-expanded"), "true");
    assert.equal(panel.attrs.has("data-collapsed"), false);
    assert.equal(s.byId("source").textContent, "English 1");
    assert.equal(s.byId("paragraph").value, "1");
    toggle.events.click();
    assert.equal(toggle.attrs.get("aria-expanded"), "false");
    assert.equal(s.byId("draft").value, text);
    assert.deepEqual(s.pending(), s.edits([[1, text]]));
  }
});

test("the paragraph editor explains source markers only for the selected marked paragraph", () => {
  for (const locale of ["en", "fa"]) {
    const s = stage(4, {
      0: {source:"She kept the <m1>old promise</m1>."},
      1: {source:"Ordinary source, a < b."},
      2: {source:"A reference <r2/>"},
      3: {source:'A legacy <keep id="name">Name</keep>.'},
    }, null, locale);
    const editor = s.byId("draft"), picker = s.byId("paragraph"), help = s.byId("marker-help");
    for (const [index, visible] of [ [0,true], [1,false], [2,true], [3,true], [0,true] ]) {
      picker.value = String(index);
      picker.events.change();
      assert.equal(help.hidden, !visible);
      assert.equal(editor.attrs.get("aria-describedby"), visible ? "draft-field-error marker-help" : "draft-field-error");
      assert.equal(editor.value, `اصل ${index}`);
    }
  }
});
test("restore errors distinguish book, chapter and revision without revealing file details", async () => {
  for (const locale of ["en", "fa"]) {
    const s = stage(3, {}, null, locale);
    const valid = s.raw([[0,"پیش‌نویس"]]);
    const mutations = [
      [packet => { packet.project_id="internal-other-project"; }, /different book.*browser workspace|هم‌خوان نیست.*فضای مرورگر/],
      [packet => { packet.chapter_index=2; }, /different chapter.*offline editor|هم‌خوان نیست.*ویرایشگر آفلاین/],
      [packet => { packet.edits[0].basis="f".repeat(64); }, /saved revision.*Keep the file.*current chapter|نسخهٔ ذخیره‌شده.*فایل را نگه دارید/],
    ];
    for (const [mutate,message] of mutations) {
      const wrong = JSON.parse(valid);
      mutate(wrong);
      const status = await s.loadFiles(s.file(valid), s.file(JSON.stringify(wrong)));
      assert.match(status,message);
      assert.match(status,/^File 2:|^فایل ۲:/);
      assert.doesNotMatch(status,/internal-other-project|private-name-not-for-UI|پیش‌نویس(?=\s*$)|f{64}/);
      assert.equal(s.pending().length,0);
    }
  }
});

test("the leave dialog downloads the exact draft but does not close, discard or leave", async () => {
  const ui = stage(4, {}, "heading-basis", "en", true);
  ui.edit(2, "باد نیمه‌شب وزید.");
  const title = ui.byId("title-draft");
  title.value = "فصل سوم";
  title.events.input();
  const back = ui.byId("workspace-return");
  back.events.click({button:0, preventDefault() {}});
  const dialog = ui.byId("workspace-leave-dialog");
  const download = ui.byId("workspace-download-edits");
  assert.equal(dialog.open, true);
  assert.equal(download.disabled, false);
  download.events.click();
  assert.equal(ui.downloads.length, 1);
  assert.deepEqual(JSON.parse(await ui.downloads[0].blob.text()), ui.captured());
  assert.match(ui.byId("workspace-download-status").textContent, /Download requested.*check your downloads/i);
  assert.equal(dialog.open, true);
  assert.deepEqual(ui.navigation, []);
  assert.equal(ui.pending().length, 1);
  let guarded = false;
  ui.eventHandlers.beforeunload({preventDefault() { guarded = true; }});
  assert.equal(guarded, true);
});

test("the leave dialog preserves an invalid draft and explains why full download is unavailable", () => {
  const ui = stage(2, {}, null, "en", true);
  ui.edit(0, "");
  const back = ui.byId("workspace-return");
  back.events.click({button:0, preventDefault() {}});
  const download = ui.byId("workspace-download-edits");
  assert.equal(download.disabled, true);
  assert.match(ui.byId("workspace-download-status").textContent, /Keep editing.*download/i);
  download.events.click();
  assert.equal(ui.downloads.length, 0);
  assert.equal(ui.byId("draft").value, "");
  assert.equal(ui.byId("workspace-leave-dialog").open, true);
  assert.deepEqual(ui.navigation, []);
});

test("source review cues flag likely copied-page formatting without changing text or drafts", () => {
  const sources=[
    "Small Signals | 17 The pilot-tested reminder changed the volun‐ teers’ routine. [1] They returned because",
    "Small Signals | 18 the new meeting started before their shift. [1] The city hall trial ran for two weeks.",
    "The pilot-tested reminder arrived before the meeting. Chapter 17 stays.",
    "A title | 55 is part of this source. An isolated label is not a pattern.",
  ];
  const models=Object.fromEntries(sources.map((source,i)=>[i,{source}]));
  const s=stage(4,models,null,"en");
  const hint=s.byId("source-copy-hint");
  assert.match(hint.textContent,/word split at a line break/i);
  assert.match(hint.textContent,/repeated page header/i);
  assert.equal(s.byId("source").textContent,sources[0]);
  assert.deepEqual(s.pending(),[]);
  const pick=s.byId("paragraph");
  const show=i=>{pick.value=String(i);pick.events.change();};
  show(1);
  assert.match(hint.textContent,/repeated page header/i);
  assert.doesNotMatch(hint.textContent,/word split/i);
  for(const i of [2,3]){
    show(i);
    assert.equal(hint.textContent,"");
    assert.equal(s.byId("source").textContent,sources[i]);
  }
  const fa=stage(4,models,null,"fa");
  assert.match(fa.byId("source-copy-hint").textContent,/شکست سطر/);
});
