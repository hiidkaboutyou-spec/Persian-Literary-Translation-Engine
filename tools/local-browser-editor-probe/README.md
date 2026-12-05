# Local browser editing proof

Developer experiment, not part of the production web, desktop, CLI release,
or Phase 30 review surface. The default CLI and the detached no-network
HTML editor are unchanged. The proof does not install software, start a
background service, deploy a site, or grant browser access to local files.
Do not use production books, reachability proxies, a shared computer, or a
tunnel. Always use the repository's synthetic fixtures.

A person explicitly starts the separate experimental executable on the same Unix
computer as their browser. A private session starts on one chapter unless
the person explicitly passes a range of up to eight already translated
chapters, for example `local-browser-editor-probe ./synthetic-book 1 --through 2`.
The range is checked before listening and remains fixed for the session.
It never includes a different project or an unselected chapter. Title and
paragraph writes call the same checked Rust application methods as the
other adapters. Original draft
bases stay attached across an independent save/refresh, so stale prose and
changed-and-restored titles are rejected rather than silently rebased.
A chapter title is the only structural edit; this is not a full editor.

## Reproduce

Build each target from the repository root. The ordinary CLI still builds
from its original manifest and lock. The proof has its own unpublished
Cargo workspace, manifest, and lock, and is not included in release builds.

```bash
cargo build --locked --manifest-path engine/Cargo.toml -p literary-engine
cargo build --locked --manifest-path tools/local-browser-editor-probe/Cargo.toml
```

From the repository root, run the local harnesses with a separately
installed Playwright Python environment and an explicit, verified Chrome
Headless Shell. They construct their own temporary projects and use
EchoProvider; neither takes an arbitrary source manuscript argument.
The EPUB proof uses the checked-in EPUB and the repository's pinned
[EPUBCheck installer](../epubcheck-validator/README.md).

```bash
probe=tools/local-browser-editor-probe
bin="$PWD/engine/target/debug/literary-engine"
chrome=/verified/chrome-headless-shell
python3 "$probe/check_session.py" "$bin" "$PWD/$probe/target/debug/local-browser-editor-probe" "$chrome"
python3 "$probe/check_epub.py" "$bin" "$PWD/$probe/target/debug/local-browser-editor-probe" "$chrome" "$PWD"
python3 "$probe/check_range.py" "$bin" "$PWD/$probe/target/debug/local-browser-editor-probe" "$chrome"
```

For separately installed Playwright Firefox and WebKit, pass `firefox` or
`webkit` as the fourth argument to `check_session.py`. This selects the installed Playwright build; the explicit
Chrome executable is ignored for those engines. Linux WebKit evidence is
not Safari evidence. The test routes nonlocal page requests to a deny rule;
it does not assert an OS-level egress sandbox.

## What this measures

- True browser edits and saves of Persian prose and a mixed-script chapter
  title, without an edit file download, followed by opening a fresh tab.
- Two browser tabs can independently edit and save two selected chapters.
  A tab must finish saving or discard its drafts before switching. A failed
  switch does not replace the previous snapshot, and a save reloads the same
  chapter. Native project HTML, DOCX and EPUB exports include both titles
  and revisions while the third, unselected chapter remains unchanged.
  The EPUB test checks original heading destinations and EPUBCheck.
- Stale prose and title drafts retained and rejected across independent
  saves. Real Word heading, live contents field and cached link, EPUB title
  and contents link, and HTML all derived from saved state.
- A session cannot be redirected to a same-ID copy by an ordinary local
  project folder move and restore. This is not a guarantee against a
  malicious local process racing filesystem operations.
- The end button is disabled for a tab's unsaved drafts. Closing a session
  stops the listener for all its tabs. A tab with failed saves still has
  its draft text; no promise of recovery after closing the tab itself.

## Boundary and remaining review

No file routes, remote assets, external origin access, or navigation
beyond the explicit chapter range. An exact loopback origin, an expiring privately opened
capability, same-origin request metadata, fixed names and methods, bounded
requests/responses and bounded simultaneous connections are required. The
private launch URL is shown only in the foreground terminal. Do not copy
it into messages, logs, or issue descriptions. The app drops it from the
visible URL once open, does not send it as a referrer, and does not explicitly store
it in browser storage. The OS account and local processes are trusted.
This is not suitable for a public or shared host.

Hyper's HTTP/1 server feature and its runtime adapter are confined to
the separate proof workspace. The ordinary engine manifests and lock remain
byte-for-byte unchanged. These are candidates, not an approved runtime
architecture. No external runtime transit or hosting is added. Re-review
dependency advisories, distribution and platform behavior before promotion.

The evidence from Chromium, Firefox and Linux WebKit does not establish
native Safari, native Word, release signing, or searchable Persian PDF
readiness. Do not merge this experiment into a release surface on the
strength of these smoke tests alone.
