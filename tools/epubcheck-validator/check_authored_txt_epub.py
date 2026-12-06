"""Check an authored Persian EPUB through the public CLI and a fresh re-import."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET
from zipfile import ZIP_STORED, ZipFile

from check_saved_editor_epub import DC, EPUB, OPF, XHTML, XML, assert_valid, read_snapshot, require


SOURCE = "Chapter 1\n\nThe wind came down the ravine.\n\nChapter 2\n\nThe lamp stayed lit by the wall.\n"
TITLE = "کتاب & نمونه"
EDITS = ("از کوه می‌رود؛ نشانی https://example.com/rights-safe و مُحَمَّد.",
         "چراغِ روشن کنار دیوار می‌ماند.")


FONT_DIR = (Path(__file__).resolve().parents[2] /
            "engine/crates/document-engine/assets/vazirmatn-nl")
FONTS = ("Vazirmatn-NL-Regular.woff2", "Vazirmatn-NL-Bold.woff2")
LICENSE = "META-INF/Vazirmatn-OFL.txt"


def verify_fonts(z, package, embedded):
    manifest = {n.get("href"): n.get("media-type") for n in package.iter(f"{OPF}item")}
    css = z.read("EPUB/book.css").decode()
    for filename in FONTS:
        rel = f"fonts/{filename}"
        if embedded:
            require(manifest.get(rel) == "font/woff2", f"missing manifest resource {rel}")
            require(z.read(f"EPUB/{rel}") == (FONT_DIR / filename).read_bytes(),
                    f"font bytes changed: {filename}")
            require(f'url("{rel}")' in css, f"font is not referenced locally: {filename}")
        else:
            require(rel not in manifest and f"EPUB/{rel}" not in z.namelist(),
                    "default reader EPUB unexpectedly includes fonts")
    if embedded:
        require(z.read(LICENSE) == (FONT_DIR / "OFL.txt").read_bytes(),
                "font redistribution lacks the unchanged license")
        require("bdi[dir=ltr]" in css and "font-family:serif" in css
                and "font-weight:400" in css and "font-weight:700" in css,
                "font profile lacks bold/regular or protected LTR fallback")
    else:
        require(LICENSE not in z.namelist() and "@font-face" not in css,
                "default layout no longer uses reader fonts")


def exercise(binary, tmp, embedded=False, markdown=False):
    def cli(*args):
        return subprocess.run([str(binary), "project", *map(str, args)], check=True,
                              text=True, capture_output=True).stdout

    src = tmp / ("novel.md" if markdown else "novel.txt")
    source = ("---\ntitle: The Lantern\nauthor: A. Writer\n---\n\n# First light\n\n"
              "The wind came down the ravine.\n\n# Beyond the hills\n\n"
              "The lamp stayed lit by the wall.\n" if markdown else SOURCE)
    src.write_text(source, encoding="utf-8")
    project = tmp / "project"
    cli("create", project, "--name", TITLE)
    cli("import", project, src)
    cli("analyze", project)
    cli("translate", project, "--provider", "echo")
    stable_ids = []
    for index, text in enumerate(EDITS, 1):
        studio = tmp / f"studio-{index}.html"
        cli("editor-html", project, index, studio)
        snapshot = read_snapshot(studio)
        paragraph, = snapshot["paragraphs"]
        stable_ids.append(paragraph["paragraph_id"])
        draft = tmp / f"draft-{index}.json"
        draft.write_text(json.dumps({
            "version": 1,
            "project_id": snapshot["project_id"],
            "chapter_index": snapshot["chapter_index"],
            "paragraph_id": paragraph["paragraph_id"],
            "basis": paragraph["basis"],
            "new_text": text,
        }, ensure_ascii=False), encoding="utf-8")
        cli("editor-apply", project, draft)

    cli("export", project, "--export-format", "epub")
    plain = project / "exports/manuscript.epub"
    plain_data = plain.read_bytes()
    export_format = "epub-vazirmatn" if embedded else "epub"
    if embedded:
        cli("export", project, "--export-format", export_format)
    authored = project / "exports" / ("manuscript-vazirmatn.epub" if embedded else "manuscript.epub")
    data = authored.read_bytes()
    known = set((project / "exports").glob("*.epub"))
    cli("export", project, "--export-format", export_format)
    new = set((project / "exports").glob("*.epub")) - known
    require(len(new) == 1 and next(iter(new)).read_bytes() == data,
            "a newly generated edition does not match the saved edition")
    require(plain.read_bytes() == plain_data, "the font edition replaced the default EPUB")
    require(authored.read_bytes() == data, "authored EPUB regeneration changed unchanged content")
    assert_valid(authored)

    with ZipFile(authored) as z:
        mime = z.infolist()[0]
        require(mime.filename == "mimetype" and mime.compress_type == ZIP_STORED
                and not mime.extra and z.read(mime) == b"application/epub+zip",
                "EPUB mimetype entry violates the packaging contract")
        package = ET.fromstring(z.read("EPUB/package.opf"))
        verify_fonts(z, package, embedded)
        if embedded:
            with ZipFile(plain) as original:
                for name in z.namelist():
                    if name.startswith("EPUB/chapter-"):
                        require(original.read(name) == z.read(name),
                                "the font option edited the chapter document")
        require(package.findtext(f".//{DC}title") == TITLE, "escaped authoring title changed")
        require(package.findtext(f".//{DC}language") == "fa", "missing Persian OPF language")
        if markdown:
            require(package.findtext(f".//{DC}creator") == "A. Writer", "lost imported Markdown credit")
        spine = package.find(f"{OPF}spine")
        require(spine is not None and spine.get("page-progression-direction") == "rtl",
                "missing RTL spine")
        require([node.get("idref") for node in spine] == ["chapter-1", "chapter-2"],
                "spine order changed")
        nav = ET.fromstring(z.read("EPUB/nav.xhtml"))
        require(nav.find(f".//{XHTML}nav").get(f"{EPUB}type") == "toc",
                "authored EPUB has no table of contents")
        links = list(nav.iter(f"{XHTML}a"))
        require(len(links) == len(EDITS), "contents count differs from spine")
        for index, (link, text, block_id) in enumerate(zip(links, EDITS, stable_ids), 1):
            href, fragment = link.get("href").split("#")
            require(href == f"chapter-{index}.xhtml", "contents order changed")
            chapter = ET.fromstring(z.read(f"EPUB/{href}"))
            require(chapter.get("dir") == "rtl" and chapter.get("lang") == "fa"
                    and chapter.get(f"{XML}lang") == "fa", "missing Persian chapter root")
            if markdown:
                document_title = chapter.find(f"{XHTML}head/{XHTML}title")
                require(document_title.get("data-literary-engine-title") == "markdown-prose-v1",
                        "authoring profile no longer distinguishes the hidden title on reimport")
            heading = chapter.find(f".//{XHTML}h1")
            require(heading.get("id") == fragment
                    and "".join(link.itertext()) == "".join(heading.itertext()),
                    "contents anchor does not resolve to the saved title")
            paragraph = chapter.find(f".//{XHTML}p")
            require(paragraph.get("id") == "b-" + block_id.encode().hex()
                    and "".join(paragraph.itertext()) == text, "paragraph identity or text changed")
            if index == 1:
                require(any(span.get("dir") == "ltr" and span.text == "https://example.com/rights-safe"
                            for span in paragraph.iter(f"{XHTML}bdi")),
                        "inline URL direction was lost")
            require(not list(chapter.iter(f"{XHTML}script")), "authored EPUB contains script")

    reimported = tmp / "reimport"
    cli("create", reimported, "--name", "Synthetic authored EPUB reimport")
    cli("import", reimported, authored)
    cli("analyze", reimported)
    cli("translate", reimported, "--provider", "echo")
    for index, text in enumerate(EDITS, 1):
        studio = tmp / f"reimported-{index}.html"
        cli("editor-html", reimported, index, studio)
        paragraph, = read_snapshot(studio)["paragraphs"]
        visible = re.sub(r"</?m[0-9]+>", "", paragraph["translated"])
        require(visible == text, "saved Persian prose changed after application re-import")
    # The fresh import uses the existing BookForge source-aware path. Attribute
    # order can change there; the complete XML trees and preserved CSS cannot.
    if embedded:
        attempt = subprocess.run([str(binary), "project", "export", str(reimported),
                                  "--export-format", export_format], text=True, capture_output=True)
        require(attempt.returncode != 0 and "plain TXT" in attempt.stderr
                and not (reimported / "exports/manuscript-vazirmatn.epub").exists(),
                "an imported EPUB was incorrectly eligible for font injection")
    cli("export", reimported, "--export-format", "epub")
    rebuilt = reimported / "exports/manuscript.epub"
    assert_valid(rebuilt)
    with ZipFile(authored) as original, ZipFile(rebuilt) as round_trip:
        require(set(original.namelist()) == set(round_trip.namelist()),
                "the rebuilt authored EPUB added or lost an archive member")
        for name in original.namelist():
            before = original.read(name)
            after = round_trip.read(name)
            # Compare XML semantically; the source-aware writer may reorder
            # language attributes when updating the document root.
            if name.endswith((".xml", ".xhtml", ".opf")):
                before = ET.canonicalize(before)
                after = ET.canonicalize(after)
            require(before == after, f"source-aware re-export changed {name}")
    require(src.read_text(encoding="utf-8") == source and authored.read_bytes() == data,
            "an imported source was modified")
    print(f"Authored {src.suffix} ({export_format}): exact saved chapters, valid RTL TOC, stable IDs and re-import/re-export.")
    print("Synthetic EPUB SHA-256:", hashlib.sha256(data).hexdigest())


def verify_soft_line_endings(binary, tmp):
    """External JSON drafts can contain CRLF/CR even when the editor uses LF."""
    def cli(*args):
        return subprocess.run([str(binary), "project", *map(str, args)], check=True,
                              text=True, capture_output=True).stdout

    source = "Chapter 1\n\nThe wind came down the ravine.\n"
    raw = "شیرین می‌رود.\r\nThe verse continues\rسطرِ سوم\n\nپایان."
    visible = "شیرین می‌رود.\nThe verse continues\nسطرِ سوم\n\nپایان."
    src = tmp / "line-endings.txt"
    src.write_text(source, encoding="utf-8")
    project = tmp / "lines"
    cli("create", project, "--name", "آزمون سطر")
    cli("import", project, src)
    cli("analyze", project)
    cli("translate", project, "--provider", "echo")
    studio = tmp / "lines.html"
    cli("editor-html", project, 1, studio)
    snapshot = read_snapshot(studio)
    paragraph, = snapshot["paragraphs"]
    draft = tmp / "lines-edit.json"
    draft.write_text(json.dumps({
        "version": 1,
        "project_id": snapshot["project_id"],
        "chapter_index": snapshot["chapter_index"],
        "paragraph_id": paragraph["paragraph_id"],
        "basis": paragraph["basis"],
        "new_text": raw,
    }, ensure_ascii=False), encoding="utf-8")
    cli("editor-apply", project, draft)

    def verify_word(workspace):
        cli("export", workspace, "--word-contents")
        word = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
        with ZipFile(workspace / "exports/manuscript-with-contents.docx") as book:
            doc = ET.fromstring(book.read("word/document.xml"))
            bodies = ["".join((n.text or "") if n.tag == f"{word}t"
                              else "\n" if n.tag == f"{word}br" else ""
                              for n in p.iter()) for p in doc.iter(f"{word}p")]
        require(bodies.count(visible) == 1, "Word lost soft line breaks or split the verse")

    verify_word(project)
    cli("export", project, "--export-format", "epub")
    authored = project / "exports/manuscript.epub"
    assert_valid(authored)

    def xhtml_text(node):
        return (node.text or "") + "".join(("\n" if e.tag == f"{XHTML}br" else xhtml_text(e))
                                          + (e.tail or "") for e in node)

    with ZipFile(authored) as book:
        chapter = ET.fromstring(book.read("EPUB/chapter-1.xhtml"))
        block, = list(chapter.iter(f"{XHTML}p"))
        require(block.get("id") == "b-" + paragraph["paragraph_id"].encode().hex(),
                "authored EPUB changed the stable verse paragraph")
        require(xhtml_text(block) == visible and len(list(block.iter(f"{XHTML}br"))) == 4,
                "EPUB changed soft line breaks in the saved verse")
    reimported = tmp / "lines-reimport"
    cli("create", reimported, "--name", "Verse reimport")
    cli("import", reimported, authored)
    cli("analyze", reimported)
    cli("translate", reimported, "--provider", "echo")
    verify_word(reimported)
    reopened = tmp / "lines-reopened.html"
    cli("editor-html", project, 1, reopened)
    saved, = read_snapshot(reopened)["paragraphs"]
    require(saved["translated"] == raw and saved["paragraph_id"] == paragraph["paragraph_id"]
            and src.read_text(encoding="utf-8") == source,
            "publication mutated the saved original draft or its stable address")
    print("Soft line breaks: authored EPUB and Word preserved the saved verse after reimport.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("literary_engine", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="authored-txt-epub-") as directory:
        base = Path(directory)
        for name, embedded in (("reader", False), ("embedded", True)):
            tmp = base / name
            tmp.mkdir()
            exercise(args.literary_engine.resolve(strict=True), tmp, embedded)
        for name, embedded in (("md-reader", False), ("md-embedded", True)):
            tmp = base / name
            tmp.mkdir()
            exercise(args.literary_engine.resolve(strict=True), tmp, embedded, markdown=True)
        verify_soft_line_endings(args.literary_engine.resolve(strict=True), base)


if __name__ == "__main__":
    main()
