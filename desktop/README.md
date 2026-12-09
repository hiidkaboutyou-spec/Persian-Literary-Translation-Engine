# Desktop product surface

Phase 22 exposes the existing Rust `ApplicationService` through a thin Tauri 2 desktop shell.

## Edit in your local browser

1. Finish and save the translation in the desktop project. In **Workflow →
   Work in a browser**, choose **Save private browser workspace**. Open
   `index.html` inside the resulting `literary-browser-workspace` folder.
2. Find a chapter in the list, edit its Persian text or an editable title,
   and download the chapter draft before leaving. The workspace supports up
   to 100 chapters and 32 MiB of generated HTML. For a larger book, use
   **Save offline editor** in **Translation editor** for an individual
   chapter.
3. Back in the same open project, choose **Review offline edit** in
   **Translation editor** and select the downloaded JSON. Review the counts
   and choose **Apply edits** to save. Picking a file alone writes nothing.
   Stale or wrong-project edits are rejected together. If you already have
   unsaved text in the desktop editor, keep it before reloading the chapter.
4. After applying, create a fresh workspace if you want to keep working in
   the browser. To publish the updated text, export again from desktop
   **Workflow → Publication**. The old workspace and exported files do not
   update in place.

The browser workspace and downloaded drafts contain unpublished book text.
Keep both private. This local workflow does not upload the manuscript, start
a server, or give the browser direct access to the saved project. A
downloaded draft is not a saved project revision. For CLI commands, see the
[publishing and editability guide](../docs/PERSIAN_PUBLISHING_ENGINE.md#editability-contract).

## Switch books during a workflow operation

Switching books does not cancel a native operation the desktop already
started. Its analysis, translation and source verification remain tied to
the selection that started them. Late responses, progress and errors cannot
replace the newly selected book's workflow or publication details, even
when reopening the same folder or importing a replacement source.

The selected book also owns the **Intelligence Review**, **Canon**, and
**History** panels. After changing books or replacing a source, refresh each
panel to load its new records. If you have an unsaved canon edit, you can
keep editing instead of discarding it. A decision or canon save already
submitted still belongs to the original book.

## Architecture

```text
desktop/ui (static HTML/CSS/JS)
        |
        | bounded Tauri commands
        v
desktop/src-tauri
        |
        | ApplicationService only
        v
engine/crates/project-engine
        |
        v
existing domain engines
```

The desktop shell must not duplicate translation, review, canon, persistence, or publication orchestration.

## Dependency boundary

The Tauri crate is intentionally **not** a member of the `engine/` Cargo workspace. Desktop GUI dependencies and platform WebView requirements therefore cannot make the credential-free core CLI/runtime build depend on Tauri.

Pinned Phase 22 stack:

- `tauri = 2.11.5`
- `tauri-build = 2.6.3`
- `tauri-plugin-dialog = 2.7.2`
- Tauri CLI `2.11.4` in distribution CI

The frontend is static, locally bundled HTML/CSS/JS. There is no Node/Vite/runtime web server dependency and no remote CDN/font/script.

## Security

- CSP defaults to bundled `self` assets plus Tauri IPC only.
- No remote web content is loaded.
- Source/project file selection uses the official dialog plugin from Rust.
- Frontend JavaScript has no general filesystem plugin.
- Manuscript text is inserted with DOM `textContent` / textarea values, never `innerHTML`.
- OpenAI credentials are session-only process environment state. The key is not written to project files or frontend storage.
- Application errors cross IPC through the existing typed `ApplicationErrorPayload`.
- A manual save checks the rendered text and the revision count under the project lock.
  A changed-and-restored paragraph still makes an older editor stale.
- Human review decisions remain explicit and automated evidence never becomes approval.

### Narrow windows and keyboard navigation

Below 721 CSS pixels the desktop workbench puts its section shortcuts above
the content rather than leaving the book editor in a narrow side-by-side
column. Core controls have larger targets, long source URLs wrap without
editing their text, and the active section is announced to assistive
navigation. The progress bar honors the system's reduced-motion preference.
This improves the bundled workbench; it does not install or publish an iPhone
web app.

## Private local book preview

In **Workflow → Publication**, choose Browser default, A5 paperback, or ISO B5
large reading. You can keep the system font or embed the licensed Vazirmatn
fonts. A5 and B5 can also use a book-style title page, new pages at each
main chapter, and Persian folios. On either paper, **First-line indent**
prints successive paragraphs with a modest RTL indent and no extra gap.
Opening paragraphs after headings and scene breaks stay flush. Spaced
paragraphs, continuous layout and system fonts are unchanged defaults.

Choose **Save local HTML preview**, select a new `.html` file in the native save
dialog, and open it locally in a browser. The preview contains the last saved
translated manuscript, not unsaved editor text. It needs a complete translation,
does not overwrite existing files, and does not upload content or record
a publication. Paper, chapter layout and paragraph style affect print styling only; the
result is not a PDF.

## Development

From `desktop/src-tauri`:

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo tauri dev
```

From the repository root, run `node --test desktop/tests/editor-snapshot.test.cjs`
for the dependency-free editor save regression tests. Node is not bundled
with the desktop product.

The permanent Phase 22 workflow validates the desktop backend and an Apple Silicon application bundle.

## Distribution status

The `Phase 23 Trusted Release` workflow now retains the Apple Silicon app it
builds as `literary-desktop-macos-arm64-<commit>`. Previously CI discarded the
app and retained only integrity metadata, so a successful build did not give
the owner anything to install. Run this workflow on the intended revision,
check its result and commit, and download that artifact. Verify `SHA256SUMS`,
then open the inner ZIP and move the application to Applications. The archive
preserves the bundle's executable permissions; CI verifies the signature again
after extraction. This is an ad-hoc-signed local-use build, not a notarized
public release. If macOS requires approval, use its normal Privacy & Security
approval flow; do not disable Gatekeeper.

The artifact includes the source commit, executable/lockfile hashes and SBOM.
It expires after 30 days and can be rebuilt by dispatching the workflow again.
No source manuscripts, credentials or project data are included.

Phase 22 produces a macOS app bundle on Apple Silicon. Public direct distribution still requires an Apple Developer signing identity and notarization credentials. Those secrets are deliberately not embedded in the repository.

The Tauri updater is deferred until an authenticated release endpoint and updater signing key are explicitly configured and tested. A local/session build must never silently weaken that requirement.

### Save directly in the Translation Editor

Load a translated chapter and edit its Persian paragraphs. **Save all edits**
checks the loaded chapter and every changed paragraph together, then writes
the canonical chapter once. A stale or invalid draft blocks the entire save
without clearing any typed text; copy drafts you want to keep before reloading
a changed chapter. An on-screen draft typed while a save is in progress is
still yours to save afterwards. Use **Save revision** for a single paragraph.
Loading a chapter, opening or creating a project, importing a source, or
jumping from the review workspace asks before discarding on-screen drafts.
**Keep editing** or Escape leaves the text untouched. Failed or canceled
navigation leaves it available too. Drafts are not stored across app quit.

For a paragraph with revision history, choose **Load previous version as
draft** to bring back the text and two-paragraph setting from directly before
its most recent save. This also works when that save changed only the split.
The button is available only when the paragraph has no unsaved changes.
Nothing is written until you choose **Save revision** or **Save all edits**,
which records a new checked revision. Older history is not changed, and a
conflicting save still requires a reload.

A chapter save supports up to 64 changed paragraphs per request. It is local
to the desktop project, needs no editor HTML or edit file, and does not
publish or approve literary quality. Saving here is not direct-save
support for the separate standalone browser editor.

### Edit a chapter's published title

After loading a chapter, change **Published chapter title** and use
**Save title**. This changes the display heading used by the local preview
and the exported book without renaming the original chapter or its
checkpoint. **Save all edits** writes a changed title and changed paragraphs
together in a single checked chapter save. If any change is stale or breaks
the source structure, none of them is saved and all drafts remain visible.
**Save title** still saves only the title. Title history remains separate
from paragraph history, and the drafts warning covers both.

Title edits are one nonempty line. An EPUB project needs a real imported
chapter heading and must preserve its original inline markers. A generated
EPUB section label without an anchored heading cannot be renamed through
this control. The chapter heading is updated, along with a matching plain
EPUB 3 contents label when it points at the chapter file itself. Custom
labels, formatted labels, subchapter fragments, and legacy NCX stay as
they were. This is not a chapter reordering, manuscript renaming or
fidelity approval tool.


### Export a Word file with a table of contents

In **Workflow → Publication**, choose **DOCX with table of contents** and
select **Export**. This creates `exports/manuscript-with-contents.docx`
without replacing `exports/manuscript.docx`; plain DOCX is still the default.
If a name is already occupied, a new file is saved with a unique suffix.
Earlier files, including changes saved in Word, stay intact. The app shows
the exact new filename, and Project status shows the latest file per format.
Export uses saved changes only. The contents entries point to real headings.
After editing titles or changing pagination, update the entire table in Word.
This button uses the same canonical exporter as CLI `--word-contents`;
it does not certify native Word rendering or update behavior.


For text, Markdown and Word projects, use **Split into two output paragraphs**
with one blank line between the two parts of a prose draft. This changes only
preview/Word paragraph layout; the same source paragraph and history stay
in the editor. Save the option as part of the checked paragraph revision, or
uncheck it to rejoin. EPUB source structure is not modified by this option.

### Export an EPUB with the optional Persian font

For plain TXT and the [verified prose Markdown profile](../docs/PERSIAN_PUBLISHING_ENGINE.md#epub), choose **EPUB with Vazirmatn font** in Publication
to save `exports/manuscript-vazirmatn.epub`. Both font weights and their
license travel with the file, with no network fetch. Existing EPUB projects
keep their original typography and assets with the plain **EPUB** option.
Readers can still override the publisher font in their app.

### Keep manual review decisions with the correct book

Opening a different project, reopening the same folder, or importing another
source clears the literary and pilot review workspace. Confirm discarding any
unsaved pilot note, finding, or decision first. Results from the previous
workspace cannot replace the current review or issue actions in a new book.
A review already submitted continues in its original project, and its result
does not overwrite a newer draft in the visible workspace.
