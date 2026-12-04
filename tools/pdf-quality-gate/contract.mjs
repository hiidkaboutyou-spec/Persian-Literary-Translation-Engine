const identifier = /^[a-z][a-z0-9-]{0,47}$/;
const fontName = /^[A-Za-z0-9][A-Za-z0-9._ -]{0,63}$/;
const cap = (value, min, max) => Number.isInteger(value) && value >= min && value <= max;

function exactKeys(value, keys) {
  return value && Object.getPrototypeOf(value) === Object.prototype &&
    Object.keys(value).length === keys.length && keys.every(key => Object.hasOwn(value, key));
}

export function parseFixture(value) {
  if (!exactKeys(value, ["version", "kind", "id", "pages", "outline_minimum", "fonts", "positive", "negative"]) ||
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
