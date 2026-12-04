import { execFileSync } from "node:child_process";
import { readFile, realpath, mkdtemp, rm } from "node:fs/promises";
import { extname, join, relative, resolve, sep } from "node:path";
import { tmpdir } from "node:os";
import { setTimeout as sleep } from "node:timers/promises";
import { assess, parseFixture, readPrintBoxes, resolveViewerAsset } from "./contract.mjs";
import { launchChrome } from "./devtools.mjs";
import { assertNoEgress, localFile } from "./local.mjs";

const origin = "https://pdf-probe.test";
const mimetypes = {
  ".html":"text/html", ".mjs":"text/javascript", ".js":"text/javascript",
  ".css":"text/css", ".json":"application/json", ".pdf":"application/pdf",
  ".svg":"image/svg+xml", ".ftl":"text/plain", ".wasm":"application/wasm",
};

function poppler(command, args) {
  return execFileSync(command, args, {
    encoding:"utf8", maxBuffer:4 * 1024 * 1024, timeout:15000,
    env:{...process.env, LANG:"C", LC_ALL:"C"}, stdio:["ignore","pipe","pipe"],
  });
}

function extract(pdf, expectedPages, checkPrintLayout) {
  const info = poppler("pdfinfo", [pdf]);
  const pages = Number(/^Pages:\s*(\d+)$/m.exec(info)?.[1]);
  if (pages !== expectedPages) throw new Error("PDF page count does not match the synthetic fixture");
  const tagged = /^Tagged:\s*yes$/m.test(info);
  const fonts = poppler("pdffonts", [pdf]).split("\n").slice(2).filter(line => line.trim()).map(line => {
    const row = /^(\S+).*?\s+(yes|no)\s+(yes|no)\s+(yes|no)\s+\d+\s+\d+\s*$/.exec(line);
    if (!row) throw new Error("could not verify every PDF font row");
    return {name:row[1], embedded:row[2]==="yes", unicode:row[4]==="yes"};
  });
  const extracted = poppler("pdftotext", ["-layout", "-enc", "UTF-8", pdf, "-"]).split("\f");
  if (extracted.at(-1) === "") extracted.pop();
  const printBoxes = checkPrintLayout
    ? readPrintBoxes(poppler("pdftotext", ["-bbox", "-enc", "UTF-8", pdf, "-"])) : [];
  return {pages, tagged, fonts, extracted, printBoxes};
}

async function waitFor(probe, message) {
  for (let tries = 0; tries < 90; tries++) {
    const value = await probe();
    if (value) return value;
    await sleep(100);
  }
  throw new Error(message);
}

function outlineSize(items) {
  return (items ?? []).reduce((count, item) => count + 1 + outlineSize(item.items), 0);
}

