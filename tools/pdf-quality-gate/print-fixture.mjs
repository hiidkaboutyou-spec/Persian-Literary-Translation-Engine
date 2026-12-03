import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import { tmpdir } from "node:os";
import { setTimeout as sleep } from "node:timers/promises";
import { launchChrome } from "./devtools.mjs";
import { assertNoEgress, localFile } from "./local.mjs";

const origin = "https://pdf-probe.test";
const fixtureUrl = origin + "/fixture.html";

async function print([executable, path, output, ...extra]) {
  if (!executable || !path || !output || extra.length ||
      !["compact-paperback.html","large-reading.html"].includes(basename(path))) {
    throw new Error("expected Chrome executable, generated profile HTML, and a new PDF file");
  }
  await assertNoEgress();
  const data = await readFile(await localFile(path,4 * 1024 * 1024));
  if (!data.includes('<html lang="fa" dir="rtl">') ||
      !data.includes("آزمون ساختگی کتاب") || !data.includes("editor@example.org")) {
    throw new Error("not the generated synthetic fixture");
  }

  const work = await mkdtemp(join(tmpdir(),"book-print-probe-"));
  const chrome = launchChrome(executable,join(work,"chrome"));
  try {
    const {targetId} = await chrome.send("Target.createTarget",{url:"about:blank"});
    const {sessionId} = await chrome.send("Target.attachToTarget",{targetId,flatten:true});
    const tab = (method,params) => chrome.send(method,params,sessionId);
    chrome.on("Fetch.requestPaused",({requestId,request}) => {
      const result = request.url === fixtureUrl && request.method === "GET"
        ? tab("Fetch.fulfillRequest",{requestId,responseCode:200,responseHeaders:[
          {name:"Content-Type",value:"text/html; charset=utf-8"},
          {name:"Content-Security-Policy", value:"default-src 'none'; script-src 'none'; connect-src 'none'; style-src 'unsafe-inline'; font-src data:; base-uri 'none'; form-action 'none'"},
        ],body:data.toString("base64")})
        : tab("Fetch.failRequest",{requestId,errorReason:"BlockedByClient"});
      void result.catch(()=>{});
    });
    await tab("Fetch.enable",{patterns:[{urlPattern:"*",requestStage:"Request"}]});
    await tab("Page.navigate",{url:fixtureUrl});
    for (let tries=0; tries<90; tries++) {
      const {result} = await tab("Runtime.evaluate",{
        expression:'document.readyState === "complete" && Boolean(document.querySelector("main[data-book-id]"))',
        returnByValue:true,
      });
      if (result.value) break;
      if (tries===89) throw new Error("synthetic HTML did not become ready");
      await sleep(100);
    }
    await tab("Runtime.evaluate",{expression:"document.fonts.ready.then(() => true)",awaitPromise:true});
    const pdf = await tab("Page.printToPDF",{
      preferCSSPageSize:true,printBackground:true,displayHeaderFooter:false,
      generateTaggedPDF:true,generateDocumentOutline:true,
    });
    await writeFile(output,Buffer.from(pdf.data,"base64"),{flag:"wx",mode:0o600});
  } finally {
    chrome.close();
    await rm(work,{recursive:true,force:true}).catch(()=>{});
  }
}

print(process.argv.slice(2)).catch(error => {
  console.error("Synthetic print failed: " + (error?.code ?? error.message));
  process.exitCode = 2;
});
