"""Conformance smoke for the application-produced, edited synthetic EPUB."""

import argparse
from html import unescape
import json
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape
from zipfile import ZipFile


ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "engine/crates/project-engine/tests/fixtures/cycle14-inline-edit.epub"
VALIDATE = Path(__file__).with_name("validate.sh")
CHAPTER = "EPUB/chapter.xhtml"
XHTML = "{http://www.w3.org/1999/xhtml}"
EPUB = "{http://www.idpf.org/2007/ops}"
XML = "{http://www.w3.org/XML/1998/namespace}"
OPF = "{http://www.idpf.org/2007/opf}"
DC = "{http://purl.org/dc/elements/1.1/}"
EDIT = "شیرین به <m2>یادداشت</m2> و <m1>قول قدیمی</m1> فکر می‌کند."
VISIBLE_EDIT = "شیرین به یادداشت و قول قدیمی فکر می‌کند."


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def assert_publication(source, edited):
    with ZipFile(source) as original, ZipFile(edited) as output:
        for path in ("EPUB/style.css", "EPUB/pixel.png"):
            require(original.read(path) == output.read(path), f"changed source asset: {path}")
        package = ET.fromstring(output.read("EPUB/package.opf"))
        chapter = ET.fromstring(output.read(CHAPTER))
        nav = ET.fromstring(output.read("EPUB/nav.xhtml"))
        require(package.findtext(f".//{DC}language") == "fa", "missing Persian OPF language")
        spine = package.find(f"{OPF}spine")
        require(spine is not None and spine.get("page-progression-direction") == "rtl",
                "missing RTL spine progression")
        for path, document in ((CHAPTER, chapter), ("EPUB/nav.xhtml", nav)):
            require(
                document.get("lang") == document.get(f"{XML}lang") == "fa"
                and document.get("dir") == "rtl",
                f"unexpected Persian language or direction in {path}",
            )
        require(
            any(book_nav.get(f"{EPUB}type") == "toc"
                and any(link.get("href") == "chapter.xhtml"
                        for link in book_nav.iter(f"{XHTML}a"))
                for book_nav in nav.iter(f"{XHTML}nav")),
            "navigation no longer points to the chapter",
        )
        paragraph = next((p for p in chapter.iter(f"{XHTML}p")
                          if "".join(p.itertext()) == VISIBLE_EDIT), None)
        require(paragraph is not None, "saved Persian prose (including ZWNJ) not found in EPUB")
        inline = [(child.tag, child.get("href"), "".join(child.itertext())) for child in paragraph]
        require(
            inline == [(f"{XHTML}a", "#note", "یادداشت"), (f"{XHTML}em", None, "قول قدیمی")],
            "link or emphasis lost or in the wrong position after the saved edit",
        )
        require(any(node.get("id") == "note" for node in chapter.iter(f"{XHTML}p")),
                "note target lost")
        require(any(node.get("src") == "pixel.png" for node in chapter.iter(f"{XHTML}img")),
                "image reference lost")


def read_snapshot(path):
    page = path.read_text(encoding="utf-8")
    match = re.search(r'<script id="snapshot" type="application/json">(.*?)</script>', page, re.S)
    require(match is not None, "editor did not emit a snapshot")
    return json.loads(match[1])


def assert_valid(path):
    subprocess.run(["bash", str(VALIDATE), str(path), "--failonwarnings"], check=True)