async function captureViewer(executable, bundle, pdf, fixture) {
  const work = await mkdtemp(join(tmpdir(), "book-pdf-gate-"));
  const chrome = launchChrome(executable, join(work, "chrome"));
  try {
    const {targetId} = await chrome.send("Target.createTarget", {url:"about:blank"});
    const {sessionId} = await chrome.send("Target.attachToTarget", {targetId, flatten:true});
    const tab = (method, params) => chrome.send(method, params, sessionId);
    const evalPage = async expression => {
      const {result,exceptionDetails} = await tab("Runtime.evaluate", {
        expression, awaitPromise:true, returnByValue:true,
      });
      if (exceptionDetails) throw new Error("PDF.js could not perform the requested check");
      return result.value;
    };

    await tab("Page.enable");
    await tab("Page.bringToFront");
    await chrome.send("Browser.grantPermissions", {
      origin, permissions:["clipboardReadWrite", "clipboardSanitizedWrite"],
    });

    const served = new Set();
    chrome.on("Fetch.requestPaused", ({requestId,request}) => {
      void (async () => {
        const asset = resolveViewerAsset(origin, request.url, request.method);
        if (asset === null) {
          await tab("Fetch.failRequest", {requestId,errorReason:"BlockedByClient"});
          return;
        }
        let bytes;
        if (asset === "synthetic.pdf") {
          bytes = await readFile(pdf);
        } else {
          const file = await localFile(join(bundle, asset), 12 * 1024 * 1024).catch(() => null);
          // The verified distribution is expected not to contain symlinks.
          if (file && !relative(bundle,file).split(sep).includes("..")) bytes = await readFile(file);
        }
        if (bytes) served.add(asset);
        await tab("Fetch.fulfillRequest", {
          requestId, responseCode:bytes ? 200 : 404,
          responseHeaders:[{
            name:"Content-Type",value:mimetypes[extname(asset)] ?? "application/octet-stream",
          }],
          body:bytes?.toString("base64") ?? "",
        });
      })().catch(()=>{
        void tab("Fetch.failRequest",{requestId,errorReason:"Failed"}).catch(()=>{});
      });
    });
    await tab("Fetch.enable", {patterns:[{urlPattern:"*",requestStage:"Request"}]});
    await tab("Page.navigate", {url:origin + "/web/viewer.html?file=%2Fsynthetic.pdf"});
    const viewerPages = await waitFor(
      () => evalPage("globalThis.PDFViewerApplication?.pdfDocument?.numPages"),
      "the pinned PDF.js viewer did not open the synthetic PDF",
    );
    if (viewerPages !== fixture.pages || !served.has("synthetic.pdf")) {
      throw new Error("unexpected viewer page count or PDF source");
    }

    const outline = await evalPage("PDFViewerApplication.pdfDocument.getOutline()");
    const resolvedOutline = fixture.print_layout ? await evalPage(`(async () => {
      const pdf = PDFViewerApplication.pdfDocument;
      const result = [];
      const visit = async items => {
        for (const {title,dest,items:children} of items ?? []) {
          const target = typeof dest === "string" ? await pdf.getDestination(dest) : dest;
          const ref = target?.[0];
          const page = typeof ref === "number" ? ref + 1 :
            (ref ? (await pdf.getPageIndex(ref)) + 1 : null);
          result.push({title, page});
          await visit(children);
        }
      };
      await visit(await pdf.getOutline());
      return result;
    })()`) : [];
    const clips = [];
    for (let page=1; page<=viewerPages; page++) {
      const layer = `.page[data-page-number="${page}"] .textLayer`;
      await evalPage(`PDFViewerApplication.pdfViewer.currentPageNumber = ${page}`);
      await waitFor(() => evalPage(`Boolean(document.querySelector(${JSON.stringify(layer)} + " span"))`),
        "a synthetic page did not expose a selectable text layer");
      const sentinel = "pdf-clipboard-sentinel-" + page;
      await evalPage(`(async () => {
        await navigator.clipboard.writeText(${JSON.stringify(sentinel)});
        window.trustedCopy = false;
        document.addEventListener("copy", event => { window.trustedCopy = event.isTrusted; },
                                  {once:true, capture:true});
        const source = document.querySelector(${JSON.stringify(layer)});
        const range = document.createRange();
        range.selectNodeContents(source);
        const selection = getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
      })()`);
      await tab("Input.dispatchKeyEvent", {
        type:"rawKeyDown",key:"c",code:"KeyC",modifiers:2,windowsVirtualKeyCode:67,
        nativeVirtualKeyCode:67,commands:["Copy"],
      });
      await tab("Input.dispatchKeyEvent", {
        type:"keyUp",key:"c",code:"KeyC",modifiers:2,windowsVirtualKeyCode:67,
      });
      const clip = await waitFor(
        () => evalPage(`(async () => {
          const text = await navigator.clipboard.readText();
          return text !== ${JSON.stringify(sentinel)} && {trusted:window.trustedCopy === true,text};
        })()`),
        "actual Copy did not replace the clipboard sentinel",
      );
      clips.push(clip);
    }

    const matches = Object.create(null);
    for (const anchor of [...fixture.positive, ...fixture.negative]) {
      await evalPage(`new Promise(resolve => {
        const bus = PDFViewerApplication.eventBus;
        const listener = event => {
          if (event.state === 3) return;
          bus.off("updatefindcontrolstate",listener);
          clearTimeout(timer);
          resolve(true);
        };
        const timer = setTimeout(() => {
          bus.off("updatefindcontrolstate", listener);
          resolve(false);
        }, 5000);
        bus.on("updatefindcontrolstate", listener);
        bus.dispatch("find", {
          source:window, type:"", query:${JSON.stringify(anchor.text)},
          caseSensitive:true, entireWord:false, highlightAll:true,
          findPrevious:false, matchDiacritics:true,
        });
      })`).then(complete => {
        if (!complete) throw new Error("PDF.js find did not resolve");
      });
      matches[anchor.id] = await waitFor(() => evalPage(`(() => {
        const lists = PDFViewerApplication.findController.pageMatches;
        return Array.from({length:${viewerPages}}, (_, i) => lists[i]).every(Array.isArray) &&
          Array.from({length:${viewerPages}}, (_, i) => lists[i].length);
      })()`), "PDF.js did not finish evaluating find on every synthetic page");
    }
    return {clips, matches, outlineCount:outlineSize(outline), resolvedOutline};
  } finally {
    chrome.close();
    await rm(work,{recursive:true,force:true}).catch(()=>{});
  }
}

async function main(args) {
  if (args.length !== 4) {
    throw new Error("expected Chrome executable, verified PDF.js distribution, synthetic PDF, and fixture JSON");
  }
  await assertNoEgress();
  const [chrome, dir, file, manifest] = args;
  const bundle = await realpath(resolve(dir));
  const fixture = parseFixture(JSON.parse(await readFile(await localFile(manifest,128 * 1024),"utf8")));
  const pdf = await localFile(file,24 * 1024 * 1024);
  const report = assess(fixture,{
    ...extract(pdf,fixture.pages,fixture.print_layout !== undefined), ...await captureViewer(chrome,bundle,pdf,fixture),
  });
  console.log(JSON.stringify(report,null,2));
  process.exitCode = report.outcome === "pass" ? 0 : 1;
}

main(process.argv.slice(2)).catch(error => {
  // Avoid relaying raw extraction/fixture/source content from failed commands.
  const reason = (error?.code || error?.name === "SyntaxError") ? "diagnostic input or tool error" : error.message;
  console.error("PDF diagnostic could not complete: " + reason);
  process.exitCode = 2;
});
