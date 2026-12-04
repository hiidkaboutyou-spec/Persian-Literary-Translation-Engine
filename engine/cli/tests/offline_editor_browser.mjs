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
await fs.writeFile(book, `# ${chapterTitle}\n\n${sourceNeedle}\n\nFarhad closed the book in silence.\n`);
const cli = (...args) => execFileSync(bin, ['project', ...args], { encoding: 'utf8' });
cli('create', project, '--name', 'Synthetic <Book> & عبور');
cli('import', project, book);
cli('analyze', project);
cli('translate', project, '--provider', 'echo');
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
  const edit = 'شیرین می‌رود؛ نشانی editor@example.invalid، (۱۲).';
  await evaluate('document.querySelector("#draft").focus(); document.querySelector("#draft").select()');
  await tab('Input.insertText', {text:edit});
  await until(() => evaluate('document.querySelector("#download").disabled'), false);
  await evaluate('const p = document.querySelector("#paragraph"); p.selectedIndex=1; p.dispatchEvent(new Event("change"))');
  assert.equal(await evaluate('document.querySelector("#download").disabled'), false);
  const second = 'فرهاد می‌رود تا نامه‌ای بنویسد.';
  await evaluate('document.querySelector("#draft").focus(); document.querySelector("#draft").select()');
  await tab('Input.insertText', {text:second});
  await evaluate('p.selectedIndex=0; p.dispatchEvent(new Event("change"))');
  assert.equal(await evaluate('document.querySelector("#draft").value'), edit);
  const x = await evaluate('const b=document.querySelector("#download"); b.scrollIntoView({block:"center"}); const r=b.getBoundingClientRect(); r.left+r.width/2');
  const y = await evaluate('r.top+r.height/2');
  await tab('Input.dispatchMouseEvent', {type:'mousePressed',x,y,button:'left',clickCount:1});
  await tab('Input.dispatchMouseEvent', {type:'mouseReleased',x,y,button:'left',clickCount:1});
  const patch = join(download,'book-edits-c1.json');
  await until(async () => !!(await fs.stat(patch).catch(()=>null)), true);
  const packet = JSON.parse(await fs.readFile(patch,'utf8'));
  assert.equal(packet.version, 2);
  assert.deepEqual(packet.edits.map(edit => edit.new_text), [edit,second]);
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
  console.log('Offline Chromium edit/download -> persisted preview and DOCX; narrow/wide UI; zero page network requests');
} finally {
  child.kill();
  await fs.rm(work, {recursive:true,force:true}).catch(()=>{});
}
