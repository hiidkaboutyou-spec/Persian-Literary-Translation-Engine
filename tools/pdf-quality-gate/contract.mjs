const identifier = /^[a-z][a-z0-9-]{0,47}$/;
const fontName = /^[A-Za-z0-9][A-Za-z0-9._ -]{0,63}$/;
const cap = (value, min, max) => Number.isInteger(value) && value >= min && value <= max;

function exactKeys(value, keys) {
  return value && Object.getPrototypeOf(value) === Object.prototype &&
    Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value, key));
}

export function parseFixture(value) {
  const keys = ["version", "kind", "id", "pages", "outline_minimum", "fonts", "positive", "negative"];
  if (value && Object.hasOwn(value, "print_layout")) keys.push("print_layout");
  if (!exactKeys(value, keys) ||
    value.version !== 1 || value.kind !== "synthetic" ||
    typeof value.id !== "string" || !identifier.test(value.id) ||
    !cap(value.pages, 1, 24) || !cap(value.outline_minimum, 1, 200) ||
    !Array.isArray(value.fonts) || !cap(value.fonts.length, 1, 15) ||
    !value.fonts.every(x => typeof x === "string" && fontName.test(x)) ||
    new Set(value.fonts).size !== value.fonts.length ||
    !Array.isArray(value.positive) || !cap(value.positive.length, 1, 32) ||
    !Array.isArray(value.negative) || !cap(value.negative.length, 1, 8)) {
    throw new Error("invalid synthetic PDF fixture");
  }
  if (Object.hasOwn(value, "print_layout")) {
    const layout = value.print_layout;
    if (!exactKeys(layout, ["width_pt", "height_pt", "outline"]) ||
        !cap(layout.width_pt, 250, 1050) || !cap(layout.height_pt, 350, 1500) ||
        layout.height_pt <= layout.width_pt ||
        !Array.isArray(layout.outline) || !cap(layout.outline.length, 2, 24) ||
        layout.outline.length !== value.outline_minimum ||
        !layout.outline.every((item,i) => exactKeys(item, ["title", "page"]) &&
          typeof item.title === "string" && item.title.trim().length > 0 && item.title.length <= 120 &&
          cap(item.page, 1, value.pages) &&
          (i === 0 ? item.page === 1 : item.page > layout.outline[i-1].page))) {
      throw new Error("invalid synthetic print layout fixture");
    }
  }
  const ids = new Set();
  const texts = new Set();
  for (const [anchors, positive] of [[value.positive, true], [value.negative, false]]) {
    for (const anchor of anchors) {
      if (!exactKeys(anchor, positive ? ["id", "page", "text"] : ["id", "text"]) ||
        typeof anchor.id !== "string" || !identifier.test(anchor.id) || ids.has(anchor.id) ||
        typeof anchor.text !== "string" || !anchor.text.trim() || anchor.text.length > 240 ||
        /[\p{Cc}\u202A-\u202E\u2066-\u2069]/u.test(anchor.text) || texts.has(anchor.text) ||
        (positive && !cap(anchor.page, 1, value.pages)) ||
        (!positive && value.positive.some(p => p.text.includes(anchor.text)))) {
        throw new Error("invalid or contradictory synthetic PDF anchor");
      }
      ids.add(anchor.id);
      texts.add(anchor.text);
    }
  }
  return value;
}

export function resolveViewerAsset(origin, requestUrl, method) {
  try {
    const url = new URL(requestUrl);
    if (method !== "GET" || url.origin !== origin || url.username || url.password) return null;
    const pathname = decodeURIComponent(url.pathname);
    if (pathname === "/synthetic.pdf") return "synthetic.pdf";
    const parts = pathname.slice(1).split("/");
    if (parts.length < 2 || !["build", "web"].includes(parts[0]) ||
      !parts.every(part => /^[a-zA-Z0-9_-][a-zA-Z0-9._-]{0,127}$/.test(part))) return null;
    return parts.join("/");
  } catch {
    return null;
  }
}

