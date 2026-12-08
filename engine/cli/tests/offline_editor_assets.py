"""Check the exact bytes trusted by the offline editor's CSP."""
import base64
import hashlib
from html.parser import HTMLParser
from pathlib import Path
import re

TEST = Path(__file__).resolve().parent
MODULE = TEST.parents[1] / "crates/project-engine/src/application/offline_editor_html.rs"
source = MODULE.read_text(encoding="utf-8")
for field, asset in (("SCRIPT_SHA", "editor.js"), ("STYLE_SHA", "editor.css"), ("WORKSPACE_SCRIPT_SHA", "workspace.js")):
    declared = re.search(rf'const {field}: &str = "(sha256-[^"]+)";', source)
    assert declared, f"{field} declaration is missing"
    asset_path = MODULE.with_suffix("") / asset
    # The HTML tokenizer canonicalizes line endings even on CRLF checkouts.
    normalized = asset_path.read_text(encoding="utf-8").encode("utf-8")
    digest = base64.b64encode(hashlib.sha256(normalized).digest()).decode("ascii")
    assert declared.group(1) == f"sha256-{digest}", f"refresh the trusted hash for {asset}"

# Every localized interface must expose the same interactive contract.
class EditorTemplate(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.controls = []
        self.jump = []
        self.root = None
        self.csp = None
        self.open_details = 0
        self.feed(path.read_text(encoding="utf-8"))
        assert self.open_details == 0, f"unclosed disclosure in {path.name}"

    def handle_starttag(self, tag, pairs):
        attrs = dict(pairs)
        if tag == "details":
            self.open_details += 1
        if tag == "html":
            self.root = (attrs.get("lang"), attrs.get("dir"))
        if tag == "meta" and attrs.get("http-equiv") == "Content-Security-Policy":
            self.csp = attrs.get("content")
        if tag == "a" and attrs.get("class") == "editor-jump":
            self.jump.append(attrs.get("href"))
        if "id" in attrs:
            keys = ("id", "type", "lang", "dir", "aria-describedby", "disabled",
                    "hidden", "multiple", "autocomplete", "accept", "role", "aria-expanded", "aria-controls")
            self.controls.append((tag, tuple((key, attrs[key]) for key in keys if key in attrs)))

    def handle_endtag(self, tag):
        if tag == "details":
            assert self.open_details > 0, "disclosure closes without an opening tag"
            self.open_details -= 1
        if tag == "main":
            assert self.open_details == 0, "disclosure must close before main"


templates = MODULE.with_suffix("")
fa = EditorTemplate(templates / "editor.html")
en = EditorTemplate(templates / "editor.en.html")
assert fa.root == ("fa", "rtl") and en.root == ("en", "ltr")
assert fa.controls == en.controls, "localized controls or manuscript directions drifted"
assert fa.jump == en.jump == ["#draft"], "both editors must link directly to the Persian text"
assert fa.csp == en.csp and "connect-src 'none'" in en.csp
