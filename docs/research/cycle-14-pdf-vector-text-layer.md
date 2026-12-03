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

## Canonical multi-page preview check

The [optional synthetic diagnostic](../../tools/pdf-quality-gate/README.md)
builds a real persisted project with EchoProvider, edits 29 paragraphs
through the application interface, and prints its canonical HTML with
the two proposed paper profiles and pinned Vazirmatn. It exercises a
true clipboard event on each page, actual Find page counts, and
independent Poppler extraction. The local test composed the pending
print profile, font, outline and offline editor changes; it is not
evidence that those changes are already released.

| Chromium 158 tagged print from saved Book IR | Rendered pages | Structural checks | Exact mixed and Persian text gates |
| --- | ---: | --- | --- |
| A5 Compact Paperback | 4 | Pass | Blocked |
| B5 Large Reading | 5 | Pass | Blocked |

The visible pages were inspected. Both sizes had language metadata, a
title and two chapter bookmarks, regular/bold Vazirmatn and Latin
fallback embedded, and no obvious clipping in the synthetic books.
English, URL/email tokens, ISBN and the Persian year remained exact in
both profiles. Both failed clipboard and Find on the half-space word,
two marked words, the complete mixed line, and an edited sentence in
chapter two. Poppler likewise failed those controls on the reproduced
PDFs. The deliberate negative control passed. The outlines and the presence of tagging alone did not repair
text; native Chromium content already contains ActualText and
ReversedChars entries.

Separately, on the one-page vector control from above, adding logical
ActualText to each invisible run kept PDF.js exact and made the three
Persian anchors and the full mixed line extract correctly in PyMuPDF.
The same variant lost the exact Persian words in Poppler. Adding a
ReversedChars marker (alone or alongside ActualText) did not resolve
this reader disagreement. The [PDF Association's ActualText guidance](https://pdfa.org/understanding-pdf-accessibility-techniques/)
explains the use of Span for extractable replacement text, but does not
guarantee identical reader behavior. This is a useful candidate for
controlled layer research, not a basis for shipping a browser-specific PDF.

### Reader disagreement at smaller text units

Splitting the diagnostic text layer into word-sized Unicode mappings
rather than whole-line mappings did not resolve the interoperability
problem. All five layout/order variants passed the actual PDF.js
clipboard and find fixture. Poppler's layout extraction recovered all
three marked/half-space Persian anchors in the two separately positioned
word variants, but not the complete mixed-direction sentence. Applying
logical ActualText to the Persian words instead made those three
anchors readable in PyMuPDF and lost them in Poppler layout extraction.
Whole-line ActualText wrapped in embeddings, overrides, isolates or
direction marks did not resolve the difference in Poppler's layout,
default, or raw extraction modes. Keep these as renderer-comparison
controls, not as evidence of a robust interchange or a product PDF
feature.

## Independent Pango renderer and a bounded glyph-code probe

A second renderer gives the same visible-book versus selectable-text
failure. [WeasyPrint 70.0](https://github.com/Kozea/WeasyPrint/releases/tag/v70.0)
was run **only on repository-generated synthetic HTML**, with Pango 1.56.3,
pydyf 0.13.0, checksum-pinned Vazirmatn, no network namespace routes and
a data-URL-only fetcher. Source text came from actual stored project edits,
not individually rewritten samples. Both ordinary tagged and requested
PDF/UA-1 outputs have the expected A5/B5 sizes and 4/5 pages, embedded
fonts, and a title/two-chapter outline. A requested PDF/UA variant is not
evidence of accessibility or PDF/UA conformance.

On both paper sizes, the unchanged renderer missed the same five
complete positive controls as the earlier Chromium print. The marks
control is findable with diacritics on in PDF.js, but still fails actual
clipboard and Poppler. The known absent-string control still passes.

| Disposable comparison, per paper size | Exact positives in all three primary checks |
| --- | ---: |
| Stock WeasyPrint, tagged or PDF/UA-1 requested | 5/10 |
| Distinct PDF codes for colliding glyph/text pairs only | 5/10 |
| Preserve the joiner as a visible-outline-neutral alias, alone | 5/10 |
| Map the joiner with a neighboring visible glyph in the viewer-tested order | 6/10 |
| Also separate the visible outlines of positioned combining marks from the base glyph's text | 8/10 |
| Also handle a base and combining mark already fused by shaping | 9/10 |

The three primary checks are the existing gate: actual PDF.js clipboard
and Find, plus independent Poppler layout extraction. PDF.js skips a
glyph if its mapping is composed only of invisible format controls. In
the fixture, Pango can skip a zero-advance joiner or emit a combining mark
with a separate vertical offset; PDF readers may separate the mark from
its base despite a correct visual rendering. Giving one visible glyph
code a narrowly grouped text mapping restored those controls in the
measured readers. This is not a general instruction to reorder Unicode
in the manuscript. Apply it only as an experimental renderer behavior,
not in Book IR, DOCX/EPUB, or the user's source text.

The 9/10 arm changed only 86/96 pixels on two of four A5 pages and
126/48 on two of five B5 pages at 115 dpi in MuPDF. The remaining pages
were pixel-identical and all nine pages were visually inspected. A compact
CID map limited PDF size growth to about 1.6 KiB per
book. MuPDF recovered the three word controls, but not the complete
edited sentence verbatim; pypdf did not retain the corrected words in
this arm. The full mixed Persian/Latin sentence continued to fail exact
copy and Find, and independent extraction, while the URL and email were
themselves intact. Making the HTML whitespace nonbreaking or preformatted,
adding isolates or moving the full stop into the Latin direction did not
produce a complete Poppler/MuPDF result. The B5 large-reading version also
wraps the mixed sentence across two lines.

The upstream [shared-glyph mapping issue](https://github.com/Kozea/WeasyPrint/issues/2841)
is relevant background; a CID alias by itself is insufficient in this
fixture. The synthetic result warrants iterating on logical mixed-run
spacing, line wraps, and cross-reader extraction. It does **not** justify
adopting WeasyPrint, bundling a patched dependency, altering the release
threshold, or making PDF export available. A supported writer still
needs stable semantic order and accessibility across native readers.
