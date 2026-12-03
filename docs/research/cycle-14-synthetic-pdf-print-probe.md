# Cycle 14: synthetic PDF print feasibility

This is a reproducible **diagnostic**, not a PDF export feature. It tests the
current Book IR HTML (#175) with a rights-safe three-chapter, 60-paragraph
example. The fixture takes no input and reads no manuscripts. Tracks #138.

## What was observed

On Linux with Chrome Headless Shell 158.0.8127.107 and Poppler 25.03.0,
two runs in separate temporary browser profiles generated six Letter pages.
Their extracted text and layout matched between runs. This does not imply
binary reproducibility across dates or platforms; the PDF contains timestamps.

- Poppler found all 60 protected URLs, 60 email addresses, 240 ZWNJs and
  three scene markers. The selected text was Unicode and the embedded fonts
  reported Unicode mappings. No active URL annotations or JavaScript were
  present; printable links and bookmarks were not tested as features.
- Visual inspection of the six rendered pages found intact right-to-left
  text and no obvious overlap or truncation in this fixture. A scene marker
  started page 2 and the last page was sparse. This is not a designed book
  layout, and it fails the scene-break placement requirement.
- Extraction is **not exact**: Poppler returned `نمونٔه` for `نمونهٔ` and
  `پایاِن` for `پایانِ`. Mixed-direction extraction also introduced
  directional controls and repositioned some spaces and punctuation.
  MuPDF's extraction order for mixed runs differs from Poppler's. Compare
  logical text, not just intact URL counts or rendered pixels.
- The generic serif stack used a mix of Type 3 and TrueType subsets.
  Synthetic-only CSS overrides for Noto Naskh Arabic and Noto Sans Arabic
  each yielded TrueType subsets and kept the protected tokens; neither
  fixed the combining mark order in Poppler. No fonts are bundled or
  designated as approved by this experiment.

## Reproduce the baseline (Linux, synthetic input only)

Use an already vetted, pinned Chrome Headless Shell installation and
Poppler. Keep Chromium's sandbox enabled. If Linux user and network
namespaces are unavailable, stop rather than disabling isolation. This
diagnostic isolates network access; a product render worker still needs
an explicit filesystem allowlist and CPU, memory, and output limits.

```bash
# From the repository root. Set CHROME_SHELL to the absolute binary path.
set -eu
: "${CHROME_SHELL:?Set an absolute path to the vetted Chrome Headless Shell}"
out=$(mktemp -d)
mkdir -m 700 "$out/home" "$out/cache" "$out/profile"
cargo run --locked --manifest-path engine/Cargo.toml -p document-engine \
  --example synthetic_print_probe >"$out/book.html"
outer_net=$(readlink /proc/self/ns/net)
timeout 40s unshare --user --map-current-user --net bash -ceu '
  test "$(id -u)" != 0
  test "$(readlink /proc/self/ns/net)" != "$4"
  test "$(awk -F: "NR>2{print \$1}" /proc/net/dev | tr -d " ")" = lo
  unset http_proxy https_proxy all_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY
  export HOME="$2/home" XDG_CACHE_HOME="$2/cache"
  exec "$1" --disable-dev-shm-usage --no-pdf-header-footer \
    --user-data-dir="$2/profile" --print-to-pdf="$2/book.pdf" "$3"
' _ "$CHROME_SHELL" "$out" "file://$out/book.html" "$outer_net"
pdfinfo "$out/book.pdf"
pdffonts "$out/book.pdf"
pdftotext -layout "$out/book.pdf" "$out/book.txt"
pdftoppm -png -scale-to 1200 "$out/book.pdf" "$out/page"
printf 'Synthetic results: %s\n' "$out"
```

[Chrome's native printing](https://developer.chrome.com/docs/automation-and-testing/headless-cli)
is a useful control with no additional script. [Paged.js](https://pagedjs.org/en/documentation/4-how-paged.js-works/)
remains a candidate for shared paginated preview and book furniture. It
adds a JavaScript pagination pass that would need a separately reviewed
offline bundle and an isolated print worker; it is not included here.

Before enabling PDF: agree on licensed font assets and exact versions,
define approved shared typography tokens, pin the print environment,
resolve or explicitly validate logical-text extraction across representative
PDF viewers, and add chapter/scene/pagination and visual regression checks
on representative rights-safe books. Do not add PDF to advertised export
formats based on this study.
