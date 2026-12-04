"""Synthetic browser chapter switching and export; never takes a manuscript."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile
import xml.etree.ElementTree as ET

from playwright.sync_api import sync_playwright


BIN, PROBE, CHROME = sys.argv[1:]
ENV = {**os.environ, "NO_PROXY": "127.0.0.1"}
ONE = "فصل یک، پنجرهٔ روشن"
TWO = "فصل دو، اتاقِ آرام"
PROSE_ONE = "به پنجره نزدیک می‌شود."
PROSE_TWO = "کتاب می‌ماند؛ فردا برمی‌گردد."


def write_epub(path):
    chapters = [
        ("Chapter One", ["The narrow garden path.", "A second paragraph."]),
        ("Chapter Two", ["The quiet upstairs room."]),
        ("Chapter Three", ["This chapter is not selected."]),
    ]
    hrefs = ["one.xhtml", "two.xhtml", "three.xhtml"]
    head = '<html xmlns="http://www.w3.org/1999/xhtml" lang="en" xml:lang="en">'
    nav = "".join(
        f'<li><a href="{href}">{title}</a></li>'
        for href, (title, _) in zip(hrefs, chapters)
    )
    items = "".join(
        f'<item id="c{i}" href="{href}" media-type="application/xhtml+xml"/>'
        for i, href in enumerate(hrefs)
    )
    spine = "".join(f'<itemref idref="c{i}"/>' for i in range(len(hrefs)))
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/epub+zip")
        z.writestr("META-INF/container.xml", (
            '<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
            '<rootfiles><rootfile full-path="EPUB/package.opf" '
            'media-type="application/oebps-package+xml"/></rootfiles></container>'
        ))
        z.writestr("EPUB/package.opf", (
            '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book-id">'
            '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
            '<dc:identifier id="book-id">urn:example:synthetic-chapter-range</dc:identifier>'
            '<dc:title>Synthetic Chapter Range</dc:title><dc:language>en</dc:language>'
            '<meta property="dcterms:modified">2026-12-04T00:00:00Z</meta></metadata>'
            '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" '
            f'properties="nav"/>{items}</manifest><spine>{spine}</spine></package>'
        ))
        z.writestr("EPUB/nav.xhtml", (
            '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" '
            'lang="en" xml:lang="en"><head><title>Contents</title></head>'
            f'<body><nav epub:type="toc"><ol>{nav}</ol></nav></body></html>'
        ))
        for href, (title, paragraphs) in zip(hrefs, chapters):
            prose = "".join(f"<p>{text}</p>" for text in paragraphs)
            z.writestr(f"EPUB/{href}", (
                f"{head}<head><title>{title}</title></head>"
                f"<body><section><h1>{title}</h1>{prose}</section></body></html>"
            ))
    return hrefs


def run(root):
    book = root / "synthetic.epub"
    hrefs = write_epub(book)
    original = book.read_bytes()
    project = root / "book"

    def cli(*args):
        return subprocess.check_output(
            [BIN, "project", *map(str, args)], text=True, env=ENV,
        )

    cli("create", project, "--name", "Synthetic Chapter Range")
    cli("import", project, book)
    cli("analyze", project)
    cli("translate", project, "--provider", "echo")
    # The explicit range must be available before the browser even starts.
    unavailable = subprocess.run(
        [PROBE, str(project), "1", "--through", "4"],
        capture_output=True, text=True, env=ENV, timeout=5,
    )
    assert unavailable.returncode != 0 and not unavailable.stdout
    with subprocess.Popen(
        [PROBE, str(project), "1", "--through", "2"],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=ENV,
    ) as server:
        try:
            assert "private browser link" in server.stdout.readline()
            private_url = server.stdout.readline().strip()
            base = private_url.split("/#", 1)[0]
            outbound = []
            with sync_playwright() as pw:
                browser = pw.chromium.launch(
                    executable_path=CHROME, headless=True, chromium_sandbox=True,
                    args=["--disable-background-networking", "--disable-component-update",
                          "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
                          "--no-proxy-server"],
                )
                ctx = browser.new_context(viewport={"width": 390, "height": 844})
                ctx.route("**/*", lambda r: r.continue_() if r.request.url.startswith(base + "/") else r.abort())
                ctx.on("request", lambda r: outbound.append(r.url))

                def fresh():
                    page = ctx.new_page()
                    page.goto(private_url)
                    page.wait_for_function('() => !document.querySelector("#chapter-picker").disabled')
                    return page

                def choose(page, index):
                    page.locator("#chapter-picker").select_option(str(index))
                    page.wait_for_function(
                        '(n) => document.querySelector("#chapter-picker").value === n && '
                        '!document.querySelector("#chapter-picker").disabled', arg=str(index),
                    )

                def save(page, field, selector, text, status, expected):
                    page.locator(field).fill(text)
                    assert not page.locator("#chapter-picker").is_enabled()
                    page.locator(selector).click()
                    page.wait_for_function(
                        '([selector, expected]) => document.querySelector(selector).textContent === expected',
                        arg=[status, expected],
                    )
                    assert page.locator("#chapter-picker").is_enabled()

                left, right = fresh(), fresh()
                assert left.locator("#chapter-picker option").count() == 2
                assert left.locator("#source").inner_text() == "The narrow garden path."
                assert left.evaluate('document.documentElement.scrollWidth <= innerWidth')
                choose(right, 1)
                assert right.locator("#source").inner_text() == "The quiet upstairs room."

                # One tab's chapter does not retarget another. Pending text is
                # never carried into a different chapter or auto-saved.
                left.locator("#draft").fill(PROSE_ONE)
                assert not left.locator("#chapter-picker").is_enabled()
                save(right, "#title-draft", "#save-title", TWO, "#title-status", "عنوان در پروژه ذخیره شد.")
                save(right, "#draft", "#save", PROSE_TWO, "#status", "در پروژه ذخیره شد.")
                assert right.locator("#chapter-picker").input_value() == "1"
                assert right.locator("#draft").input_value() == PROSE_TWO
                assert left.locator("#draft").input_value() == PROSE_ONE
                assert left.locator("#chapter-picker").input_value() == "0"
                save(left, "#draft", "#save", PROSE_ONE, "#status", "در پروژه ذخیره شد.")
                save(left, "#title-draft", "#save-title", ONE, "#title-status", "عنوان در پروژه ذخیره شد.")

                for index, title, prose in [(1, TWO, PROSE_TWO), (0, ONE, PROSE_ONE)]:
                    choose(left, index)
                    assert left.locator("#chapter").inner_text() == title
                    assert left.locator("#draft").input_value() == prose

                # Failure must leave the current snapshot and picker alone.
                left.route("**/chapter", lambda r: r.fulfill(status=409), times=1)
                left.locator("#chapter-picker").select_option("1")
                left.wait_for_function('() => document.querySelector("#chapter-status").textContent.includes("باز نشد")')
                assert left.locator("#chapter-picker").input_value() == "0"
                assert left.locator("#draft").input_value() == PROSE_ONE
                choose(left, 1)
                assert left.locator("#draft").input_value() == PROSE_TWO
                assert all(request.startswith(base + "/") for request in outbound)
                browser.close()

            cli("export", project, "--word-contents")
            html = cli("preview-html", project)
            for s in (ONE, TWO, PROSE_ONE, PROSE_TWO, "This chapter is not selected."):
                assert s in html
            docx = project / "exports" / "manuscript-with-contents.docx"
            ns = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}
            with zipfile.ZipFile(docx) as z:
                xml = ET.fromstring(z.read("word/document.xml"))
            headings = []
            for p in xml.findall(".//w:p", ns):
                if p.find("w:pPr/w:pStyle[@w:val='Heading1']", ns) is not None:
                    headings.append("".join(t.text or "" for t in p.findall(".//w:t", ns)))
            assert headings == [ONE, TWO, "Chapter Three"], headings
            assert all(p in "".join(xml.itertext()) for p in (PROSE_ONE, PROSE_TWO))
            cli("export", project, "--export-format", "epub")
            epub = project / "exports" / "manuscript.epub"
            xhtml = "{http://www.w3.org/1999/xhtml}"
            with zipfile.ZipFile(epub) as z:
                nav = ET.fromstring(z.read("EPUB/nav.xhtml"))
                links = [(a.get("href"), "".join(a.itertext())) for a in nav.iter(xhtml + "a")]
                assert links == list(zip(hrefs, [ONE, TWO, "Chapter Three"]))
                for href, title, prose in zip(hrefs, [ONE, TWO, "Chapter Three"], [
                    PROSE_ONE, PROSE_TWO, "This chapter is not selected.",
                ]):
                    doc = ET.fromstring(z.read(f"EPUB/{href}"))
                    assert doc.findtext(f".//{xhtml}h1") == title
                    assert doc.findtext(f".//{xhtml}p") == prose
            assert book.read_bytes() == original
            tool = Path(__file__).resolve().parents[1] / "epubcheck-validator" / "validate.sh"
            subprocess.run(
                ["unshare", "--user", "--map-current-user", "--net", "bash", tool,
                 epub, "--failonwarnings"], check=True, env=ENV,
            )
            print("Two chapters saved from independent browser tabs: exact titles, prose, Word headings and EPUB navigation. Third chapter unchanged.")

        finally:
            if server.poll() is None:
                server.terminate()
                server.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="browser-editor-range-") as root:
        run(Path(root))