def exercise(binary, tmp):
    def cli(*args):
        return subprocess.run([str(binary), "project", *map(str, args)], check=True,
                              text=True, capture_output=True).stdout

    def reject_edit(project, draft, history, expected_reason):
        before = history.read_bytes()
        result = subprocess.run([str(binary), "project", "editor-apply", str(project), str(draft)],
                                text=True, capture_output=True)
        require(result.returncode == 1 and expected_reason in result.stderr,
                "invalid or stale edit did not fail for the expected reason")
        require(history.read_bytes() == before, "rejected edit modified project history")

    # Use two private temporary projects; the repo fixture is never modified.
    source = tmp / "source.epub"
    fixture_bytes = FIXTURE.read_bytes()
    source.write_bytes(fixture_bytes)
    assert_valid(source)
    project = tmp / "project"
    cli("create", project, "--name", "Synthetic editor EPUB conformance")
    cli("import", project, source)
    cli("analyze", project)
    cli("translate", project, "--provider", "echo")
    studio = tmp / "chapter.html"
    cli("editor-html", project, 1, studio)
    snapshot = read_snapshot(studio)
    paragraph = next(entry for entry in snapshot["paragraphs"]
                     if "<m1>old promise</m1>" in entry["translated"])
    packet = {
        "version": 1,
        "project_id": snapshot["project_id"],
        "chapter_index": snapshot["chapter_index"],
        "paragraph_id": paragraph["paragraph_id"],
        "basis": paragraph["basis"],
    }
    draft = tmp / "draft.json"
    history = project / "history/history.json"
    draft.write_text(json.dumps({**packet, "new_text": VISIBLE_EDIT}), encoding="utf-8")
    reject_edit(project, draft, history, "changes EPUB markers")
    fresh = tmp / "unchanged.html"
    cli("editor-html", project, 1, fresh)
    require(fresh.read_bytes() == studio.read_bytes(), "rejected edit changed the editor snapshot")

    draft.write_text(json.dumps({**packet, "new_text": EDIT}), encoding="utf-8")
    cli("editor-apply", project, draft)
    reject_edit(project, draft, history, "changed since you loaded")

    def export_edition():
        report = cli("export", project, "--export-format", "epub").strip()
        head, separator, reported_path = report.partition(" to ")
        path = Path(reported_path)
        require(head.startswith("exported ") and separator and path.parent == project / "exports"
                and path.suffix == ".epub" and path.is_file(),
                "export did not identify a real EPUB edition")
        return path

    edited = export_edition()
    first_export = edited.read_bytes()
    repeated = export_edition()
    require(repeated != edited, "re-export did not create its own edition")
    require(edited.read_bytes() == repeated.read_bytes() == first_export,
            "re-export changed the original or generated different bytes")
    assert_valid(edited)
    assert_valid(repeated)
    assert_publication(source, repeated)

    reimported = tmp / "reimport"
    cli("create", reimported, "--name", "Synthetic edited EPUB reimport")
    cli("import", reimported, repeated)
    cli("analyze", reimported)
    cli("translate", reimported, "--provider", "echo")
    reimported_studio = tmp / "reimported.html"
    cli("editor-html", reimported, 1, reimported_studio)
    round_trip = read_snapshot(reimported_studio)
    require(any(re.sub(r"</?m[0-9]+>", "", entry["translated"]) == VISIBLE_EDIT
                for entry in round_trip["paragraphs"]),
            "edited Persian prose missing after application re-import")
    require(source.read_bytes() == fixture_bytes and FIXTURE.read_bytes() == fixture_bytes,
            "original EPUB bytes changed")


def assert_shared_epub_credit(binary, tmp):
    """The original EPUB's publication credit is not the local project label."""
    title = "رمانِ نمونه & <فصل>"
    author = "شیرین & همکاران"
    project_name = "Different project label"
    source = tmp / "credited.epub"
    with ZipFile(FIXTURE) as original, ZipFile(source, "w") as fixture:
        for entry in original.infolist():
            data = original.read(entry.filename)
            if entry.filename == "EPUB/package.opf":
                data = data.replace(
                    b"<dc:title>Phase 20 Fixture</dc:title>",
                    f"<dc:title>{escape(title)}</dc:title><dc:creator>{escape(author)}</dc:creator>".encode(),
                )
            fixture.writestr(entry, data)
    source_bytes = source.read_bytes()
    assert_valid(source)

    def cli(*args):
        return subprocess.run([str(binary), "project", *map(str, args)], check=True,
                              text=True, capture_output=True).stdout

    project = tmp / "credit-project"
    cli("create", project, "--name", project_name)
    cli("import", project, source)
    cli("analyze", project)
    cli("translate", project, "--provider", "echo")
    preview = tmp / "credited.html"
    cli("preview-html", project, "--print-profile", "compact-paperback",
        "--chapter-layout", "print-book", "--output", preview)
    html = unescape(preview.read_text(encoding="utf-8"))
    require(f"<title>{title}</title>" in html and f"<h1>{title}</h1>" in html
            and f'<p class="author">{author}</p>' in html and project_name not in html,
            "EPUB preview used the project label instead of the original publication credit")
    for args, name, cover in [
        ([], "manuscript.docx", False),
        (["--word-contents"], "manuscript-with-contents.docx", True),
    ]:
        cli("export", project, *args)
        with ZipFile(project / "exports" / name) as book:
            core = ET.fromstring(book.read("docProps/core.xml"))
            require((core.findtext(f"{DC}title"), core.findtext(f"{DC}creator")) == (title, author),
                    "Word properties did not preserve the original EPUB credit")
            if cover:
                word = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
                body = ET.fromstring(book.read("word/document.xml")).find(f"{word}body")
                require(body is not None, "Word contents edition has no body")
                text = ["".join(node.text or "" for node in para.iter(f"{word}t"))
                        for para in list(body)[:2]]
                require(text == [title, author], "Word cover did not preserve the original EPUB credit")
    cli("export", project, "--export-format", "epub")
    epub = project / "exports" / "manuscript.epub"
    assert_valid(epub)
    with ZipFile(epub) as book:
        package = ET.fromstring(book.read("EPUB/package.opf"))
        require((package.findtext(f".//{DC}title"), package.findtext(f".//{DC}creator"))
                == (title, author), "source-aware EPUB did not preserve package credit")
    require(source.read_bytes() == source_bytes, "publication modified the copied EPUB fixture")
    require(project_name in cli("status", project), "publishing renamed the project workspace")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("literary_engine", type=Path, help="path to the built application CLI")
    args = parser.parse_args()
    with TemporaryDirectory(prefix="saved-editor-epub-") as directory:
        binary = args.literary_engine.resolve(strict=True)
        exercise(binary, Path(directory))
        assert_shared_epub_credit(binary, Path(directory))
    print("Saved editor EPUB passed conformance, semantic, and re-import checks.")


if __name__ == "__main__":
    main()
