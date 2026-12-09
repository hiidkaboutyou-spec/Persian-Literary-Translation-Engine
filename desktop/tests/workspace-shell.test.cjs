"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const html = fs.readFileSync(path.join(__dirname, "../ui/index.html"), "utf8");

test("workspace gives each section a single navigation control and retains keyboard entry", () => {
  const links = [...html.matchAll(/data-view="([^"]+)"/g)].map(match => match[1]);
  const panels = [...html.matchAll(/data-view-panel="([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual(links, ["home", "workflow", "editor", "review", "canon", "literary", "pilot", "history", "provider"]);
  assert.deepEqual(links.toSorted(), panels.toSorted());
  assert.equal((html.match(/aria-current="page"/g) ?? []).length, 1);
  assert.match(html, /href="#workspace-main">Skip to workspace/);
  assert.match(html, /<main id="workspace-main" tabindex="-1">/);
  for (const id of ["nav-book", "nav-review", "nav-settings"]) {
    assert.ok(html.includes('role="group" aria-labelledby="' + id + '"'));
    assert.ok(html.includes('id="' + id + '" class="nav-label"'));
  }
});

test("open and create expose a single accessible project activity status", () => {
  const regions = [...html.matchAll(/<p id="project-entry-status"[^>]*><\/p>/g)];
  assert.equal(regions.length, 1);
  assert.match(regions[0][0], /role="status" aria-atomic="true"/);
  assert.ok(html.indexOf('id="create-project"') < regions[0].index);
  assert.ok(regions[0].index < html.indexOf('id="workspace-overview"'));
});

test("project names follow their own text direction without changing English workspace chrome", () => {
  assert.match(html, /<html lang="en">/);
  assert.match(html, /<input id="new-project-name" dir="auto"/);
  assert.match(html, /<small>Current project<\/small>\s*<span id="current-project" dir="auto">/);
});
