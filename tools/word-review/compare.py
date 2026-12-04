#!/usr/bin/env python3
"""Read-only structural check for Word before/after copies of the synthetic TOC proof."""
import argparse
from dataclasses import dataclass
import hashlib
import io
import json
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET
import zipfile
import zlib

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
LIMIT = 8 * 1024 * 1024
PART = "word/document.xml"
CONTENTS_TAG = "PLTEBookContentsV1"
DIGITS = re.compile(r"[0-9٠-٩۰-۹]{1,4}")
ANCHOR = re.compile(r"[A-Za-z_][A-Za-z_0-9]{0,63}")
LEVEL = re.compile(r"TOC([1-9])", re.IGNORECASE)
HEADING = re.compile(r"Heading([1-9])", re.IGNORECASE)


class ReviewError(ValueError):
    """Fixed diagnostic only; details never contain document text."""


def require(condition, code):
    if not condition:
        raise ReviewError(code)


def xml_from(path):
    with path.open("rb") as source:
        payload = source.read(LIMIT + 1)
    require(0 < len(payload) <= LIMIT, "package-size")
    with zipfile.ZipFile(io.BytesIO(payload)) as archive:
        items = archive.infolist()
        require(len(items) <= 256, "package-entry-limit")
        parts = [item for item in items if item.filename == PART]
        require(len(parts) == 1, "missing-or-duplicate-document-part")
        info = parts[0]
        require(info.file_size <= LIMIT, "document-part-size")
        require(not info.flag_bits & 1, "encrypted-document-part")
        with archive.open(info) as source:
            raw = source.read(LIMIT + 1)
        require(0 < len(raw) <= LIMIT, "document-part-size")
    normalized = raw.decode("utf-8-sig")
    require("\0" not in normalized and not re.search(r"<!\s*(DOCTYPE|ENTITY)", normalized, re.I),
            "unsupported-document-xml")
    return ET.fromstring(normalized), hashlib.sha256(payload).hexdigest()


def val(node, attr):
    return node.get(W + attr, "") if node is not None else ""


def style(p):
    return val(p.find(f"{W}pPr/{W}pStyle"), "val").strip()


def visible(nodes):
    # Word may split/merge runs, but it must not alter visible manuscript bytes or
    # their paragraph boundaries in this particular no-text-edit proof.
    markers = {W + "tab": "\t", W + "br": "\n", W + "cr": "\n", W + "noBreakHyphen": "\u2011",
               W + "softHyphen": "\u00ad"}
    return "".join((n.text or "") if n.tag == W + "t" else markers.get(n.tag, "") for n in nodes)


@dataclass
class Field:
    instruction: str = ""
    result: str = ""
    separated: bool = False
    entry: int | None = None


def fields(nodes, entry_owner):
    active = []
    completed = []
    for node in nodes:
        if node.tag == W + "fldSimple":
            completed.append(Field(val(node, "instr"), visible(node.iter()), True, entry_owner.get(node)))
        elif node.tag == W + "fldChar":
            kind = val(node, "fldCharType")
            if kind == "begin":
                require(len(active) < 8, "field-depth")
                active.append(Field(entry=entry_owner.get(node)))
            elif kind == "separate":
                require(active and not active[-1].separated, "unbalanced-field")
                active[-1].separated = True
            elif kind == "end":
                require(active, "unbalanced-field")
                completed.append(active.pop())
            else:
                raise ReviewError("unsupported-field-character")
        elif node.tag == W + "instrText":
            require(active and not active[-1].separated, "unbalanced-field-instruction")
            active[-1].instruction += node.text or ""
        elif node.tag == W + "t":
            # A PAGEREF result is local to the nested field, not the enclosing TOC.
            if active and active[-1].separated:
                active[-1].result += node.text or ""
    require(not active, "unbalanced-field")
    return completed


@dataclass
class Shape:
    text: list
    headings: list
    pages: int
    digest: str


