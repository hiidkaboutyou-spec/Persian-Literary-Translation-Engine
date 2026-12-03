# Cycle 14: PDF viewer clipboard and search gate

A page that renders cleanly can still lose the exact Persian text in a reader.
The tests below used the official generic PDF.js viewer and confirmed that its
clipboard and find behavior fail the current Persian text gate. Leave browser
PDF generation experimental. No viewer/compiler dependency is adopted here.

## What was measured

The one-page A5 payload contains five synthetic lines. Use a left-aligned
English control; place the other lines in right-to-left paragraphs and isolate
the URL and email left-to-right within their paragraph.

```text
English clipboard control
به باغ می‌رود.
نشانی https://example.com/rights-safe و editor@example.org.
پایانِ باغ روشن.
مُحَمَّد در باغ است.
```

The acceptance anchors are the English line, the URL, the email, the half-space
word `می‌رود`, and the two marked words `پایانِ` and `مُحَمَّد`. The latter
three must match in logical Unicode order, not merely look right on the page.
The unrelated search term `never-match-3901` is expected not to match.

The native Chromium print control and three experimental Typst PDFs all
displayed the prose and Latin spans legibly. The PDF.js viewer loaded one page
and each result was visually inspected. A trusted browser Copy event replaced
a known sentinel in the isolated clipboard. Separately, the viewer's find
controller used case-sensitive search with diacritics matching enabled.

| PDF producer | Exact Latin clipboard anchors | Exact Persian clipboard anchors | Exact Latin finds | Exact Persian finds |
| --- | ---: | ---: | ---: | ---: |
| Chromium 158.0.8127.107 native printing | 3/3 | 0/3 | 3/3 | 0/3 |
| Typst 0.15.1 tagged default | 3/3 | 0/3 | 3/3 | 0/3 |
| Typst 0.15.1 PDF/A-2u | 3/3 | 0/3 | 3/3 | 0/3 |
| Typst 0.15.1 PDF/UA-1 | 3/3 | 0/3 | 3/3 | 0/3 |

No run found the negative search term. Chromium's clipboard used some visual
order and lost the U+200C half-space. Poppler layout extraction retained that
half-space in the same Chromium sample, but moved the final word's combining
mark. In the Typst variants, visual alignment was good, but the clipboard
moved the half-space, reordered text, and changed combining-mark sequences.
This is evidence for one PDF.js viewer build, **not** a claim about Chromium's
own PDF extension, Word, Preview on macOS, or all PDF viewers.

## Reproduction bounds

- Use local, SHA-256-verified releases: [Chrome Headless Shell 158.0.8127.107](https://googlechromelabs.github.io/chrome-for-testing/)
  (Linux ZIP SHA-256
  `a471489f6d63a8bf235009d2a74f4465e9adff3c79eb8620602775a284b999af`),
  [PDF.js 6.5.438 generic distribution](https://github.com/mozilla/pdf.js/releases/tag/v6.5.438) (ZIP SHA-256
  `fcbe9ba21d9911843e3502adc178a7f549a524a4055f887bedc942e5490c6ba1`), and
  [Typst 0.15.1](https://github.com/typst/typst/releases/tag/v0.15.1)
  (Linux musl archive SHA-256
  `a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c`).
- Mark Chromium input `lang=fa dir=rtl`, keep the document sandbox enabled and
  use an A5 page with 18 mm margins, 18 pt serif text, and semantic `bdi` for
  Latin tokens. For the Typst comparison, set `lang: "fa", dir: rtl`, the same
  page and type sizes, Noto Sans Arabic with Liberation Serif fallback, and
  explicit English `text(dir: ltr, lang: "en", ...)` spans. Pass URLs/email
  as text strings: manuscript data is not Typst markup. Use respectively the
  default export, `--pdf-standard a-2u` and `--pdf-standard ua-1` from the
  [Typst PDF reference](https://typst.app/docs/reference/pdf/).
- In a sandboxed headless browser with no network egress, load the verified
  PDF.js generic viewer and local PDF. The experiment served only the local
  distribution and synthetic PDF via the DevTools pipe's request handler.
  Select the viewer's rendered text layer, issue Copy, and read the browser's
  disposable clipboard. Check the trusted Copy event and sentinel replacement;
  do not substitute DOM strings or raw PDF extraction for clipboard output.
  Test the six positive anchors and the deliberately absent control in find.
- Continue to compare PDF rendering, exact clipboard text, and find separately.
  A Tagged PDF flag, a successful PDF/A or PDF/UA compile, or a passing Latin
  control does not validate the Persian text. Try additional representative
  viewers before any release decision. Never feed an unpublished book into
  a third-party hosted diagnostic.
