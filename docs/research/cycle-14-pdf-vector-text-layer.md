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

## Run-boundary spacing: a narrower fix, not a passing PDF

A follow-up isolated the last failed sentence in the 9/10 Pango arm.
It regenerated both continuous paper sizes from the same 29 saved
edits using the canonical CLI, and changed only the representation of
the existing mixed paragraph in the disposable PDF. Readers were the
pinned PDF.js 6.5.438/Chromium 158 fixture reviewer and Poppler 25.03.0.
The experiment used pikepdf 10.18.3 offline to inspect and write copies,
not as an engine dependency. The synthetic expected text, other nine
positives, absent control, and quality thresholds were unchanged.

The browser's text layer exposed the Persian introduction, URL,
conjunction, email and full stop in their logical **item** order, but
discarded the blank-glyph text at the run boundaries when copying.
A5 copied the five items with no separator. ISO B5 also split the email
onto its own physical line, adding a newline in the clipboard. The
raw PDF already positioned visible spaces, so this is not evidence that
the editor dropped spaces or changed a protected token.

| Fixed synthetic variant | A5 full sentence Copy / Find / Poppler layout | B5 full sentence Copy / Find / Poppler layout |
| --- | --- | --- |
| 9/10 glyph-mark baseline and no-op stream rewrite | Fail / fail / fail | Fail / fail / fail |
| Paragraph-level logical `ActualText` alone | Fail / fail / fail | Fail / fail / fail |
| Wrong-side attachment to the Persian introduction | Fail / fail / fail | Fail / fail / fail |
| Correctly attached ordinary spaces on adjacent visible Persian glyph codes | Pass / pass / fail | Fail / pass / fail |
| Same alias with per-run or paragraph replacement text | Pass / pass / fail | Fail / pass / fail |
| Alias with geometry-only blank advance, or with the existing full stop represented with the email | Pass / pass / fail | Fail / pass / fail |

The result covered two baselines and twenty transformed copies.
A5 recovered exactly the full logical sentence in trusted clipboard
and Find while the alias alone rendered pixel-identically across all
four pages. B5 Find recovered the full sentence but exact Copy still
included the physical line break. Moving the period's Unicode meaning
to the neighboring email code while drawing its existing outline
restored that punctuation position in Poppler, but Poppler still
added spaces and omitted one at a run boundary. That outline change
affected 11 A5 and 13 B5 pixels at 115 dpi, all in the period region;
the other pages were identical. Removing the invisible blanks'
glyph semantics and preserving only their geometric advance did not
fix Poppler. Default and raw Poppler output were checked separately for
the baseline, alias, paragraph and punctuation controls, with no full
sentence recovered. All ten positive controls are required, so the
combined gate is still **blocked, 9/10** in both sizes.

