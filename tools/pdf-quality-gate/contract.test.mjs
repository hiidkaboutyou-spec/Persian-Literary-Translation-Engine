import test from "node:test";
import assert from "node:assert/strict";
import { assess, parseFixture, readPrintBoxes, resolveViewerAsset } from "./contract.mjs";

const fixture = {
  version: 1,
  kind: "synthetic",
  id: "two-pages",
  pages: 2,
  outline_minimum: 2,
  fonts: ["Vazirmatn-NL-Regular"],
  positive: [
    { id: "half-space", page: 1, text: "می‌رود" },
    { id: "marks", page: 2, text: "مُحَمَّد" },
  ],
  negative: [{ id: "missing", text: "never-match-3901" }],
};
const proof = {
  pages: 2,
  tagged: true,
  outlineCount: 2,
  fonts: [ {name:"AAAAAA+Vazirmatn-NL-Regular", embedded:true, unicode:true} ],
  clips: [ {trusted:true, text:"به باغ می‌رود."}, {trusted:true, text:"مُحَمَّد در باغ است."} ],
  extracted: ["به باغ می‌رود.","مُحَمَّد در باغ است."],
  matches: {"half-space":[1,0], marks:[0,1], missing:[0,0]},
};

test("passes only when exact anchors agree across true copy, page Find, and an independent extractor", () => {
  const shape = parseFixture(fixture);
  assert.equal(assess(shape,proof).outcome,"pass");
  const missingJoiner = {...proof, clips:[{trusted:true,text:"به باغ میرود."},proof.clips[1]]};
  assert.deepEqual(assess(shape,missingJoiner).failures,[{id:"half-space",checks:["copy"]}]);
  const wrongPage = {...proof, matches:{...proof.matches,marks:[1,0]}};
  assert.deepEqual(assess(shape,wrongPage).failures,[{id:"marks",checks:["find"]}]);
  assert.equal(assess(shape,{...proof,extracted:[proof.extracted[0],"محمّد"]}).outcome,"blocked");
});

test("accepts only directed format controls from layout extraction, never normalizing actual browser copy", () => {
  const layout = {...proof, extracted:["به باغ \u202bمی‌رود\u202c.","مُحَمَّد در باغ است."]};
  assert.equal(assess(fixture,layout).outcome, "pass");
  const movedMark = {...proof, clips:[proof.clips[0],{trusted:true,text:"ُمَحَّمد در باغ است."}]};
  assert.equal(assess(fixture,movedMark).outcome,"blocked");
});

test("absence, trust and structure are gates, not informational notes", () => {
  const wrong = {...proof, tagged:false, outlineCount:1,
    fonts:[{...proof.fonts[0], embedded:false}],
    clips:[{trusted:false,text:"به باغ می‌رود. never-match-3901"},proof.clips[1]],
    matches:{...proof.matches,missing:[0,1]}};
  const result = assess(fixture,wrong);
  assert.equal(result.outcome,"blocked");
  assert.deepEqual(result.structure,{pageCount:true,tagged:false,outline:false,fonts:false,trustedCopy:false});
  assert.ok(result.failures.some(x=>x.id==="missing" && x.checks.includes("find")));
  assert.ok(!JSON.stringify(result).includes("never-match-3901"));
});

test("rejects non-synthetic, duplicate, contradictory and unbounded fixtures", () => {
  for (const bad of [
    {...fixture,kind:"user-book"},
    {...fixture,pages:0},
    {...fixture,positive:[...fixture.positive,fixture.positive[0]]},
    {...fixture,negative:[{id:"contradiction",text:"می‌رود"}]},
    {...fixture,positive:[{id:"bad",page:3,text:"nowhere"}]},
    {...fixture,positive:[{id:"bad",page:1,text:"\u0000"}]},
  ]) assert.throws(()=>parseFixture(bad));
});

test("viewer requests are limited to first party PDF.js assets and one fixed synthetic PDF", () => {
  const origin="https://pdf-probe.test";
  assert.equal(resolveViewerAsset(origin,origin+"/web/viewer.html", "GET"),"web/viewer.html");
  assert.equal(resolveViewerAsset(origin,origin+"/synthetic.pdf?x", "GET"),"synthetic.pdf");
  assert.equal(resolveViewerAsset(origin,"https://other.invalid/build/pdf.mjs","GET"),null);
  for(const path of ["/other/env","/web/../ENV","/web/%2E%2E%2FENV","/web/%5C../ENV","/web//encoded"]) {
    assert.equal(resolveViewerAsset(origin,origin+path,"GET"),null,path);
  }
  assert.equal(resolveViewerAsset(origin,origin+"/web/viewer.html","POST"),null);
});

test("print-book checks paper, bottom-center Persian folios, and actual outline destinations", () => {
  const shape = parseFixture({...fixture, print_layout: {
    width_pt:420, height_pt:595, outline:[{title:"کتاب",page:1},{title:"Chapter 1",page:2}],
  }});
  const xml = `<page width="420.0" height="594.96">
    <word xMin="202" yMin="180" xMax="218" yMax="190">۱</word>
  </page><page width="420.0" height="594.96">
    <word xMin="208" yMin="560" xMax="212" yMax="579">۲</word>
    <word xMin="368" yMin="560" xMax="372" yMax="579">۲</word>
  </page>`;
  const printBoxes = readPrintBoxes(xml);
  const resolvedOutline = [{title:"کتاب",page:1},{title:"Chapter 1",page:2}];
  const result = assess(shape,{...proof,printBoxes,resolvedOutline});
  assert.equal(result.outcome,"pass");
  assert.deepEqual(result.structure,{...assess(fixture,proof).structure,
    printPaper:true, printFolios:true, printDestinations:true});
  assert.equal(assess(shape,proof).outcome,"blocked", "missing layout evidence is not a pass");
  const wrongPaper = [{...printBoxes[0],width:498.96},printBoxes[1]];
  assert.equal(assess(shape,{...proof,printBoxes:wrongPaper,resolvedOutline}).structure.printPaper,false);
  const wrongPage = [resolvedOutline[0], {title:"Chapter 1",page:1}];
  assert.equal(assess(shape,{...proof,printBoxes,resolvedOutline:wrongPage}).structure.printDestinations,false);
  for (const corrupt of [
    xml.replace('>۲</word>', '>2</word>'),
    xml.replace('xMin="208"', 'xMin="308"'),
    xml.replace('yMin="180" xMax="218" yMax="190"', 'yMin="560" xMax="218" yMax="579"'),
  ]) assert.equal(assess(shape,{...proof,printBoxes:readPrintBoxes(corrupt),resolvedOutline})
    .structure.printFolios,false);
  assert.throws(()=>parseFixture({...shape,print_layout:{...shape.print_layout,outline:wrongPage}}));
});
