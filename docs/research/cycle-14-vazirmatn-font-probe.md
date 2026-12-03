# Cycle 14: pinned offline Persian font probe

**Decision:** Vazirmatn Non-Latin is a viable font candidate for an opt-in
offline preview, not a fix for searchable/copyable Persian PDF. Keep the
default preview and production capabilities unchanged while the PDF gate
remains open.

## Asset and license evidence

The publishing roadmap already lists Vazirmatn. The two unmodified WOFF2
faces came from the [upstream v33.003 release](https://github.com/rastikerdar/vazirmatn/releases/tag/v33.003),
tag target commit `83629f877e8f084cc07b47030b5d3a0ff06c76ec`, under
`misc/Non-Latin/fonts/webfonts/`. Both contain 391 mapped code points,
including the fixture's Persian letters, combining marks, Persian digits and
U+200C. Neither maps ASCII letters. Both declared `OS/2.fsType = 0`.
The Git object hashes matched the upstream tree for both faces and the
[OFL notice](https://github.com/rastikerdar/vazirmatn/blob/83629f877e8f084cc07b47030b5d3a0ff06c76ec/OFL.txt).

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `Vazirmatn-NL-Regular.woff2` | 21,864 | `8d21b72e1b91a6d8da4ea29156cb40365ba1118f80bf3653a0264e5d3b963047` |
| `Vazirmatn-NL-Bold.woff2` | 22,308 | `dddbdf6b2687fd4f7c11ee72d23bb3569ab07cc9d67b792f41c6f7db7b2301e0` |
| `OFL.txt` | 4,391 | `17e355067c8284f47743a1ee3b1ef7ff684ff0601eda357f9353b10b3016ab31` |

If these assets are bundled in a later change, carry their unmodified upstream
license notice and byte hashes. The present note does not ship either font,
change the renderer's CSP, or add a runtime download.

## Controlled comparison

Render the repository's `document-engine/examples/synthetic_print_probe.rs`
on the existing `compact-paperback` and `large-reading` profiles. Native
[Chrome Headless Shell](https://googlechromelabs.github.io/chrome-for-testing/)
158.0.8127.107 printed them with sandbox enabled and no network egress. For
the font trial only, add the two data-URL `@font-face` rules for normal weights
400 and 700, append `font-src data:` to the diagnostic HTML's existing CSP,
and retain `serif` on the protected left-to-right runs. The HTML body was
byte-identical to the control, with no external loads or active PDF links.

| Trial | Control pages | Vazirmatn pages | Exact URL / email / half-space counts | Scene markers |
| --- | ---: | ---: | --- | ---: |
| A5 compact paperback | 10 | 10 | 60 / 60 / 240 in both | 3 in both |
| ISO B5 large reading | 11 | 12 | 60 / 60 / 240 in both | 3 in both |

Both Vazirmatn weights were actually embedded in the resulting PDFs. All 22
font-trial pages were inspected: the prose stayed joined and right-aligned,
the Latin spans stayed legible, and each visual scene break had adjacent
text on the same page. B5's change in pagination is expected when metrics
change and must remain visible to the reviewer. Substituting Vazirmatn did
not make Poppler layout extraction return the marked word `پایانِ` in exact
logical order. Do not infer a browser clipboard/search pass from this test;
see the independent [viewer evidence](cycle-14-pdf-viewer-copy-search.md).
