"""Optional actual-browser check. Only repository synthetic fixtures are used."""

import argparse
from pathlib import Path
import tempfile

from playwright.sync_api import sync_playwright

from tools.epub_web_preview.build_preview import build_preview
from tools.epub_web_preview.test_preview import make_epub


def check_browser(chrome):
    with tempfile.TemporaryDirectory(prefix="epub-reader-proof-") as tmp:
        root = Path(tmp)
        synthetic = root / "synthetic.epub"
        make_epub(synthetic)
        original = synthetic.read_bytes()
        destination = root / "reader"
        build_preview(synthetic, destination)
        local_file = (destination / "index.html").as_uri()

        with sync_playwright() as pw:
            browser = pw.chromium.launch(
                executable_path=chrome,
                headless=True,
                chromium_sandbox=True,
                args=[
                    "--disable-background-networking",
                    "--disable-component-update",
                    "--host-resolver-rules=MAP * ~NOTFOUND",
                    "--no-proxy-server",
                ],
            )
            context = browser.new_context(viewport={"width": 320, "height": 780})
            context.set_default_timeout(5000)
            requests = []
            context.on("request", lambda request: requests.append(request.url))
            context.route(
                "**/*",
                lambda route: route.continue_()
                if route.request.url == local_file else route.abort(),
            )
            page = context.new_page()
            page.goto(local_file + "#chapter-2")
            visible = page.locator(".reader > .chapter:visible")
            visible.get_by_role("heading", name="فصل دو").wait_for()
            bidi = visible.locator("bdi")
            assert bidi.text_content() == "editor@example.org"
            assert bidi.evaluate("(el) => getComputedStyle(el).direction") == "ltr"
            assert visible.evaluate("(el) => getComputedStyle(el).direction") == "rtl"
            assert page.locator(".reader .chapter").count() == 2

            assert page.get_by_role("button", name="فصل بعد").is_disabled()
            page.get_by_role("button", name="فصل قبل").click()
            visible.get_by_role("heading", name="فصل یک").wait_for()
            assert visible.locator("strong").text_content() == "دنیا"
            assert page.get_by_role("button", name="فصل قبل").is_disabled()

            select = page.get_by_role("combobox", name="انتخاب فصل")
            select.select_option("1")
            visible.get_by_role("heading", name="فصل دو").wait_for()
            select.focus()
            prevent = select.evaluate("""(el) => {
                const event = new KeyboardEvent('keydown', {
                    key: 'ArrowRight', bubbles: true, cancelable: true
                });
                el.dispatchEvent(event);
                return event.defaultPrevented;
            }""")
            assert not prevent and select.input_value() == "1"
            page.locator("body").click(position={"x": 5, "y": 120})
            page.keyboard.press("ArrowRight")
            visible.get_by_role("heading", name="فصل یک").wait_for()
            page.keyboard.press("ArrowLeft")
            visible.get_by_role("heading", name="فصل دو").wait_for()

            get_size = lambda: visible.locator(".chapter-body").evaluate(
                "(el) => parseFloat(getComputedStyle(el).fontSize)"
            )
            before = get_size()
            page.get_by_role("button", name="بزرگ‌تر کردن متن").click()
            assert get_size() > before
            for width in (320, 390, 1280):
                page.set_viewport_size({"width": width, "height": 780})
                assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")

            assert not [url for url in requests if url != local_file]
            browser.close()
        assert synthetic.read_bytes() == original
    print("Local-file EPUB preview: RTL/LTR, native select, arrows, text sizing, and mobile width passed.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("chrome", type=Path, help="Local verified Chrome Headless Shell")
    args = parser.parse_args()
    check_browser(args.chrome.resolve(strict=True))
