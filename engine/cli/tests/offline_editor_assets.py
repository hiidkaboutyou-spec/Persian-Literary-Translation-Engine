"""Check the exact bytes trusted by the offline editor's CSP."""
import base64
import hashlib
from pathlib import Path
import re

TEST = Path(__file__).resolve().parent
MODULE = TEST.parents[1] / "crates/project-engine/src/application/offline_editor_html.rs"
source = MODULE.read_text(encoding="utf-8")
for field, asset in (("SCRIPT_SHA", "editor.js"), ("STYLE_SHA", "editor.css")):
    declared = re.search(rf'const {field}: &str = "(sha256-[^"]+)";', source)
    assert declared, f"{field} declaration is missing"
    asset_path = MODULE.with_suffix("") / asset
    # The HTML tokenizer canonicalizes line endings even on CRLF checkouts.
    normalized = asset_path.read_text(encoding="utf-8").encode("utf-8")
    digest = base64.b64encode(hashlib.sha256(normalized).digest()).decode("ascii")
    assert declared.group(1) == f"sha256-{digest}", f"refresh the trusted hash for {asset}"
