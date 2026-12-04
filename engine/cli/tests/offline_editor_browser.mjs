// Optional real-browser contract, with synthetic input only.
// Run using the documented no-egress invocation; Chrome sandbox stays on.
import { spawn, execFileSync } from 'node:child_process';
import fs from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { StringDecoder } from 'node:string_decoder';
import { tmpdir } from 'node:os';
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

const [bin, chrome] = process.argv.slice(2);
if (!bin || !chrome) throw new Error('expected absolute CLI and Chromium executable paths');
const work = await fs.mkdtemp(join(tmpdir(), 'editor-probe-'));
const download = join(work, 'downloads');
await fs.mkdir(download, { mode: 0o700 });
const book = join(work, 'story.md');
const project = join(work, 'project');
const html = join(work, 'editor.html');
const chapterTitle = '<section> Synthetic';
const sourceNeedle = 'Shirin looked at <footnote> & read quietly.';
const cleanNeedle = 'A quiet bridge passed above the garden.';
const clean = Array.from({length: 39}, (_, i) => `The fictional garden held lantern number ${i + 1}.`);
const paragraphs = [sourceNeedle,cleanNeedle,...clean,'Farhad closed the book in silence.'];
const last = String(paragraphs.length-1);
const full = JSON.stringify(paragraphs.map((_, index)=>String(index)));
await fs.writeFile(book, `# ${chapterTitle}\n\n${paragraphs.join('\n\n')}\n`);
const cli = (...args) => execFileSync(bin, ['project', ...args], { encoding: 'utf8' });
cli('create', project, '--name', 'Synthetic <Book> & عبور');
cli('import', project, book);
cli('analyze', project);
cli('translate', project, '--provider', 'echo');
const before = cli('preview-html', project);
cli('editor-html', project, '1', html);
const child = spawn(chrome, [
  '--remote-debugging-pipe', '--disable-dev-shm-usage', '--disable-background-networking',
  '--disable-component-update', '--no-first-run', '--no-default-browser-check',
  '--user-data-dir=' + join(work, 'profile'),
], {
  env: { ...process.env, XDG_CACHE_HOME: join(work, 'cache') },
  stdio: ['ignore', 'ignore', 'inherit', 'pipe', 'pipe'],
});
const promises = new Map(), events = [];
const decoder = new StringDecoder('utf8');
let buffer = '', id = 0;
child.stdio[4].on('data', chunk => {
  buffer += decoder.write(chunk);
  let end;
  while ((end = buffer.indexOf('\0')) >= 0) {
    const m = JSON.parse(buffer.slice(0, end));
    buffer = buffer.slice(end + 1);
    if (m.id) {
      const p = promises.get(m.id);
      if (p) {
        promises.delete(m.id);
        clearTimeout(p.timer);
        m.error ? p.reject(new Error(m.error.message)) : p.resolve(m.result);
      }
    } else events.push(m);
  }
});
function send(method, params={}, sessionId=undefined) {
  return new Promise((resolve, reject) => {
    const code = ++id;
    const timer = setTimeout(() => reject(new Error('timeout ' + method)), 5000);
    promises.set(code, {resolve, reject, timer});
    child.stdio[3].write(JSON.stringify({id: code, method, params, sessionId}) + '\0');
  });
}
try {
  const { targetId } = await send('Target.createTarget', {url:'about:blank'});
  const { sessionId } = await send('Target.attachToTarget', {targetId, flatten:true});
  const tab = (method, params) => send(method, params, sessionId);
  async function evaluate(expression) {
    const data = await tab('Runtime.evaluate', {expression, returnByValue:true});
    assert.equal(data.exceptionDetails, undefined, JSON.stringify(data.exceptionDetails));
    return data.result.value;
  }
  async function until(fn, expected) {
    for (let i=0; i<70; i++) {
      if ((await fn()) === expected) return;
      await sleep(50);
    }
    throw new Error('expected ' + expected);
  }
  await send('Browser.setDownloadBehavior', {behavior:'allow', downloadPath:download, eventsEnabled:true});
  await tab('Page.enable');
  await tab('Network.enable');
  await tab('Log.enable');
  await tab('Emulation.setDeviceMetricsOverride', {width:390,height:844,deviceScaleFactor:1,mobile:true});
  await tab('Page.navigate', {url:pathToFileURL(html).href});
  await until(() => evaluate('Boolean(document.querySelector("#draft") && !document.querySelector("#draft").disabled)'), true);
  assert.equal(await evaluate('document.querySelector("#source").textContent'), sourceNeedle);
  assert.equal(await evaluate('document.querySelector("#book").textContent'), 'Synthetic <Book> & عبور');
  assert.equal(await evaluate('document.querySelector("#draft").dir'), 'rtl');
  assert.equal(await evaluate('document.querySelector("#download").disabled'), true);
  assert.equal(await evaluate('document.documentElement.scrollWidth <= innerWidth'), true);
  assert.equal(await evaluate('document.querySelector("#source").childElementCount'), 0);
  assert.equal(await evaluate('getComputedStyle(document.querySelector(".content")).display'), 'grid');
  const values = () => evaluate('JSON.stringify([...document.querySelector("#paragraph").options].map(option=>option.value))');
  const findText = () => evaluate('document.querySelector("#find-result").textContent');
  const currentValue = () => evaluate('document.querySelector("#paragraph").value');
  async function pick(value) {
    await evaluate(`p.value=${JSON.stringify(value)}; p.dispatchEvent(new Event("change"))`);
  }
  async function type(selector, text) {
    await evaluate(`(() => { const field=document.querySelector(${JSON.stringify(selector)}); field.focus(); field.select(); })()`);
    if (text) await tab('Input.insertText', {text});
    else {
      await tab('Input.dispatchKeyEvent', {type:'keyDown', key:'Backspace', windowsVirtualKeyCode:8});
      await tab('Input.dispatchKeyEvent', {type:'keyUp', key:'Backspace', windowsVirtualKeyCode:8});
    }
  }
  const input = text => type('#draft', text);
  const search = text => type('#find-text', text);
  async function click(selector) {
    const center = JSON.parse(await evaluate(`(() => {
      const button=document.querySelector(${JSON.stringify(selector)});
      button.scrollIntoView({block:"center"});
      const r=button.getBoundingClientRect();
      return JSON.stringify([r.x+r.width/2,r.y+r.height/2]);
    })()`));
    const [x,y]=center;
    await tab('Input.dispatchMouseEvent', {type:'mousePressed',x,y,button:'left',clickCount:1});
    await tab('Input.dispatchMouseEvent', {type:'mouseReleased',x,y,button:'left',clickCount:1});
  }
  await evaluate('const p = document.querySelector("#paragraph"); const probeFilter = document.querySelector("#dirty-only");');
  assert.equal(await evaluate('Boolean(probeFilter?.disabled)'),true);
  assert.equal(await values(),full);
  await search('lantern');
  assert.match(await findText(), /۳۹/);
  assert.equal(await currentValue(), "0", "typing a query never retargets the active editor");
  await tab('Input.dispatchKeyEvent', {type:'keyDown', key:'Enter', windowsVirtualKeyCode:13});
  await tab('Input.dispatchKeyEvent', {type:'keyUp', key:'Enter', windowsVirtualKeyCode:13});
  assert.equal(await currentValue(), "2");
  await click("#find-previous");
  assert.equal(await currentValue(), "40", "previous search wraps to the last match");
  await search('never in this synthetic text');
  assert.match(await findText(), /نتیجه‌ای پیدا نشد/);
  assert.equal(await evaluate('document.querySelector("#find-next").disabled'), true);
  assert.equal(await currentValue(), "40");
  await search('');
  assert.equal(await findText(), "");
  await pick("0");
  assert.equal(await evaluate('document.querySelector("#download").disabled'), true);
  const edit = 'شیرین می‌رود؛ نشانی editor@example.invalid، (۱۲).';
  const second = 'فرهاد می‌رود تا نامه‌ای بنویسد.';
  await input(edit);
  await until(() => evaluate('document.querySelector("#download").disabled'), false);
  assert.equal(await evaluate('probeFilter.disabled'),false);
  assert.match(await evaluate('p.options[0].textContent'),/ویرایش‌شده/);
  await pick(last);
  await input(second);
  await pick("1");
  assert.equal(await evaluate('document.querySelector("#source").textContent'), cleanNeedle);
  await click("#dirty-only");
  assert.equal(await evaluate('probeFilter.checked'),true);
  assert.equal(await values(),JSON.stringify(['0', last]));
  assert.equal(await currentValue(),last);
  assert.equal(await evaluate('document.querySelector("#draft").value'),second);
  await search('می رود');
  assert.match(await findText(), /نتیجه‌ای پیدا نشد/, "search does not erase Persian half-spaces");
  await search('می‌رود');
  assert.match(await findText(), /۲ بند/);
  assert.equal(await currentValue(), last);
  await click("#find-next");
  assert.equal(await currentValue(), "0");
  assert.equal(await evaluate('document.querySelector("#draft").value'),edit);
  await search('lantern');
  assert.match(await findText(), /نتیجه‌ای پیدا نشد/, "draft filter constrains the search");
  await search('');
  await pick("0");
  assert.equal(await evaluate('document.querySelector("#draft").value'),edit);
  await input(sourceNeedle);
  assert.equal(await evaluate('probeFilter.checked'),false, "typing back to saved text must not jump to another paragraph");
  assert.equal(await currentValue(),"0");
  assert.equal(await values(),full);
  assert.equal(await evaluate('document.querySelector("#draft").value'),sourceNeedle);
  await input(edit);
  await click("#dirty-only");
  assert.equal(await values(),JSON.stringify(['0', last]));
  await click("#discard");
  assert.equal(await values(),JSON.stringify([last]));
  assert.equal(await currentValue(),last);
  assert.equal(await evaluate('document.querySelector("#draft").value'),second);
  await click("#discard");
  assert.equal(await evaluate('probeFilter.checked'),false);
  assert.equal(await evaluate('probeFilter.disabled'),true);
  assert.equal(await values(),full);
  assert.equal(await currentValue(),last);
  await input(second);
  await pick("0");
  await input(edit);
  await click("#dirty-only");
  await pick(last);
  assert.equal(await evaluate('document.querySelector("#draft").value'), second);
  assert.equal(await evaluate('document.querySelector("#download").disabled'), false);
  await click("#download");
  const patch = join(download,'book-edits-c1.json');
  await until(async () => !!(await fs.stat(patch).catch(()=>null)), true);
  const snapshot = await evaluate('JSON.parse(document.querySelector("#snapshot").textContent)');
  const packet = JSON.parse(await fs.readFile(patch,'utf8'));
  assert.equal(packet.version, 2);
  assert.deepEqual(packet.edits.map(edit => edit.new_text), [edit,second]);
  assert.deepEqual(packet.edits.map(edit => edit.paragraph_id), [snapshot.paragraphs[0].paragraph_id,snapshot.paragraphs.at(-1).paragraph_id]);
  assert.equal(cli('preview-html', project), before, 'typing, filtering, and downloading must not write the project');
  cli('editor-apply', project, patch);
  const preview = cli('preview-html', project);
  assert.ok(preview.includes('editor@example.invalid'));
  assert.ok(preview.includes('می‌رود'));
  assert.ok(preview.includes(second));
  assert.ok(cli('export',project,'--export-format','docx').includes('exported docx'));
  assert.ok(events.some(e => e.method === 'Browser.downloadProgress' && e.params.state === 'completed'));
  assert.equal(events.filter(e => e.method === 'Network.requestWillBeSent' && /^https?:/.test(e.params.request.url)).length, 0);
  assert.equal(events.filter(e => e.method === 'Log.entryAdded' && e.params.entry.source === 'security').length, 0);
  await tab('Emulation.setDeviceMetricsOverride', {width:1200,height:960,deviceScaleFactor:1,mobile:false});
  assert.equal(await evaluate('getComputedStyle(document.querySelector(".content")).gridTemplateColumns.split(" ").length'),2);
  assert.equal(await evaluate('document.documentElement.scrollWidth <= innerWidth'), true);
  await search('editor@example.invalid');
  assert.match(await findText(), /۱ بند/);
  await click("#find-next");
  assert.equal(await currentValue(), "0");
  assert.equal(await evaluate('document.querySelector("#draft").value'), edit);
  assert.equal(events.filter(e => e.method === 'Network.requestWillBeSent' && /^https?:/.test(e.params.request.url)).length, 0);
  console.log('Offline Chromium exact chapter search + draft navigation (390/1200px), edit/download -> persisted preview and DOCX, zero page network requests');
} finally {
  child.kill();
  await fs.rm(work, {recursive:true,force:true}).catch(()=>{});
}
