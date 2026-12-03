# Cycle 14: isolated vector-PDF text-layer comparison

The original five-line synthetic fixture now passes **actual PDF.js copy
and find** in one diagnostic variant. It does not pass all readers and
is not an export implementation. Keep the publication gate blocked.

## Experiment

Keep the visible shaping independent of the selectable text. Render the
same five lines as the [XeTeX control](cycle-14-pdf-viewer-copy-search.md).
Use Ghostscript 10.05.1 with `-dSAFER -dNoOutputFonts` on that local
synthetic PDF to keep styled outlines but remove the original text objects.
With pypdf 6.21.4 and fontTools 4.61.1, add invisible text rendering mode
3, a Type 0 Identity-H font and explicit ToUnicode mappings, with each
test run positioned in its measured line box. Render the outlined page
and the overlaid page at 115 dpi in Poppler 25.03.0: the 951×1345 output
pixels are identical. In this experiment the font is the system OFL Noto
Naskh Arabic regular build (SHA-256
`8c67eaa2f0086872628fc3f7f760386f83c8be5c5e9a1ba3a38891237b2ac7cb`).
No such layer or dependency is added to the product.

Use the same pinned generic PDF.js 6.5.438 and sandboxed Chromium
158.0.8127.107 as the original test, with no egress. Serve only the
local synthetic PDF and the verified viewer distribution through a
DevTools pipe. Copy must be a trusted input event that replaces a known
clipboard sentinel. Find must produce a positive page match with
diacritics matching enabled; a separate absent-string control must not
match. Do not equate viewer text collection with clipboard behavior.

| Candidate mapping | PDF.js exact Persian clipboard anchors | PDF.js Persian finds |
| --- | ---: | ---: |
| Glyph-sized mappings in logical order | 0/3 | 0/3 |
| Glyph-sized mappings in reversed code-point order for the RTL runs | 1/3 | 1/3 |
| Whole-line mappings in logical order | 0/3 | 0/3 |
| Whole-line mappings with grapheme clusters reversed | 1/3 | 1/3 |
| Whole-line mappings with code points reversed in the three RTL control lines | 3/3 | 3/3 |

The last variant initially copied the Latin tokens but placed them before
the Persian introduction. A separately treated mixed-direction line
mapped a short RTL run in viewer-tested order while keeping both Latin
tokens whole, separated, and ordered. With that line in place, all six
word-level controls and the complete mixed sentence passed both actual
clipboard and find with one hit each. The absent control produced no
hit. The copied five lines and page number match the fixture exactly.

## Why this remains blocked

- Poppler layout extraction recovered all three exact Persian anchors and
  both exact Latin tokens, but emitted direction controls and changed
  structural spacing in the mixed line. PyMuPDF 1.26.6 did not recover
  the three exact Persian anchors in this variant; neither did pypdf's
  regular extraction. Reader behavior materially differs.
- These are hand-positioned single-page test runs derived from a
  known fixture, not a writing direction rule. Reversing code points
  in canonical manuscript text, or blindly reversing arbitrary PDF
  text, is not a solution. Digit runs, line breaking, nested
  directional isolates, Arabic marks, URLs, links and bounding boxes
  must be handled through a measured extraction/layout contract.
- Visible text is outlined. Font hinting/print size, selection
  geometry, screen-reader tagging, links/bookmarks, and interoperability
  with native PDF viewers remain unverified. An invisible text layer
  is not an accessibility or PDF/A claim.

Next: validate marked words, punctuation and mixed Persian/Latin selection
across a real multi-page synthetic Book IR preview and independent PDF
readers. Prefer proper logical text mappings and native accessible export;
consider separate visual/text layers only if the independent reader,
layout, size and accessibility gates can all be met. No production PDF
capability or release approval follows from this control.