This argues for separating text-run spacing, neutral punctuation, and
wrapped-paragraph semantics in further renderer work, without treating
one viewer's clipboard as the interchange contract. The experimental
CID aliases were restricted to known synthetic glyph runs, relying on
measured font codes and marked-content positions. They are not a
general PDF transformation or an instruction to rewrite canonical
Unicode. The [PDF Association's text and order techniques](https://pdfa.org/understanding-pdf-accessibility-techniques/)
describe replacement text and logical content order; the
[PDF.js ActualText issue](https://github.com/mozilla/pdf.js/issues/12237)
helps explain why tagging alone is not a cross-reader solution.
No dependency was adopted and no PDF, accessibility or release gate
was relaxed.

## Office and Typst are not a searchable Persian fallback

Two additional offline paths were tested on the same 29 checked Persian
paragraph edits in the synthetic book. Neither introduced a new runtime
dependency:

| Input and renderer | Paper / pages | Exact positives |
| --- | --- | --- |
| Canonical DOCX with contents → LibreOfficeDev 26.8.0.0.alpha0, tagged and requested PDF/UA-1 | A4 / 6 | 5 of 10 each |
| Saved chapter text → Typst 0.15.1, tagged defaults, PDF 2.0, and requested PDF/UA-1, with Vazirmatn NL | A5 / 4 and ISO B5 / 2 | 5 of 10 each |
| Same Typst template with Noto Sans Arabic, tagged defaults | A5 / 4 and ISO B5 / 2 | 5 of 10 each |

Every arm passed measured page count, outline, embedded Unicode font,
tagging, trusted clipboard acquisition and absent-control checks. In both
LibreOffice variants Poppler recovered the half-space anchor that PDF.js Copy
and Find missed. In all Typst variants all three missed that anchor.
All arms missed the exact kasra, combining marks, whole mixed Persian/Latin
sentence, and later Persian revision in all three measurements. The original
DOCX run text retained those characters. Rendered tagged pages were visually
inspected; looking legible did not prove the same text could be copied.
PDF/UA conformance was not independently certified.

These are two different layouts, not pagination equivalence to the
canonical HTML or a supported DOCX-to-PDF workflow. The Typst prototype
contains only a title, chapter headings, and saved prose; it does not
preserve the complete publishing structure. No route skipped an exact
control or promoted an office or typesetting renderer into the engine.

### Repeat the fixed comparison

Generate fresh inputs without requiring the optional HTML font profile:

```bash
tool=tools/pdf-quality-gate
work=/tmp/persian-pdf-comparison
python3 "$tool/make-fixtures.py" /absolute/path/to/literary-engine "$work" --comparison-inputs
cp "$tool/fixtures/typst-proof.typ" "$work/proof.typ"
```

The generated JSON manifests keep the original probes and the absent
control. Expected page/outline/font metadata is fixed for each renderer,
not inferred from the PDF that is being assessed. A different renderer
build or font set can legitimately change the page count but is a new
comparison arm, not a way to relax the established result.

For LibreOffice, use independent disposable profiles and an empty output
directory. The measured build identifier was
`2c87e51eeaa2b413ff4ae097b2705eea1995d8e5`. For the second run set
`PDFUACompliance` instead of `UseTaggedPDF`; see the [official CLI
filter parameters](https://help.libreoffice.org/latest/en-US/text/shared/guide/pdf_params.html).

```bash
mkdir "$work/office"
unshare --user --map-current-user --net "$(command -v soffice)" \
  "-env:UserInstallation=file://$work/office-profile" --headless \
  --convert-to 'pdf:writer_pdf_Export:{"UseTaggedPDF":{"type":"boolean","value":"true"},"ExportBookmarks":{"type":"boolean","value":"true"}}' \
  --outdir "$work/office" "$work/synthetic-book.docx"
```

For the independent Typesetting arm, use [Typst's 0.15.1 release](https://github.com/typst/typst/releases/tag/v0.15.1)
(Linux x86_64 musl archive SHA-256
`a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c`).
Use local verified Vazirmatn NL 33.003 regular/bold faces; first verify the
upstream WOFF2 assets and use FontTools plus Brotli to unwrap them as TTF
locally, without changing glyph coverage. The TTFs produced by this probe
were SHA-256 `9e1f43a85aa64433c323feb73924d5fd0abc9fa75effc1b3185d406550674903`
(regular) and `f1865ad4b26455a62361f78591d1a0b203d983c0cbefeb4633e3e9d83d318fea`
(bold). For the Noto control use the two matching Noto Sans Arabic faces,
select `--input 'arabic-face=Noto Sans Arabic'`, and use the matching
`-noto.json` manifest. The Latin face is Typst's bundled Libertinus Serif.

```bash
profile=a5  # also repeat for iso-b5
unshare --user --map-current-user --net /verified/typst compile \
  --ignore-system-fonts --font-path /verified/local-faces --root "$work" \
  --input profile="$profile" "$work/proof.typ" "$work/typst-$profile.pdf"
```

Repeat with `--pdf-standard 2.0` and `--pdf-standard ua-1` to separate
rendered output from requested format conformance. Run the existing
[actual PDF.js/Poppler reviewer](../../tools/pdf-quality-gate/README.md)
with the generated paper/renderer JSON manifest for each output. No tool
installation, executable discovery, or PDF is added to the runtime.


## Print-book layout is not a Persian text pass

The same stored synthetic edits were exercised with the book-style
cover, explicit chapter openings and pinned Vazirmatn. The optional
`--print-book` [diagnostic](../../tools/pdf-quality-gate/README.md)
builds the fixed acceptance manifest alongside the generated HTML.
The test used Chrome Headless Shell 158.0.8127.107, PDF.js 6.5.438
and independent Poppler, with no network in the print/review process.
At measurement time, the combined font and layout CLI was a staged
branch, not a released product.

| Layout | Sheet and pages | Actual outline pages | Bottom-center folios | Exact text controls |
| --- | --- | --- | --- | --- |
| A5 Compact Paperback | 420 × 594.96 pt, 5 pages | 1, 2, 4 | Cover none; ۲ through ۵ | 5/10 |
| ISO B5 Large Reading | 498.96 × 708.96 pt, 7 pages | 1, 2, 5 | Cover none; ۲ through ۷ | 5/10 |

Both retain tags, embedded Unicode font mappings and the exact Latin
tokens. In A5, half-space, kasra, combining marks, the full mixed line
and the later edited sentence each failed actual clipboard, Find and
independent extraction. B5 recovered the half-space in Poppler, but
not in the PDF.js clipboard or Find; the other four failures remained.
The absent control still reported zero matches. Both profiles are
blocked, notwithstanding the successful pagination and link targets. The raster review also
showed short carryover pages in the larger type profile; these
fixed paper/numbering checks do not qualify editorial page balance.

## Logical text in the writer is not interoperable clipboard text

Two more writer implementations used the **same 29 saved synthetic
paragraph revisions**, re-read from the project with
`make-fixtures.py --comparison-inputs`. The inputs were not renderer
retyped examples. Both used the static regular face of full Vazirmatn
v33.003 (upstream commit `83629f877e8f084cc07b47030b5d3a0ff06c76ec`;
TTF SHA-256 `b69fd4c680b8f3f225feabcc655a2c585d97627b8f5f5c0f9985e894069f3a56`).
Use of the full face here only keeps the Latin control in the same font;
this is not a proposed change to the application's preview font policy.

* [rtl-pdf 0.1.0](https://github.com/aland-omed/rtl-pdf) positions
  BiDi-resolved runs and adds line-level `/ActualText`. It did not
  produce tags or an outline for these inputs.
* [pdfnative 1.9.0](https://github.com/Nizoka/pdfnative) was exercised
  with tagged output, tagged output with `actualText: false`, and
  untagged output with its default run-level replacement text. The
  PDF/A-2u setting was a writer option, not a conformance claim
  verified by this experiment.

Each mode was run on A5, ISO B5 and a wide control (420×595, 499×709
and 700×1200 pt, respectively). Content, page sizes, 40 pt margins
and the 1.5 body line-height multiplier were kept fixed across modes;
page counts were 4/2/2. Chapters and headings were left to each
engine's pagination, so this is not the physical print-book layout
test. Both packages were isolated developer probes, installed by a
lockfile with scripts disabled and rendered without external network
access. Neither is used by the product or its CI.

| Writer arms (same result at all three widths) | Clipboard | PDF.js Find | Poppler | All three | pdfnative's own extractor |
| --- | ---: | ---: | ---: | ---: | ---: |
| rtl-pdf, per-line replacement text | 4/10 | 5/10 | 5/10 | 4/10 | 10/10 |
| pdfnative tagged with or without the run option | 4/10 | 4/10 | 5/10 | 4/10 | 10/10 |
| pdfnative untagged | 4/10 | 4/10 | 4/10 | 4/10 | 9/10 |

The pinned PDF.js 6.5.438 and Chromium 158 harness used trusted Copy,
the expected page, and the same exact strings as
[the book diagnostic](../../tools/pdf-quality-gate/README.md).
Independent extraction used Poppler 25.03.0. All negative controls
passed. In every arm the mixed URL/email sentence, the half-space,
kasra and stacked marks failed the three-way intersection. Even the
wide control did not rescue these examples. Tagged pdfnative outputs
passed the measured tag, outline, and embedded Unicode-font checks,
but PDF.js/Poppler still disagreed with the writer's own extraction.
Poppler raster review of both papers in the tagged pdfnative and
rtl-pdf modes (12 pages at 85 dpi) also showed visibly scattered Latin
letters in the tagged pdfnative experiment and a chapter heading left
at the foot of a page in rtl-pdf's B5 layout.

Do not adopt either as an alternate PDF writer on this evidence, use
producer-side extraction as a quality pass, or weaken the exact
clipboard and independent-reader gates. This rules out a drop-in
writer replacement for these controls; it does not rule out a
different future text-layer design.