def inspect(path, *, updated):
    root, digest = xml_from(path)
    body = root.find(W + "body")
    require(root.tag == W + "document" and body is not None, "not-supported-wordprocessingml")
    forbidden = {"ins", "del", "moveTo", "moveFrom", "altChunk", "drawing", "object", "tbl"}
    require(not any(n.tag.startswith(W) and n.tag[len(W):] in forbidden for n in body.iter()),
            "not-the-supported-synthetic-package")
    sdts = body.findall(W + "sdt")
    require(len(sdts) == 1, "missing-or-duplicate-contents-control")
    sdt = sdts[0]
    gallery = val(sdt.find(f"{W}sdtPr/{W}docPartObj/{W}docPartGallery"), "val")
    tag = val(sdt.find(f"{W}sdtPr/{W}tag"), "val")
    require(tag == CONTENTS_TAG or (updated and not tag and gallery == "Table of Contents"),
            "unexpected-contents-control")
    content = sdt.find(W + "sdtContent")
    require(content is not None, "missing-contents-result")
    require(all(node.tag in {W + "p", W + "sdt", W + "sectPr"} for node in body),
            "unsupported-body-layout")
    require(all(node.tag == W + "p" for node in content), "unsupported-contents-layout")

    body_paragraphs = body.findall(W + "p")
    chapter_rows = []
    bookmarks = {}
    for ordinal, p in enumerate(body_paragraphs):
        heading = HEADING.fullmatch(style(p))
        if heading:
            chapter_rows.append((ordinal, int(heading[1]), visible(p.iter())))
        for start in p.iter(W + "bookmarkStart"):
            name = val(start, "name")
            if name:
                require(name not in bookmarks, "duplicate-bookmark")
                bookmarks[name] = ordinal
    require(2 <= len(chapter_rows) <= 24, "not-the-supported-synthetic-heading-count")
    require(sum(level == 1 for _, level, _ in chapter_rows) >= 2, "missing-top-level-chapters")

    entries = [p for p in content if LEVEL.fullmatch(style(p))]
    require(len(entries) == len(chapter_rows), "contents-entry-count-changed")
    entry_owner = {n: i for i, p in enumerate(entries) for n in p.iter()}
    field_set = fields(content.iter(), entry_owner)
    toc_fields = [f for f in field_set if re.match(r"^\s*TOC\b", f.instruction, re.I)]
    require(len(toc_fields) == 1 and toc_fields[0].separated
            and re.search(r"(?:^|\s)\\h(?:\s|$)", toc_fields[0].instruction, re.I),
            "missing-live-linked-toc")
    page_fields = [f for f in field_set if re.match(r"^\s*PAGEREF\b", f.instruction, re.I)]
    require(len(page_fields) == (len(entries) if updated else 0), "page-field-count")
    seen = set()
    pages = []
    for i, (entry, (ordinal, level, title)) in enumerate(zip(entries, chapter_rows)):
        require(int(LEVEL.fullmatch(style(entry))[1]) == level, "contents-level-changed")
        links = list(entry.iter(W + "hyperlink"))
        require(len(links) == 1 and not links[0].get(R + "id"), "unsupported-contents-link-shape")
        anchor = val(links[0], "anchor")
        require(ANCHOR.fullmatch(anchor) and anchor not in seen and bookmarks.get(anchor) == ordinal,
                "contents-link-target-mismatch")
        seen.add(anchor)
        # Native Word stores the page fields alongside or inside each heading hyperlink.
        label, tab, page = visible(entry.iter()).partition("\t")
        require(label == title, "contents-label-mismatch")
        if updated:
            candidates = [
                f for f in page_fields
                if f.entry == i and re.fullmatch(r'\s*PAGEREF\s+"?' + re.escape(anchor) + r'"?(?:\s+\\[a-z]+)*\s*',
                                f.instruction, re.I)
            ]
            require(tab and len(candidates) == 1 and candidates[0].separated,
                    "page-field-target-mismatch")
            require(DIGITS.fullmatch(page) and page == candidates[0].result.strip(),
                    "missing-or-mismatched-page-number")
            pages.append(int(page))
        else:
            require(not tab, "baseline-already-has-page-numbers")
    require(not updated or (all(n > 0 for n in pages) and pages == sorted(pages)),
            "invalid-page-number-order")
    return Shape(
        text=[visible(p.iter()) for p in body_paragraphs],
        headings=[(level, title) for _, level, title in chapter_rows],
        pages=len(pages),
        digest=digest,
    )


def compare(before_path, after_path, expected_sha256):
    before = inspect(before_path, updated=False)
    require(before.digest == expected_sha256.lower(), "baseline-sha256-mismatch")
    after = inspect(after_path, updated=True)
    require(before.digest != after.digest, "no-resave-observed")
    require(before.text == after.text and before.headings == after.headings,
            "visible-manuscript-changed")
    return {
        "result": "structural-pass",
        "validated_heading_links": len(after.headings),
        "cached_page_fields": after.pages,
        "visible_body_preserved": True,
        "before_sha256": before.digest,
        "after_sha256": after.digest,
        "native_word_or_visual_signoff": False,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--expected-before-sha256", required=True)
    args = parser.parse_args()
    try:
        require(re.fullmatch(r"[a-fA-F0-9]{64}", args.expected_before_sha256), "invalid-baseline-sha256")
        report = compare(args.before, args.after, args.expected_before_sha256)
    except ReviewError as error:
        print(json.dumps({"result": "not-verified", "reason": str(error)}))
        return 2
    except (OSError, ET.ParseError, UnicodeError, zipfile.BadZipFile, RuntimeError, zlib.error):
        print(json.dumps({"result": "not-verified", "reason": "unreadable-package-or-unsupported-xml"}))
        return 2
    print(json.dumps(report, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
