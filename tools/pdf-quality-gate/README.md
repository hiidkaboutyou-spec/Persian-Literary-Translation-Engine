# Synthetic Persian PDF quality diagnostic

This diagnostic exercises **actual PDF.js clipboard and Find**, checks
independent Poppler text extraction per page, and rejects broken outline,
tagging, font embedding or page-count expectations. It does not publish a
PDF, prove PDF/UA, qualify other PDF readers, or turn browser printing into
a supported export. Use only the controlled synthetic fixture generated
here. Never load a manuscript, an external PDF, or a signed-in profile.

## Reproduce the two book previews

Use Python 3, Node 20+, Poppler tools (pdfinfo, pdffonts, pdftotext and
pdftoppm for visual inspection), and a local CLI build with
`project editor-html`, `project editor-apply`, and the paper and font
options for `project preview-html`. The builder creates a new disposable
project using the credential-free EchoProvider and edits it through the
application. It creates no profile, project or manuscript outside its new
work directory.

Use locally unpacked, SHA-256-verified releases:
[Chrome Headless Shell 158.0.8127.107](https://googlechromelabs.github.io/chrome-for-testing/)
(Linux ZIP `a471489f6d63a8bf235009d2a74f4465e9adff3c79eb8620602775a284b999af`)
and [PDF.js 6.5.438 generic](https://github.com/mozilla/pdf.js/releases/tag/v6.5.438)
(ZIP `fcbe9ba21d9911843e3502adc178a7f549a524a4055f887bedc942e5490c6ba1`).
Neither download is bundled or required by ordinary project builds.

```bash
tool=tools/pdf-quality-gate
work=/tmp/persian-pdf-synthetic-test
chrome=/absolute/path/to/chrome-headless-shell
pdfjs=/absolute/path/to/verified/pdfjs-dist
python3 "$tool/make-fixtures.py" /absolute/path/to/literary-engine "$work"

profile=compact-paperback            # also run large-reading
unshare --user --map-current-user --net "$(command -v node)" \
  "$tool/print-fixture.mjs" "$chrome" "$work/$profile.html" "$work/$profile.pdf"
unshare --user --map-current-user --net "$(command -v node)" \
  "$tool/review.mjs" "$chrome" "$pdfjs" "$work/$profile.pdf" \
  "$tool/fixtures/$profile.json"
pdftoppm -r 85 -png "$work/$profile.pdf" "$work/$profile-page"
```

The Chrome sandbox stays on. Both browser commands require a Linux
network namespace with no external interfaces or routes. Use the
DevTools pipe, not an HTTP server or debugging port. Printing accepts
only the generated HTML, serves it under a local intercepted origin with
scripts and external resources disabled, and never overwrites a file.
Review only serves approved paths in the verified viewer distribution
and the selected synthetic PDF. Copy requires a trusted input event
and clipboard sentinel replacement; every synthetic page has selectable
content. Find requires exactly one hit on the expected page, none
elsewhere, and zero matches for the negative control. The report
contains only check names, counts and synthetic fixture identifiers,
never captured clipboard or extracted text.

Exit codes: **0** means this fixture passed every measured check;
**1** means a completed review blocked the fixture; **2** means the
review could not complete. All are distinct from a release decision.
Visually inspect all rendered pages independently. Current browser
printing can pass every structural check and still block on text.
See the [multi-page measurements](../../docs/research/cycle-14-pdf-vector-text-layer.md). The
[run-boundary comparison](../../docs/research/cycle-14-pdf-vector-text-layer.md#run-boundary-spacing-a-narrower-fix-not-a-passing-pdf)
separates exact clipboard, search, and independent extraction results.

## Check the book-style print layout

With a CLI that supports both `--font-profile vazirmatn` and
`--chapter-layout print-book`, add `--print-book` to the fixture builder.
It uses the same saved edits and emits independently fixed review
expectations for each paper size. Nothing about the slower text gate is
relaxed.

```bash
work=/tmp/persian-print-book-synthetic-test
python3 "$tool/make-fixtures.py" /absolute/path/to/literary-engine "$work" --print-book
# Run for compact-paperback and large-reading.
profile=compact-paperback
unshare --user --map-current-user --net "$(command -v node)" \
  "$tool/print-fixture.mjs" "$chrome" "$work/$profile.html" "$work/$profile.pdf"
unshare --user --map-current-user --net "$(command -v node)" \
  "$tool/review.mjs" "$chrome" "$pdfjs" "$work/$profile.pdf" \
  "$work/$profile-review.json"
```

In this mode, the review checks the physical sheet dimensions on each
page, no bottom-center folio on the cover, Persian-numbered bottom-center
folios on later pages, and the actual PDF outline destinations of the
cover and both chapter openings. The raster review and searchable-text
checks stay separate. A PDF that looks right but copies the wrong Persian
characters still reports `blocked`.

`node --test tools/pdf-quality-gate/contract.test.mjs` checks the
decision contract using only Node's standard library. The isolated
Chrome/Poppler experiment is deliberately not a runtime dependency
or a substitute for native viewer and accessibility review.
