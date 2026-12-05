"""Prove the public CLI writes the same saved credit to HTML, Word, and EPUB."""
from html.parser import HTMLParser
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET
from zipfile import ZipFile

from check_saved_editor_epub import DC, OPF, assert_valid, require


SOURCE = "Chapter 1\n\nThe wind came down the ravine.\n\nChapter 2\n\nThe lamp stayed lit by the wall.\n"
TITLE = "رمانِ تازه & <نمونه>"
AUTHOR = "شیرین & سامان"
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


class BookPreview(HTMLParser):
    def __init__(self):
        super().__init__()
        self.values = {}
        self.field = None

    def handle_starttag(self, tag, attrs):
        if tag == "title":
            self.field = "title"
        elif tag == "p" and ("class", "author") in attrs:
            self.field = "author"

    def handle_data(self, data):
        if self.field:
            self.values[self.field] = self.values.get(self.field, "") + data

    def handle_endtag(self, tag):
        if tag in {"title", "p"}:
            self.field = None


def exercise(binary, tmp):
    def cli(*args):
        return subprocess.run([str(binary), "project", *map(str, args)], check=True,
                              text=True, capture_output=True).stdout

    def cli_json(*args):
        return json.loads(subprocess.run(
            [str(binary), "--format", "json", "project", *map(str, args)],
            check=True, text=True, capture_output=True).stdout)

    def export(*args):
        output = cli("export", project, *args).strip()
        prefix, separator, reported_path = output.partition(" to ")
        require(prefix.startswith("exported ") and separator, "CLI did not report the export path")
        result = Path(reported_path)
        require(result.parent == project / "exports" and result.is_file(),
                "reported export path does not identify a project edition")
        return result

    src = tmp / "source.txt"
    src.write_text(SOURCE, encoding="utf-8")
    project = tmp / "project"
    cli("create", project, "--name", "Workspace")
    cli("import", project, src)
    cli("analyze", project)
    cli("translate", project, "--provider", "echo")
    cli("publication-metadata", project, "--title", TITLE)
    info = cli("publication-metadata", project, "--author", AUTHOR)
    require(f"Title: {TITLE}" in info and f"Author credit: {AUTHOR}" in info,
            "updating one field did not preserve the other")
    preview = tmp / "book.html"
    cli("preview-html", project, "--print-profile", "compact-paperback",
        "--chapter-layout", "print-book", "--output", preview)
    parser = BookPreview()
    parser.feed(preview.read_text(encoding="utf-8"))
    require(parser.values == {"title": TITLE, "author": AUTHOR}, "HTML credit did not match")

    word = export("--word-contents")
    word_data = word.read_bytes()
    with ZipFile(word) as book:
        props = ET.fromstring(book.read("docProps/core.xml"))
        require((props.findtext(f"{DC}title"), props.findtext(f"{DC}creator")) == (TITLE, AUTHOR),
                "Word title or creator did not match")
        raw = book.read("word/document.xml")
        require(b"TOC" in raw, "Word contents disappeared")
        body = ET.fromstring(raw).find(f"{W}body")
        require(body is not None, "Word has no document body")
        expected = [("PLTECoverTitle", TITLE), ("PLTECoverCredit", AUTHOR)]
        first = list(body)[:2]
        require(all(p.tag == f"{W}p" for p in first), "cover is not two actual Word paragraphs")
        actual = [
            (p.find(f"{W}pPr/{W}pStyle").get(f"{W}val"),
             "".join(t.text or "" for t in p.iter(f"{W}t")))
            for p in first
        ]
        require(actual == expected, "visible editable Word cover did not match saved title and credit")
        styles = ET.fromstring(book.read("word/styles.xml"))
        cover = [style for style in styles.findall(f"{W}style")
                 if style.get(f"{W}styleId") in dict(expected)]
        require(len(cover) == 2, "Word cover styles are missing")
        for style in cover:
            expected_props = {"jc": "center", "outlineLvl": "9"}
            for prop, value in expected_props.items():
                entry = style.find(f"{W}pPr/{W}{prop}")
                require(entry is not None and entry.get(f"{W}val") == value,
                        f"Word cover has incorrect {prop}")
            require(style.find(f"{W}pPr/{W}bidi") is not None, "Word cover lost RTL")
    epub = export("--export-format", "epub")
    data = epub.read_bytes()
    assert_valid(epub)
    with ZipFile(epub) as book:
        metadata = ET.fromstring(book.read("EPUB/package.opf")).find(f"{OPF}metadata")
        require((metadata.findtext(f"{DC}title"), metadata.findtext(f"{DC}creator")) == (TITLE, AUTHOR),
                "EPUB title or creator did not match")
    repeated_epub = export("--export-format", "epub")
    require(repeated_epub != epub and repeated_epub.read_bytes() == data
            and epub.read_bytes() == data, "repeat EPUB export did not preserve both exact copies")
    assert_valid(repeated_epub)

    cli("publication-metadata", project, "--title", "", "--author", "")
    require(epub.read_bytes() == repeated_epub.read_bytes() == data
            and word.read_bytes() == word_data, "metadata save prematurely overwrote an export")
    status = cli("status", project)
    require(f"{repeated_epub.name} (previous copy; regenerate to include saved edits)" in status,
            "changed title/author did not keep the previous edition identifiable on reopen")
    next_word = export("--word-contents")
    require(next_word != word and word.read_bytes() == word_data,
            "regenerating Word replaced the previous edition")
    with ZipFile(next_word) as book:
        require(b"PLTECoverCredit" not in book.read("word/document.xml"),
                "clearing an uncredited book left a spurious author byline")
    next_epub = export("--export-format", "epub")
    require(next_epub not in (epub, repeated_epub)
            and epub.read_bytes() == repeated_epub.read_bytes() == data,
            "regenerating EPUB replaced a previous edition")
    assert_valid(next_epub)
    newest = cli_json("status", project)["exports"][0]
    require(newest["relative_path"] == next_epub.name and newest["exists"] and not newest["stale"],
            "regenerating did not mark the new EPUB current")
    checks = {row["relative_path"]: row["state"] for row in cli_json("verify-exports", project)}
    require(checks == {next_word.name: "verified", next_epub.name: "verified"},
            "current Word and EPUB copies do not match their generated bytes")
    with ZipFile(next_epub) as book:
        metadata = ET.fromstring(book.read("EPUB/package.opf")).find(f"{OPF}metadata")
        require(metadata.findtext(f"{DC}title") == "Workspace"
                and metadata.findtext(f"{DC}creator") is None, "clearing overrides did not restore defaults")
    require(src.read_text(encoding="utf-8") == SOURCE, "source changed during publication")
    print("Publication credit: exact edited HTML, DOCX and EPUB; original source unchanged.")


if __name__ == "__main__":
    with TemporaryDirectory(prefix="publication-metadata-") as directory:
        exercise(Path(sys.argv[1]).resolve(strict=True), Path(directory))