// Poppler bbox is used only for the fixed, disposable print-book fixture.
export function readPrintBoxes(bbox) {
  return [...bbox.matchAll(/<page width="([0-9.]+)" height="([0-9.]+)">([\s\S]*?)<\/page>/g)]
    .map(([, width, height, contents]) => {
      width = Number(width);
      height = Number(height);
      const folios = [...contents.matchAll(
        /<word xMin="([0-9.]+)" yMin="([0-9.]+)" xMax="([0-9.]+)" yMax="([0-9.]+)">([^<]*)<\/word>/g,
      )].filter(([, x1, y1, x2, y2]) =>
        Number(y1) >= height - 46 && Number(y2) <= height - 4 &&
        Math.abs((Number(x1) + Number(x2)) / 2 - width / 2) <= 10,
      ).map(word => word[5]);
      return {width, height, folios};
    });
}

const persianDigits = value => String(value).replace(/[0-9]/g, digit => "۰۱۲۳۴۵۶۷۸۹"[Number(digit)]);

function assessPrint(layout, evidence, count) {
  const boxes = evidence.printBoxes ?? [];
  const outline = evidence.resolvedOutline ?? [];
  return {
    printPaper: boxes.length === count && boxes.every(({width,height}) =>
      Math.abs(width - layout.width_pt) <= 1.5 && Math.abs(height - layout.height_pt) <= 1.5),
    printFolios: boxes.length === count && boxes.every(({folios}, index) =>
      index === 0 ? folios.length === 0 :
        folios.length === 1 && folios[0] === persianDigits(index + 1)),
    printDestinations: outline.length === layout.outline.length &&
      layout.outline.every(({title,page}, index) => outline[index]?.title === title &&
        outline[index]?.page === page),
  };
}

export function assess(fixture, evidence) {
  const fonts = evidence.fonts ?? [];
  const clips = evidence.clips ?? [];
  // Poppler may add directional wrappers. Remove only those format controls;
  // never remove ZWNJ, combining marks, joiners, whitespace, or digit differences.
  const extracted = (evidence.extracted ?? []).map(
    text => text.replace(/[\u202A-\u202E\u2066-\u2069]/g, ""),
  );
  const structure = {
    pageCount: evidence.pages === fixture.pages && extracted.length === fixture.pages &&
      clips.length === fixture.pages,
    tagged: evidence.tagged === true,
    outline: (evidence.outlineCount ?? -1) >= fixture.outline_minimum,
    fonts: fonts.length > 0 && fonts.every(x => x.embedded === true && x.unicode === true) &&
      fixture.fonts.every(name => fonts.some(font => font.name.replace(/^[A-Z]{6}\+/, "") === name)),
    trustedCopy: clips.length === fixture.pages && clips.every(x => x.trusted === true),
  };
  if (fixture.print_layout) {
    Object.assign(structure, assessPrint(fixture.print_layout, evidence, fixture.pages));
  }
  const expectedMatch = (anchor, page) => {
    const counts = Object.hasOwn(evidence.matches ?? {}, anchor.id) ? evidence.matches[anchor.id] : null;
    return Array.isArray(counts) && counts.length === fixture.pages &&
      counts.every((count, i) => count === (i + 1 === page ? 1 : 0));
  };
  const failures = [];
  for (const anchor of fixture.positive) {
    const row = anchor.page - 1;
    const checks = [];
    if (!clips[row]?.text?.includes(anchor.text)) checks.push("copy");
    if (!expectedMatch(anchor, anchor.page)) checks.push("find");
    if (!extracted[row]?.includes(anchor.text)) checks.push("independent-extraction");
    if (checks.length) failures.push({id: anchor.id, checks});
  }
  for (const anchor of fixture.negative) {
    const checks = [];
    if (clips.some(c => c.text.includes(anchor.text))) checks.push("copy");
    if (!expectedMatch(anchor, 0)) checks.push("find");
    if (extracted.some(page => page.includes(anchor.text))) checks.push("independent-extraction");
    if (checks.length) failures.push({id: anchor.id, checks});
  }
  return {
    version: 1,
    fixture: fixture.id,
    outcome: Object.values(structure).every(Boolean) && failures.length === 0 ? "pass" : "blocked",
    structure,
    controls: { positive:fixture.positive.length, negative:fixture.negative.length },
    failures,
  };
}
