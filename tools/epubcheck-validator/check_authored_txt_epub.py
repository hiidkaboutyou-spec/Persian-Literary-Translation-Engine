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


def exercise(binary, tmp):
    def cli(*args):
        return subprocess.run([str(binary), "project", *map(str, args)], check=True,
                              text=True, capture_output=True).stdout

    src = tmp / "novel.txt"
    src.write_text(SOURCE, encoding="utf-8")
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
    authored = project / "exports/manuscript.epub"
    data = authored.read_bytes()
    cli("export", project, "--export-format", "epub")
    require(authored.read_bytes() == data, "authored EPUB regeneration changed unchanged content")
    assert_valid(authored)

    with ZipFile(authored) as z:
        mime = z.infolist()[0]
        require(mime.filename == "mimetype" and mime.compress_type == ZIP_STORED
                and not mime.extra and z.read(mime) == b"application/epub+zip",
                "EPUB mimetype entry violates the packaging contract")
        package = ET.fromstring(z.read("EPUB/package.opf"))
        require(package.findtext(f".//{DC}title") == TITLE, "escaped authoring title changed")
        require(package.findtext(f".//{DC}language") == "fa", "missing Persian OPF language")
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
    require(src.read_text(encoding="utf-8") == SOURCE and authored.read_bytes() == data,
            "an imported source was modified")
    print("Authored TXT EPUB: two exact saved chapters, valid RTL TOC, stable IDs and re-import/re-export.")
    print("Synthetic EPUB SHA-256:", hashlib.sha256(data).hexdigest())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("literary_engine", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="authored-txt-epub-") as directory:
        exercise(args.literary_engine.resolve(strict=True), Path(directory))


if __name__ == "__main__":
    main()
