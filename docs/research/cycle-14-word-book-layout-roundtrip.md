# Cycle 14: editable Word book layout and re-import

## User outcome

An editor opening the canonical DOCX needs a readable book rather than a
sequence of flat text pages. Every previously exported heading had the
top-level chapter style, so nested sections forced page breaks. The document
also had no dynamic page field. Importing the output back made the duplicate
cover and all subheadings into extra chapters; a styled custom scene marker
came back as prose.

- The canonical Book IR exporter now emits named chapter/subheading/scene
  styles. Top-level chapters start pages; nested headings keep with their
  next paragraph and remain discoverable as outline levels. Word section
  headings use logical start in an RTL paragraph.
- A real PAGE field in the centered default footer numbers the physical pages.
  No first-page footer is configured for the title page, so the first chapter
  displays page 2 in a book with a one-page cover. This is not a TOC field.
- DOCX re-import suppresses a leading Title paragraph only when it matches
  actual core title metadata and other text exists. Subordinate heading level
  and a styled scene ornament survive as optional DOCX source metadata. A
  DOCX with no Heading1 uses its least-nested named heading as chapter level.
  Other source formats and stored manifests without these optional fields do
  not need migration.
- A local manual edit to an imported nested heading retains its level and
  stable project paragraph identity. The same saved edit appears at the
  proper depth in HTML and survives DOCX export and re-import. This does not
  claim cross-file preservation of every imported ID or lossless arbitrary
  Word formatting. The legacy flattened export path does not add a footer.

## Verification

Run the exact project integration test
`application_word_subheading_edit_keeps_structure_in_preview_and_reimport`
and the document-engine test
`canonical_word_book_has_reflowing_page_numbers_and_distinct_heading_levels`.
The first runs import → analysis → local deterministic translation → a saved
Persian heading edit → HTML preview → Word export → ingestion again.

Generate the separate synthetic visual fixture from `engine`:

```sh
cargo run --locked -p document-engine --example synthetic_word_layout -- /tmp/book-layout.docx
```

With a fresh, isolated LibreOffice profile and no network, convert that fixture
to PDF for visual QA only. Inspect the blank-footer cover, the level-two heading
and scene marker on the first chapter page, and the final chapter. Correct
output has three A4 pages and visible dynamic footer values 2 and 3. Check
the exact link/email substrings and half-space against the original text
without substituting this for native Microsoft Word validation. Page furniture
uses a [WordprocessingML footer relationship](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.footerreference)
and a [simple field](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.simplefield).

No manuscript was uploaded. This is not a PDF export feature, a browser
editor, a generated TOC, a native Word sign-off, or a release.
