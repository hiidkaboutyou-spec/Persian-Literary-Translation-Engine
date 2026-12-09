# Persian Publishing Engine

## Release-readiness checkpoint (2026-12-09)

This is a checkpoint, not a release approval. Main supports a local desktop
and offline-browser publishing workflow. The browser workspace is a private
snapshot of a completed translation, not a hosted service or the saved
project itself.

| User workflow | Available on main | Still required for launch |
| --- | --- | --- |
| Review and edit the translation | From the desktop, save a [private browser workspace](../desktop/README.md#edit-in-your-local-browser). Search the chapter list, draft Persian paragraphs and editable titles, and bring a downloaded draft back through **Review offline edit** and explicit apply. Stale edits are rejected as a unit. ([#334](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/334), [#337](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/337)) | In-browser canonical persistence and structural editing are not part of this local workflow. Independent literary review remains separate from deterministic checks. |
| Preview and choose paper size | Standalone offline HTML from the saved project, with optional A5 or B5 print styling. ([#182](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/182)) | The interactive book-design surface and finalized layout/type profiles. Print preview is not certified PDF export. |
| Continue in Word | Editable DOCX includes structural headings, a contents field, page setup and scene markers. Synthetic export and re-import exercise saved Persian revisions; the desktop distinguishes intact older copies from missing or changed copies. ([#187](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/187), [#338](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/338), [#340](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/340)) | On the release candidate, click TOC entries in native Microsoft Word, update the entire table, save a separate copy, reopen and retest navigation. OOXML checks and LibreOffice do not replace this review. |
| Read and re-import EPUB | Source-aware round trip for imported EPUB. Plain TXT and the [verified prose Markdown profile](#epub-requirements) can author a new reflowable EPUB. An unsupported Markdown structure stops EPUB export without blocking Word output. ([#174](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/174), [#336](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/336)) | This does not reconstruct arbitrary Word, Markdown or PDF layouts as EPUB. Keep EPUBCheck and verify navigation, links and applicable source structure on the candidate. |
| Search, select and copy from PDF | A repeatable [synthetic PDF diagnostic](../tools/pdf-quality-gate/README.md), not a supported PDF writer. | The [canonical Persian PDF gate](research/cycle-14-pdf-vector-text-layer.md) remains open. Legible rendering and a usable outline do not establish exact copy and search. |

The CLI's [tagged release workflow](../.github/workflows/release.yml) and the
ad-hoc-signed Apple Silicon CI bundle do not certify the full product or
install it on a user's Mac. Public macOS distribution requires Developer ID
signing and notarization. Verify applicable publication and human review
gates on the exact release candidate. Run locally with synthetic or
explicitly authorized material and keep unpublished manuscript text out of
repository workflows and issue attachments.

## Product goal

The product must not stop at "translated text". It must turn a translated manuscript into a professional Persian book with correct RTL behavior, Persian orthography, reliable mixed Persian/Latin text, publication-grade layout, and editable outputs.

Replacing a source does not make an older review actionable. Run analysis again.
If the new source has a different manuscript identity, the previous review is
kept privately in the project's `review/archive` folder, and the new manuscript
starts with independent review decisions. The project canon is not deleted.

A single structured **Book IR** in the saved local project is the source of
truth for chapters, paragraphs, inline runs, scene breaks, notes, images,
captions, headings, metadata, and approved typography decisions. The current
HTML, DOCX and supported EPUB paths read from that same model. A future PDF
writer and canonical browser editor must preserve that boundary.

## Editability contract

In the desktop Translation Editor, **Find in this chapter** locates exact
source or translation text, including unsaved edits. Enter moves to the next
matching paragraph and Shift+Enter moves to the previous one. Search stays in
the current chapter and does not change or save the manuscript. Use **Previous
chapter** or **Next chapter** to move relative to the displayed chapter, or
enter a chapter number to jump. Drafts remain visible if opening another
chapter fails; a successful move uses the usual discard confirmation.
Use **Review unsaved edits** before reloading or after a save conflict to
select exact draft title and paragraph text, including blank lines and
Persian half-spaces. The private dialog lists only changed fields, shows the
proposed paragraph split, and does not save or copy anything automatically.
**Refresh and keep drafts** loads the same saved chapter under the same
source/run identity. If the saved title or paragraphs you changed still match
their original text, split state and revision counters, unrelated saved
changes appear while your changes remain unsaved. On any overlap, changed
generation or read error, nothing moves. For overlapping edits in the same
source/run, expand **Compare saved versions** to select the original and latest
saved values for just the conflicting fields alongside your unsaved text.
A revision can conflict even if it returned to the original wording.
Choose **Keep my version as a draft** or **Use latest saved version** for
each overlap. **Apply choices to editor** re-reads the exact reviewed
snapshot before carrying the selections and unrelated drafts to it. If
anything changed meanwhile, the original editor is untouched. Applying
choices never writes a revision; only the next explicit checked save does.

The standalone chapter editor can also draft the published chapter title
when its source heading can be edited safely. The title alone, or the title
and edited paragraphs, travel in a version 4 packet and save together after
the usual checked apply. Older text and split packets still work. A title
that changed and then changed back is still stale. For source EPUB, keep
the original heading markers and anchors. The browser does not save a
title while you type.

In the standalone browser chapter editor, **Open this chapter’s draft
files** restores one or more packets previously downloaded from that
editor. Select them locally in a page for the same project and chapter.
If any addressed saved paragraph changed, a draft disagrees, or a file
cannot be read, the entire selection is rejected without overwriting a
draft. Matching duplicate changes are counted once. You can select up to
64 files totaling 4 MiB; the combined draft still has the original
64-paragraph and 2 MiB packet limits. A failed selection identifies
the affected file by its selection order, or both file numbers when
drafts disagree, without exposing file names or adding partial edits. For a conflicting local draft,
the browser offers to focus the first affected title or paragraph without
switching focus automatically or importing part of the file.
Nonoverlapping local drafts are kept. The browser checks the exact encoded
size of the chapter packet before enabling Download, including escaped
characters and the heading and paragraph metadata. An oversized draft
stays in the editor. **Download only this paragraph** and **Download only the
chapter title** create independent local files without clearing other
drafts, even when the whole chapter packet is over the limit. A downloaded
selection does not save anything in the project or clear the unload warning.
When invalid text or a split blocks the full file, use the jump button to
fix the named title or paragraph without changing any other draft. Each
invalid field also shows its own correction beside the control and
associates that explanation with the field for assistive technology.
Reopening does not use browser storage or perform any saves; the existing
checked `project editor-apply` command still owns CLI persistence.
Run `project editor-review <dir> <edit.json>` to check the whole packet
without saving. It lists only the chapter number and edit counts, not text.
The desktop **Review offline edit** uses that same check before showing the
confirmation. A stale base, changed EPUB marker, or invalid split is
rejected before confirmation. Nothing
changes until you choose **Apply edits**. A replacement file cannot change
what you reviewed, and any newly stale saved base stops the whole apply.
Keep the HTML and the downloaded draft privately, since both contain
manuscript text. Use a fresh chapter HTML file after applying a draft.
The local editor asks browsers not to translate the manuscript or provide
spelling, correction, autocomplete or writing suggestions in its text fields.
These hints do not control installed extensions, operating-system keyboards
or services you explicitly invoke. Use a trusted browser without remote
writing aids for unpublished text.

### Canonical editing

The persisted project owns substantive edits. Browser drafts can only change
the project after explicit checked apply by the desktop or CLI. Regenerate
any affected supported export after saving; previous copies are not silently
rewritten.

When reopening a local project, carry the entire project folder. Its
chapter and paragraph identities survive equivalent relative/absolute paths
and moving that folder; the old filesystem path is not a data source.
Pre-existing analyzed projects retain the verified identity from their
original deterministic analysis. Keep that analysis file with the old
project to preserve its saved translation checkpoints and edits.

### Editable book title and author credit

For non-EPUB sources, **Workflow → Publication** lets an editor save a
publication title and author together. The saved pair feeds the same Book IR
that generates the local HTML cover, the editable Word cover and properties
and, for plain TXT, authored EPUB metadata. Blank fields restore the project title and the source credit
when present. Saving does not rename the project, edit its source or change
chapter/paragraph identity. Save rejects stale windows without losing their
draft. All tracked output variants stay visible as previous copies and
remain untouched on disk until individually regenerated. The Project page
and CLI status show the most recent export first, and label each earlier
Word or EPUB variant as current, previous, or missing. A project created by
an older version starts with its single known export record; existing but
untracked files are not treated as current.
Re-importing a source resets the optional overrides. For an imported EPUB,
the preview and Word editions use the source package's complete title and
first credited creator, including escaped characters, instead of the local
workspace label. This does not rewrite package metadata or change the book's
import identity or saved translation. The CLI equivalent is `project
publication-metadata <dir> --title <text> --author <text>`.

### Target paragraph layout

Before a saved title or paragraph edit, the editor verifies the complete
imported source and current translation plan. A re-import can invalidate
an old edit even if its chapter text has not changed. The editor keeps
the draft on rejection; reload a chapter translated for the current source
before saving it. A desktop window also keeps the source and run it opened.
An older draft cannot save into a new run merely because its prose is identical. Re-importing a changed file with the same filename keeps
the previously imported bytes and points the project at a separate
copy. Re-importing identical bytes reuses the saved copy. After re-importing
a revision of the same manuscript, run analysis again and explicitly start
translation. The previous run is archived; existing exported files are not
changed until you regenerate them.

For a saved paragraph in a text, Markdown or Word project, the local desktop
editor can explicitly split the output at one blank line. The first target
paragraph keeps the source-backed address; the continuation has a deterministic
address derived from it. Both are drawn from the one saved translation and do
not change the source manuscript or its translation alignment. Unchecking the
option joins them back, preserving the text. A split is never inferred merely
from typing a blank line. The preview, Word and the authored EPUB for a plain
text project render that structure. An imported EPUB retains its native layout
without changing its source anchors. Headings and collapsed legacy mappings cannot
be split. The standalone chapter editor also offers this checkbox where
the verified source maps to ordinary prose, never for a heading, figure
caption, quotation, recovered Word note/citation, or EPUB input. A layout
change is carried in a version 3 edit packet; text-only downloads still use
version 2. Open or apply it with an up-to-date editor. A layout-only
change, including joining back, keeps the full translated text. The
project validates the complete packet before applying any text or layout
change. This is a local checked transfer, not direct browser persistence.

### DOCX / Microsoft Word

DOCX is the primary externally editable office format. The exporter must create real paragraph styles, headings, page/section settings, RTL paragraph properties, RTL Persian runs, LTR protected runs, page numbers, headers/footers, footnotes where present, bookmarks, hyperlinks, and a real table of contents where supported.

A DOCX exported by the product should be re-importable without losing the canonical chapter/paragraph identity that the application can reasonably preserve.

Saving a chapter or paragraph revision marks the last exported file as a
previous copy, without changing that file. Regenerate to include the saved
edits. Unsaved drafts and rejected conflicting saves do not change the
export status.

Within one saved paragraph, explicit line breaks (including two consecutive
breaks for verse/dialogue) and tabs carry through the browser preview and the
canonical DOCX without creating new paragraphs. DOCX uses native Word text
controls. New canonical files containing these controls identify their import
profile so they can be re-imported without changing paragraph segmentation.
Existing unmarked Word source files retain their original import behavior.
CRLF and CR use the same line-break semantics as LF. This is not a paragraph
split command, EPUB layout support for new breaks, or native Word approval.

For a source EPUB chapter heading, bold, emphasis, superscript and subscript
follow their verified source markers when the checked Persian edit moves them.
The regenerated Word heading and local preview use native formatting while the
source-aware EPUB keeps its original heading and anchor. The saved title's
identity and marker tree do not change; an edit that drops or invents a marker
is rejected instead of flattening the heading.

Both Word variants embed a source-verified local PNG or supported JPEG figure with the
translated caption in an editable native paragraph. The package keeps the
exact supported image data and alternate text; display bounds preserve the aspect ratio
and keep the caption next to the figure. Re-importing the bounded generated
inline shape recovers its figure and caption for local reading and future
Word output. Ordinary unmarked Word images, links to external images, and
arbitrary floating or cropped drawings are outside this profile.

For EPUB-origin books, both Word variants can emit editable native
footnotes for verified in-chapter notes, even in editions that also have a
separate verified Notes chapter. Separate notes retain their original
chapter and internal links in Word. They are never relocated to a native
footnote story. All other footnotes need source-verified references and
republishable bodies before a native story is emitted.
A whole book with consecutive, unpadded positive ASCII decimal labels uses
native automatic numbering, including a single label or a short sequence
such as 1, 2. Persian/Arabic-Indic single digits and nonconsecutive supported
single digits keep their exact custom labels. Other multi-character labels
stay in text. LibreOffice can duplicate custom labels when saving a Word
copy, even when the fresh export shows the correct label; the automatic path
avoids that for exact ASCII sequences without rewriting their source labels.
Re-importing the bounded generated package restores the reference number in
the prose and the exact note text after its reference paragraph. Ordinary or
ambiguous links do not acquire a note role. If any note is unresolved or
outside this profile, the Word copy keeps its note text in the manuscript
and reports that fallback, including editions with both kinds of note. If a separate EPUB note already has a
verified citation and return, Word keeps it in its existing chapter and
creates internal links between them, without manufacturing a native
footnote or adding words. Use source-aware EPUB to retain the original
package and its note links.
Re-import has been exercised after a LibreOffice save; neither this nor the
OOXML structural tests substitute for native Microsoft Word verification.
This does not add general Word note import or native endnote export. When a
generated Word copy is reopened after editing, a verified single-section
endnote story with continuous explicit decimal or Roman numbering is recovered
into a visible endnotes chapter. The section and document settings must
agree; the importer never infers an omitted numbering style. An exact native
custom endnote label of up to four digits in one numeral system (including
Persian digits) is kept as written and does not advance the automatic
sequence. A possible duplicated first number in the note body is rejected
instead of deleting what might be authored text. A checked endnote can
contain up to eight simple text paragraphs. Visible paragraph breaks are
retained in the reading preview and regenerated Word; rich structures like
lists, links or tables inside the note still require a separately prepared copy.
When translating a recovered endnotes chapter with internal paragraph breaks,
each note body is sent separately to the configured provider and must return
its existing break pattern. One editor record remains tied to each note.
Its original number is also recovered at the citation, independently of any
footnotes. More complex or unverified endnote stories in that profile stop the
import rather than silently dropping note text. Word can now keep a complete
native endnote story made entirely of verified automatic endnotes (decimal
1–9999 or explicit upper/lower Roman 1–3999). The same Word copy can also
keep independently verified automatic decimal footnotes. The two stories
keep separate Word settings and bodies, even when a paragraph cites both.
If the endnote story cannot be verified, an otherwise valid footnote stays
native and the endnote stays visible as text. It recreates the exact
consecutive labels, paragraphs, and soft breaks; adjacent soft breaks
remain inside their original paragraph when the source records that
distinction. If an older saved source does not record which blank lines
were true paragraph breaks, or editing changes their order or length,
the affected story stays visible as text rather than inventing structure.
The Word copy is reopened
before publication. If the original citation changes, a body is unverified,
or the numbering or note story is outside this scope, the notes stay visible
as text and the export notice records that fallback. For custom-number
stories without native footnotes, a complete source-verified set can add
one-way links to the existing notes without writing custom Word marks. If
a writing app has resaved a duplicate beside the original custom mark,
the text stays unchanged and no Word links are guessed. Keep the original file
when native notes matter. The offline reading preview can move from an
unchanged, verified Word citation to its recovered endnote and back without
adding a duplicate number. If either the citation text or the note number
changes, the preview keeps both as ordinary text rather than guessing.
Regenerated Word can retain recovered native
footnotes when their original citation paragraphs are unchanged and a
complete consecutive ASCII numbering sequence still verifies. A consistent
explicit placement from the section and document settings stays with that
native story; the app does not silently replace it with page-bottom placement.
A mismatched or unsupported location still prevents an exact native import.
The footnote text itself can be edited. If a citation paragraph changes or
the complete exact story cannot be bound,
the footnote words stay in visible text instead. The export notice and saved
status disclose this fallback. Keep the original file when native notes matter.
For a separate, explicitly typed EPUB endnotes section containing a simple
ordered list, a verified
numeric citation and return link protect the original reference number from
accidental edits. The offline reading preview can move from that verified
citation to the endnote in its original chapter and back to the same citation.
It identifies the note as an endnote, never as a footnote. Word keeps the original body in its Notes chapter. A verified citation label
links to its original note, and an independently matched existing return
label links back to the exact citation. It adds no words or native endnote
parts to the exported document. Paper proofs retain plain in-flow content. EPUB
keeps the source links, numbering and list.
Ambiguous numbering or structure does not receive preview links.

Re-import a newly generated Word copy with a complete verified pair to keep
those links in local reading preview and future editable Word copies.
Import checks the exact main-story bookmarks and relative links separately
from the engine package marker. Edit the surrounding text or the wording of
the return link, but keep the existing markers and citation number. A
protected paragraph cannot be split. If the exact marked pair becomes
ambiguous, the existing project is left untouched; restore the intact local
links in a separate copy before importing again. This bounded profile does
not adopt arbitrary unmarked Word links, move note bodies, add native endnotes,
or change how mixed native Word note stories are read. A literal HTTPS URL
can sit beside a verified note reference or return link if its displayed
text exactly matches the safe package relationship. That URL remains
separate from the note graph; unknown or mixed relationship/anchor markup
is not accepted as a trusted local note pair.

An EPUB can repeat its browser-tab title as the first visible heading.
When both are verified as the same simple source title and the separately
stored head-title entry is unmodified or identical to the provider's body
heading, the reading/print previews and Word show one chapter, not a phantom
chapter with the hidden title. A manual revision or independently translated
title is kept. Editor chapter addresses, saved text, and the original EPUB
head/title and body remain untouched.

For a uniquely paired, explicitly typed EPUB reference and footnote, checked
prose edits may move the reference with the Persian sentence but cannot
change its source-owned label. The note body remains editable. In a bounded
EPUB scan of at most 64 spine documents and 8 MiB of chapter markup, a
footnote in a separate spine file
also qualifies when the unique typed links go to the note and back to the
exact original reference. Ambiguous links and non-spine targets gain no
inferred footnote role. The local reading preview uses local links to the
saved translated footnote and back, never external URLs or source IDs.
A separate note chapter stays in place in Word and uses the existing
plain-text note warning rather than moving its bodies into another chapter.
Source-aware EPUB retains its original cross-file links. Print proofs
retain their previous layout.



To include a navigable contents page in the editable Word file, use
`literary-engine project export ./my-book --word-contents`. This creates
`exports/manuscript-with-contents.docx` without replacing the plain DOCX.
Repeating a project export never overwrites an existing file: an occupied
name receives a fresh sibling edition, and status follows only the latest
file for each variant. Previously exported copies are not re-imported or
changed. The CLI prints the actual new path. A changed file size is shown as an
external modification, independently of manuscript freshness. To check for
same-size edits too, choose **Check exported copies** in the Project view, or run `literary-engine project verify-exports <dir>`.
The check compares each tracked copy to its original generated bytes without
changing it. Old records without a checksum remain unverified; routine
project snapshots do not read output files.
The entries link to real chapter and section headings on open. The cached
contents deliberately do not guess page numbers. In Word, choose
[Update entire table](https://support.microsoft.com/en-us/word/update-a-table-of-contents)
after editing the chapter titles or pagination. The contents are derived;
recognized automatic TOC controls are not imported as story text. The
plain DOCX remains the default. Native Word update/link behavior still
requires application-level verification.

### EPUB

EPUB remains structurally editable and re-importable. The existing Phase 20 EPUB round-trip path is the canonical foundation. Persian output must use EPUB 3 semantics, `lang="fa"`, `dir="rtl"`, RTL spine progression, preserved links/assets, valid navigation, and deterministic EPUBCheck validation.

A project imported from plain UTF-8 TXT or verified prose Markdown can author a new reflowable
Persian EPUB 3 from the same saved Book IR as Word and HTML. It includes a
right-to-left spine, a linked chapter contents, stable target paragraph
anchors, protected left-to-right text, and saved paragraph and scene breaks.
Desktop Publication enables only the EPUB editions supported by the selected
source and translation language. If a previously selected edition is not
available for the next project, choose another rather than silently exporting
a different format. Choose EPUB in desktop Publication or use `project export --export-format
epub`. This is not a general layout reconstruction for Markdown, DOCX or PDF, and
does not replace the original-package EPUB round trip. Plain TXT URLs are
rendered as literal text, not newly invented links. The acceptance fixture
runs EPUBCheck and independently re-imports the saved Persian text.
For TXT and supported prose Markdown projects, the separate **EPUB with Vazirmatn font** edition
(`--export-format epub-vazirmatn`) writes `manuscript-vazirmatn.epub`
without replacing the default file. The edition bundles local, pinned
Vazirmatn Non-Latin regular and bold WOFF2 faces with the original OFL
license. Reading remains reflowable, protected Latin strings keep their
serif fallback, and EPUB readers may override publisher fonts. The
default EPUB uses reader fonts; an imported EPUB keeps its source package.
Authored prose uses actual XHTML line breaks within the same stable paragraph.
A saved Windows-style CRLF, standalone CR, or LF renders as one soft break;
consecutive breaks remain consecutive. This does not rewrite the saved draft
or the imported manuscript.

The narrow Markdown profile requires an LF UTF-8 `.md` or `.markdown` file
with a `---` header, one unquoted `title: …` line and an optional unquoted
`author: …` line, and closing `---`. Use a blank line between each `# Chapter title`,
each single-line prose paragraph and each optional `***` between scenes.
The source is compared to the exact imported headings, scenes and paragraphs
before exporting. It supports up to 8 MiB of source and 64 chapters, each with
at most 512 KiB of generated XHTML. Lists, inline Markdown marks, images, links,
code, HTML, and ambiguous formatting are rejected at the source line without
writing an EPUB or changing its saved edition. The rule does not change Markdown
import or Word output. Existing EPUB projects and previous EPUB addresses do not
acquire this profile when just reopened. Set the edition title and credit in
Publication, as with TXT.

Manual prose edits to an imported EPUB keep the source inline structure. A
source-confirmed XHTML line break also becomes a soft break in the local
preview and DOCX: a blank line does not create an extra source paragraph.
Image and other empty anchor markers do not become line breaks. Existing
projects read these roles from the original EPUB at publication without
rewriting saved edits, identity, or the source package.
The local reading preview shows a source-verified figure when an EPUB contains
one supported local PNG or JPEG followed by its typed caption. The
original image, dimensions and alternate text travel inside the saved local
HTML, and the
caption uses the saved translation and formatting at the same paragraph.
The file does not request external images. Unverified figures keep their text
caption without guessing an asset. JPEG acceptance is limited to complete
8-bit grayscale or three-component JPEGs without EXIF, ICC or other metadata
that can change display. The original single-scan baseline profile is kept.
The narrow JFIF progressive profile checks completed scan refinement, with at
most 16 scans and about one million pixels per figure, and caps total decoding
work per source. Other JPEGs stay in the original EPUB and are not imported
as a new figure. Word
edition status reports a confirmed local EPUB figure that could not be
included, without assuming that every caption names an image. An EPUB export
retains the source artwork. A5/B5 paper previews also retain verified
figures and their captions in place. Tall images fit below half the printable
height without cropping or stretching, and ordinary captions stay with the
image where the pair fits on a page. An unusually long caption can continue
on the next page. The bounded Word figure uses the same verified local asset.
This is paper-layout support, not a PDF writer or searchable-PDF approval.
Source-aware EPUB export is unchanged.
Move an independent marker pair with its words when Persian syntax requires
it, but do not delete, duplicate, or re-nest source link, formatting, and note
markers. The application rejects such edits before writing a revision or
recording history. Rich structural editing is a separate capability; this
guard does not replace EPUBCheck or qualify any new EPUB source format.
A manually revised chapter heading can update a matching plain EPUB 3 TOC
label for that chapter's document root or its uniquely verified heading ID.
The exact saved source block, old label, and target must match. Fragment
targets are checked against the heading's element position and ID in both
the imported and rebuilt XHTML. Hrefs, links to subheadings or notes,
rich/custom labels, landmarks, and legacy NCX stay unchanged.
For an EPUB-origin project, the shared Book IR used by Word and HTML
preview publishes the verified visible prose, not BookForge's internal
markers. The saved editor text and source-aware EPUB export retain those
markers and restore their source structure. A paragraph's source
`strong` and `em` roles follow the corresponding saved marker ranges in
HTML. Word uses both normal and complex-script run properties for bold
and italic, preserving overlap without changing direction or link targets.
Verified XHTML `sup` and `sub` markers likewise follow the saved text to the
offline preview and native Word superscript/subscript runs. They can overlap
strong or italic emphasis without changing letters or direction. Ambiguous
overlapping superscript and subscript fail closed for the shared preview/Word
projection rather than flattening either. Imported EPUB retains the source
markup in its normal round trip. Formatting does not split a protected URL
into multiple targets or alter its language and direction. The import copy must still match its original
fingerprint, even when the changed EPUB extracts the same words.
This does not infer italics from CSS, reconstruct source-specific Word/HTML
links or notes, embed an italic typeface, or grant a native Word or PDF
quality pass. Marker or
provenance conflicts still block export instead of showing an
apparently successful result.

Verified EPUB block quotations and known Word Quote, Intense Quote, and
Book Quotation paragraph styles keep their quotation role when rendered
from the saved text. Local preview and authored Book IR EPUB use semantic
blockquote markup; Word uses a native, editable RTL quotation style with
side indents. Re-importing Word keeps that role. Ordinary dialogue or quote
punctuation is not promoted, and source EPUB keeps its original structure.

### PDF

PDF is a publication/final-render format, not a reliable rich-editing source format. The product must therefore make PDF **regenerable from the editable web project**, with immediate preview after edits. We should not misrepresent arbitrary PDF reverse-editing as lossless.

The PDF export should preserve selectable/searchable Persian Unicode text, embedded fonts, correct BiDi shaping, links, bookmarks where practical, and professional book pagination.

### Publication source verification

Preview and export verify the project's copied source against the original
import, even when a change leaves the translated paragraphs identical.
This prevents a same-length edit to the source credit, formatting, or
structure from silently changing the book. Restore the original copy or
explicitly re-import the new source before regenerating. A rejected
publication leaves the previous files intact.

### Local preview navigation

A standalone preview with multiple chapters offers a collapsible screen-only
chapter list. Its links point to stable chapter identities in the same file;
nested section headings do not appear as chapters. It requires no scripts or
connection and does not create external links from manuscript text. The list
does not print or replace the separate Word table of contents.

## Persian text and typography pipeline

Publishing normalization must be deterministic, configurable, and reviewable. It must not blindly rewrite protected content.

### Required normalization

- Persian Yeh/Kaf normalization (`ي/ى -> ی`, `ك -> ک`).
- Arabic/Persian digit policy by context.
- ZWNJ / نیم‌فاصله normalization for common Persian affixes.
- Persian punctuation: `، ؛ ؟` and Persian quote conventions such as `« »`.
- whitespace and punctuation spacing.
- Unicode normalization without destroying intentional literary typography.
- no manual kashida insertion as a justification hack.
- no letter-spacing/tracking on joining Persian/Arabic scripts.

### Protected spans

Normalization must not damage:
- URLs and email addresses;
- ISBNs, DOI-like identifiers, code, file paths, CLI fragments;
- explicit Latin quotations/names that the editor marks as protected;
- source-language evidence/provenance identifiers;
- inline code and machine-readable metadata.

Local print previews keep a recognized ISBN on one line when it fits the
paper's text area, without inserting non-breaking spaces or changing the
source. An oversized identifier can still wrap; long URLs are unaffected.

### Mixed-script direction

"Right aligned" is not enough. Paragraph and inline direction must follow actual language/script semantics.

- Persian paragraphs default to RTL.
- English/code runs inside Persian paragraphs remain LTR.
- punctuation/brackets must preserve correct Unicode BiDi behavior.
- web components use `dir`, `lang`, CSS logical properties, and direction-aware inline wrappers rather than visual string reversal.
- book export formats carry equivalent semantic direction metadata.

## Open-source adoption map

Every direct adoption requires a pinned version, license record, security/maintenance review, and tests around the exact behavior we depend on.

### Approved for direct or selective adoption

#### persian-tools/rust-persian-tools — MIT

Use in the Rust publishing layer for carefully scoped Persian utilities such as:
- Persian character normalization;
- Arabic/Persian digit conversion;
- tested half-space helpers where behavior matches our literary fixtures.

Do not apply a broad normalizer blindly to the full manuscript. Wrap it behind our own publishing API and protect URLs, identifiers, Latin runs, and user-approved exceptions.

#### persian-tools/persian-tools — MIT

Use selectively in the web app for live non-authoritative Persian UI helpers and input feedback. Canonical publishing normalization remains server-side so browser and export behavior cannot diverge.

#### brothersincode/virastar — MIT

Use as a differential/reference implementation and regression corpus for Persian punctuation, quote, spacing, character, and ZWNJ cases. Prefer our Rust canonical implementation for production authority.

#### su6i/parsi-rtl — MIT

Use its mixed-script direction strategy and tests as research/reference for block language detection and BiDi fixtures. The web app should set real semantic `dir` attributes and preserve LTR code/Latin runs.

#### rastikerdar/vazirmatn — SIL OFL 1.1

Primary modern Persian UI/body candidate. Self-host; no production font CDN dependency.

#### rastikerdar/sahel-font — SIL OFL 1.1

Alternative heading/UI family and optional publishing profile. Prefer stable non-variable builds if the variable-font mark-placement caveat remains relevant.

#### rastikerdar/samim-font — SIL OFL 1.1, archived

Optional long-form/body publishing profile after glyph/render verification. Archived status means we treat it as stable font data, not an actively maintained dependency.

#### rastikerdar/parastoo-font — SIL OFL 1.1, discontinued

Optional literary/print profile after render verification. Keep optional rather than default because upstream development is discontinued.

#### bokuweb/docx-rs — MIT

Evaluate for the publication DOCX layer because it supports generation/parsing, styles, headers/footers, sections, hyperlinks, bookmarks, comments, footnotes, tracked changes, and tables of contents. Migration from the current handwritten minimal OOXML exporter must be incremental and round-trip tested.

#### pagedjs/pagedjs — MIT

Primary candidate for browser print preview and professional CSS Paged Media rendering. Use our own Persian book CSS and templates; do not copy example-book visual identities. Server PDF generation must run in a sandboxed renderer using only application-generated/sanitized HTML.

#### pagedjs/pagedjs-examples / electricbookworks/paged-design

Reference for print-book CSS techniques only. Recreate layouts with original project-specific Persian publication profiles and verified compatible source licenses.

### Reference / QA only

#### DozenTwelve/Papermorph — MIT

Adapt only its self-contained local book-preview and chapter-delivery QA ideas. The project-owned `tools/epub_web_preview/` surface may render a generated EPUB into a local interactive RTL reader for reviewer diagnostics, but it must remain non-canonical and offline: no manuscript upload, remote TTS, public bookshelf, external runtime assets, or mutation of Book IR/EPUB state. Do not adopt Papermorph's SVG teaching engine, quizzes, or PDF-first authoring model as publication architecture.

#### ali2000hos/persian-writing — MIT

Excellent QA/reference material for Persian orthography, RTL Word structure, font usage, pagination, and document verification. Use it to derive independent fixtures and acceptance tests. Do not make an external agent skill the runtime authority of the engine.

#### KiaroSama/Revayat-Novel-Skill — GPL-3.0

Reference only because its GPL license is intentionally stronger than the main project's current licensing strategy. Useful ideas to reproduce independently include Word-native footnotes, clickable TOC, image preservation, glossary continuity, Persian typography checks, and deterministic publication QA.

#### xepersian

Use as a Persian typesetting benchmark/reference where useful, not as a required runtime dependency. Its ecosystem is valuable for comparing expected Persian print behavior, but the web product should not require a full TeX installation to perform routine exports.

## Book design system

The product must ship original, professional Persian book profiles rather than one hard-coded template.

### Required profiles

1. **Literary Classic**
   - generous margins;
   - restrained chapter openings;
   - comfortable body measure and line height;
   - minimal running furniture.

2. **Modern Novel**
   - cleaner contemporary hierarchy;
   - slightly tighter page economy;
   - modern Persian font pairing.

3. **Compact Paperback**
   - smaller trim and economical page count;
   - stronger widow/orphan and paragraph-break protection.

4. **Large Reading**
   - larger type and line spacing for accessibility/comfortable reading.

5. **Digital EPUB**
   - reflow-first CSS;
   - user font-size friendly;
   - no fixed page assumptions;
   - semantic headings and navigation.

Each profile is a tokenized publication theme, not a separate exporter.

### User-adjustable settings

- book/trim size and margins. In local A5/B5 print previews **Extra space
  at the spine** (CLI `--print-margins binding`) mirrors the margins for
  facing pages. It shifts 3 mm from the outer to the inner margin without
  narrowing the text area or changing the screen or archive exports;
- body font and heading font from approved bundled families;
- body size, leading, paragraph indent/spacing. In local HTML print
  previews choose **Larger text and more line space** (CLI
  `--print-text larger`) for either A5 or ISO B5 to enlarge prose
  without changing the trim, print headings, or any archive export;
- Choose tighter print line spacing (`--print-text tighter-b5`) only for
  ISO B5. It keeps the 14 pt paper text size and adjusts print leading
  from 1.8 to 1.76. This does not change the default, the manuscript text,
  screen reading, or searchable PDF quality. Preview both settings before
  choosing; tighter lines do not necessarily remove a short carryover page.
- chapter-opening style;
- scene-break ornament/text. The optional **Add a short centered line** in local
  A5/B5 print previews (CLI `--print-scene-break short-rule`) styles
  scene separators without replacing actual ornament/text, changing screen
  appearance, or writing to the manuscript;
- page-number position. For A5/B5 **Book** layout, the local preview can
  place Persian page numbers at the outside corners of facing pages
  (CLI `--print-folios outer`). The title page stays unnumbered on paper;
  text flow, screen preview, Word and EPUB do not change;
- running header behavior;
- justification vs ragged-start/end policy where the format supports it;
- Persian vs Latin digit presentation rules by content type;
- cover/title-page metadata;
- EPUB reading theme metadata where applicable.

## Automatic book-layout rules

The engine must enforce professional layout without requiring the user to know publishing terminology:

- no orphaned chapter/section headings;
- widow/orphan controls where supported;
- keep scene separators with surrounding content sensibly. In A5/B5 **Book**
  layouts, brief scene openings stay with the preceding ornament on paper
  without changing the manuscript. Longer opening paragraphs can paginate;
- avoid single-line paragraphs stranded at page boundaries where practical;
- first paragraph after a chapter heading can use profile-specific no-indent rules;
- preserve intentional blank/scene-break semantics;
- prevent clipped Persian ascenders/diacritics with safe leading;
- preserve images, aspect ratio, captions, alt text, and logical anchoring;
- create correct front matter, title page, copyright/metadata page, TOC, body, and optional notes sections;
- running headers and page numbers suppress automatically on title/chapter-opening pages according to profile;
- do not fake Persian emphasis with synthetic italic or tracking.

## Word/DOCX requirements

The final Word file must be a file a human editor/publisher can actually continue editing.

Required:
- named paragraph/character styles instead of per-run formatting;
- proper `w:bidi` paragraph semantics and RTL Persian runs;
- explicit LTR runs for protected Latin content;
- Persian-compatible complex-script font assignment;
- real page/section breaks;
- real footnotes/endnotes when source semantics contain them;
- clickable hyperlinks/bookmarks;
- TOC field/bookmarks where supported;
- headers, footers, page numbers;
- comments/tracked-change compatibility where technically feasible;
- round-trip import test;
- deterministic OOXML structural QA.

The canonical Word writer emits heading bookmarks based on stable Book IR
block identity, not mutable heading wording. Explicit protected HTTPS
tokens with a simple DNS hostname become named-style, clickable links
while keeping their exact text and LTR runs. Other tokens (including
email, unqualified hosts, local paths and URLs with credentials or
ports) remain text. This does not fetch or certify any remote site,
embed remote media or macros, add an automatic TOC, or change the legacy
flattened DOCX path. Imported display text remains editable and
re-importable.

Legacy and canonical Word styles declare spacing, indentation,
justification and heading priority in the order required by Transitional
WordprocessingML. This is a package compatibility check, not a substitute
for opening and verifying the document in Microsoft Word.

## EPUB requirements

Build on the existing Phase 20 round-trip implementation:
- preserve source assets unless intentionally replaced;
- generate/retain semantic XHTML;
- `lang="fa"` and `dir="rtl"`;
- RTL page progression;
- accessible navigation and TOC;
- locally embedded licensed fonts only when profile requests embedding and the EPUB strategy allows it;
- reflow-safe CSS with logical properties;
- EPUBCheck as a blocking conformance gate;
- re-import/round-trip fixture.

Ordinary unambiguous English prose split by protected inline tokens keeps
its left-to-right reading order inside the right-to-left web/print
paragraph. This does not rewrite punctuation, change the text or its
protected markers or infer a direction for mixed-script paragraphs. The
editable Word edition applies the same narrow paragraph and run direction
while retaining its normal paragraph style. EPUB output is unchanged.

## PDF requirements

Preferred architecture:
1. Book IR -> sanitized semantic HTML.
2. Original Persian publication CSS.
3. Paged.js preview in the browser.
4. isolated headless-browser/Paged.js render for final PDF.
5. deterministic QA over rendered output.

Blocking PDF QA:
- selected Persian fonts embedded;
- no fallback-tofu/missing glyphs;
- searchable/selectable Unicode text;
- mixed Persian/Latin copy/paste sanity fixtures;
- no clipped text;
- stable page count for the same canonical input/profile/toolchain;
- headings and scene breaks do not land in known-bad positions;
- links/bookmarks validated where supported;
- visual regression snapshots on representative Persian pages.

Rust-native PDF libraries such as `printpdf` can remain useful for low-level utilities, but current direct PDF book layout should not switch to a less-proven complex-script pipeline unless Persian/BiDi conformance is demonstrated.

## Web publishing studio

The web app must expose a visual **Book Design** surface.

On iPhone:
- preview one page/spread at a time;
- choose publication profile and font;
- edit text in the canonical manuscript editor;
- see layout warnings;
- export DOCX / EPUB / PDF from the same project.

On larger screens:
- manuscript/editor panel;
- live book/page preview;
- design inspector for typography/page tokens;
- publication QA sidebar.

The preview is not allowed to be a fake mockup. It must use the same semantic HTML/CSS token set as the production PDF path wherever technically possible.

## Verification matrix

Every release that changes publishing behavior must test at least:

### Persian text
- Arabic `ي/ك` -> Persian `ی/ک`;
- ZWNJ examples such as `می‌رود`, `کتاب‌ها`;
- Persian punctuation and quotes;
- Persian + English names;
- Persian sentence beginning with an English token;
- numbers, dates, ISBN/URL protected cases.

### DOCX
- re-open/re-import;
- RTL paragraph/run XML;
- font/style definitions;
- headings and TOC/bookmarks;
- page and section properties;
- notes/images where fixture contains them.

### EPUB
- EPUBCheck;
- `lang`, `dir`, spine progression;
- links/images/nav;
- deterministic re-export;
- re-import.

### PDF
- font embedding;
- text extraction/copy;
- visual page fixtures;
- mixed BiDi;
- pagination invariants.

## Completion condition

The publishing engine is complete only when a user can edit a translated book in the web app, choose a professional Persian book profile, and produce a coherent DOCX, EPUB, and PDF from the same canonical manuscript without manually repairing RTL, Persian punctuation, fonts, chapter layout, page numbering, or basic book structure afterward.
