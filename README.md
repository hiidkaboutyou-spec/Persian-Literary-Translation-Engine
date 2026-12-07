# Persian Literary Translation Engine

A Rust-based workflow for translating fiction and fanfiction into consistent, publication-oriented Persian while preserving character voice, emotional tone, terminology, and translation decisions across chapters.

## Current Status

**v0.1.0 launch readiness is complete and validated end to end.**

Implemented and validated:

- Rust workspace and CLI
- TXT / Markdown ingestion
- DOCX ingestion
- EPUB ingestion
- text-based PDF ingestion with explicit OCR limitation for scanned/image-only files
- chapter segmentation
- unified serializable `Manuscript -> Book -> Chapter -> Scene -> Paragraph` model
- source provenance on every extracted chapter, scene, and paragraph (including PDF page, EPUB resource, and DOCX paragraph)
- deterministic manuscript intelligence with evidence-backed character, relationship, chapter, and terminology seeds
- observed literary-profile metrics and proposal-only pre-translation context that never promotes inferred state to canon
- persistent human review for character, relationship, and terminology proposals with approve, edit, reject, defer, and explicit promotion states
- deterministic proposal reconciliation, typed canon conflicts, dry-run promotion plans, crash-safe apply, and durable audit lineage
- optional model-assisted literary analysis (bounded analysis units, provider-neutral `mock`/`openai` providers, structured evidence-backed findings, deterministic validation, cache/resume) whose findings join the same human review ledger as review-only `Literary` proposals and never become canon
- **one project-oriented application layer** (`project-engine::application::ApplicationService`) that a desktop UI can call for create/open/import/snapshot, analysis, review, promotion, translation lifecycle (progress/pause/resume), manual edits, and export — without touching engine internals; typed errors, events, atomic writes, project locking, source-fingerprint and canon-staleness detection, audit history, and UI-ready JSON models
- `literary-engine project …` commands that are a thin adapter over that same application layer
- extensible format-parser registry with explicit corrupted, empty, unsupported, parsing, and structure errors
- provider-neutral literary translation pipeline
- deterministic `EchoProvider` for credential-free end-to-end testing
- production `OpenAIProvider` using the Responses API with credentials supplied only through environment variables
- automatic provider selection (`OpenAI` when `OPENAI_API_KEY` is set, otherwise `Echo`), with explicit override support
- durable local JSON persistence for Translation Memory, Glossary, Character Bible, and relationship context
- passage-relevant runtime retrieval from persisted project memory
- deterministic end-to-end quality gate for empty output, prompt leakage, structure/truncation warnings, and terminology drift
- native publication-oriented Persian RTL DOCX export
- automatic final `manuscript.docx` generation from the `run` workflow
- bounded provider passage processing for oversized chapters
- 120-chapter credential-free end-to-end regression coverage
- hardened Rust CI, dependency audit, Dependabot, and CLI smoke tests
- tag-driven cross-platform GitHub Release publishing for Linux x86_64, macOS arm64, and Windows x86_64
- SHA-256 release checksums
- successful first versioned release validation as `v0.1.0`

The original v0.1.0 launch blockers are complete. Post-v0.1 development now focuses on project orchestration, human review workflows, literary decision traceability, large-book efficiency/cost control, offline resilience, and a stable v1 compatibility contract. Phase 16 added the application orchestration layer; see `docs/APPLICATION_ORCHESTRATION.md` and `docs/NEXT_DEVELOPMENT_CYCLES.md`.

## Build

From the repository root:

```bash
cd engine
cargo build --release -p literary-engine
```

Run the full workspace test suite:

```bash
cd engine
cargo test --workspace
```

## CLI

Supported manuscript inputs:

- `.txt`
- `.md`
- `.docx`
- `.epub`
- `.pdf` (text-based PDFs; scanned/image-only PDFs require OCR first)

Inspect a manuscript:

```bash
cd engine
cargo run -p literary-engine -- inspect ../input/original_files/story.epub
```

Analyze literary context before translation (offline and deterministic):

```bash
cargo run -p literary-engine -- analyze ../input/original_files/story.epub
cargo run -p literary-engine -- analyze ../input/original_files/story.epub --format json
```

Analysis retains bounded references to stable chapter, scene, paragraph, and source-location IDs, not
manuscript excerpts. Character, relationship, and terminology results are inferred seeds. Existing
Character Bible and Glossary entries remain approved canon, take precedence during context assembly,
and are never overwritten by analysis. See `docs/MANUSCRIPT_INTELLIGENCE.md`.

Run advanced (model-assisted) literary analysis explicitly — deterministic analysis never calls a
model on its own:

```bash
# deterministic mock provider, fully offline (default)
cargo run -p literary-engine -- analyze-advanced ../input/original_files/story.epub \
  --review-file ../project/intelligence-review.json

# queue findings for human review (same ledger as review sync)
cargo run -p literary-engine -- analyze-advanced ../input/original_files/story.epub --review-file ../project/intelligence-review.json --format json

# production provider (requires OPENAI_API_KEY)
cargo run -p literary-engine -- analyze-advanced ../input/original_files/story.epub --provider openai
```

`analyze-advanced` splits the manuscript into bounded analysis units, validates every structured
finding (hallucinated evidence IDs are rejected), and reconciles review-eligible findings into the
Phase 14 ledger as `Literary` items. Literary items are review-only: they can be approved, edited,
rejected, or deferred like any proposal, but they are never selected for canon promotion — there is
no canonical owner for voice/tone/POV/subtext. Approved or edited literary findings are then
injected into translation context only for the chapters their evidence belongs to. See
`docs/ADVANCED_LITERARY_ANALYSIS.md`.

Create or reconcile a durable review queue:

```bash
cargo run -p literary-engine -- review sync ../input/original_files/story.epub \
  --review-file ../project/intelligence-review.json \
  --character-bible ../project/character-bible.json \
  --glossary ../project/glossary.json

cargo run -p literary-engine -- review list \
  --review-file ../project/intelligence-review.json \
  --status pending --format json
```

Review decisions only update the review ledger. Canon changes require a dry-run followed by an
explicit apply bound to the returned plan ID:

```bash
cargo run -p literary-engine -- review approve <review-id> \
  --review-file ../project/intelligence-review.json \
  --reviewer editor --reason "Evidence supports this identity"

cargo run -p literary-engine -- review promote --dry-run \
  --review-file ../project/intelligence-review.json \
  --character-bible ../project/character-bible.json \
  --glossary ../project/glossary.json --format json

cargo run -p literary-engine -- review promote --apply --plan-id <promotion-id> \
  --review-file ../project/intelligence-review.json \
  --character-bible ../project/character-bible.json \
  --glossary ../project/glossary.json \
  --reviewer editor --reason "Apply reviewed canon"
```

Use `review edit <id> --replacement <json-file|->` for structured corrections, `review reject`,
`review defer`, and the explicit audited `review reopen` operation. `review list --kind literary`
filters advanced-analysis findings. All review commands support `--format json`. See
`docs/INTELLIGENCE_REVIEW_AND_CANON_PROMOTION.md`.

Prepare chapter translation requests:

```bash
cargo run -p literary-engine -- prepare ../input/original_files/story.epub fa
```

Run the end-to-end pipeline:

```bash
cargo run -p literary-engine -- run ../input/original_files/story.epub fa ../output/runtime
```

A successful run emits per-chapter text artifacts, a runtime manifest, and the final Persian `manuscript.docx`.

### Project-oriented workflow (application layer)

`literary-engine project …` runs the same `ApplicationService` a desktop app will call. Each step
is explicit; nothing is auto-run:

```bash
cd engine
cargo run -p literary-engine -- project create ../project/my-book --name "My Book"
cargo run -p literary-engine -- project import ../project/my-book ../input/original_files/story.epub
cargo run -p literary-engine -- project status ../project/my-book --format json
cargo run -p literary-engine -- project analyze ../project/my-book
cargo run -p literary-engine -- project analyze-advanced ../project/my-book          # offline mock
cargo run -p literary-engine -- project review ../project/my-book list
cargo run -p literary-engine -- project review ../project/my-book approve-all
cargo run -p literary-engine -- project review ../project/my-book promote
cargo run -p literary-engine -- project translate ../project/my-book --provider echo --max-chapters 1
cargo run -p literary-engine -- project resume ../project/my-book --provider echo
cargo run -p literary-engine -- project export ../project/my-book
```

After translation is complete, generate a read-only local browser preview:

```bash
cargo run --quiet -p literary-engine -- project preview-html ../project/my-book --output ../output/preview.html
```

Open the file locally. It contains the translated manuscript (including current
manual edits), so do not upload or commit it.
Choose a private, non-synced directory and a new filename ending in `.html`.
With `--output`, the command refuses to overwrite an existing destination
and writes no manuscript HTML to the terminal. The file is created with
owner-only permissions on Unix; on other systems its permissions depend
on the destination directory. Omit `--output` to keep streaming HTML to
standard output for scripts.

To preview print layout in the browser, add `--print-profile compact-paperback`
(A5) or `--print-profile large-reading` (ISO B5) after the project directory. This only
changes print styling; the on-screen manuscript and default command are
unchanged. Add `--font-profile vazirmatn` to embed the licensed Persian
preview fonts offline, or leave the option out for system fonts. The typography
option can be combined with either paper size and the print-book chapter layout;
protected Latin text stays on the system font. The preview does not record a
publication, load external assets, or produce a PDF.

To preview a separate title sheet, new pages at top-level chapter headings,
and Persian page numbers, add `--chapter-layout print-book` with either
explicit paper profile. Chapter one begins on the second page of the printout;
the title sheet has no printed number. Nested headings stay in the prose
flow. Use a renderer that supports CSS page-margin boxes (verified with
Chromium 158) and disable the browser's own URL/date headers and footers.
The layout does not select a font, change the on-screen manuscript or save
settings. Omit the option or use `continuous` for the previous behavior.

The project owns a copy of the imported source (never modified), all artifacts under predictable
directories, and a `.lock` that prevents two writers. Terminology approvals need an explicit
translation and relationship approvals need reviewed notes (Phase 14 rule — the CLI supplies
placeholders only in `approve-all`); `promote` never touches review-only `Literary` findings.
Manual edits and export/read operations are available through the same service for the future
desktop editor. See `docs/APPLICATION_ORCHESTRATION.md`.

Provider selection for `run`:

- set `OPENAI_API_KEY` to use the production OpenAI provider automatically
- optionally set `OPENAI_MODEL` to override the default model
- set `LITERARY_ENGINE_PROVIDER=openai` to require OpenAI explicitly
- set `LITERARY_ENGINE_PROVIDER=echo` for deterministic local/offline testing
- without an OpenAI key or explicit provider override, the CLI falls back to `EchoProvider`

Optional persisted project memory:

- `LITERARY_ENGINE_MEMORY_FILE=/path/to/translation-memory.json`
- `LITERARY_ENGINE_GLOSSARY_FILE=/path/to/glossary.json`
- `LITERARY_ENGINE_CHARACTER_BIBLE_FILE=/path/to/character-bible.json`
- `LITERARY_ENGINE_REVIEW_FILE=/path/to/intelligence-review.json`

Advanced analysis configuration:

- `analyze-advanced` uses the deterministic `mock` provider unless `--provider openai` (or `LITERARY_ENGINE_ANALYSIS_PROVIDER=openai`) is set with `OPENAI_API_KEY`
- `LITERARY_ENGINE_ANALYSIS_MODEL` / `OPENAI_MODEL` overrides the analysis model
- `LITERARY_ENGINE_ANALYSIS_CACHE=/path/to/analysis-cache.json` enables fingerprint-keyed unit caching

Advanced-analysis options:

- `--max-units <n>` caps the number of provider requests
- `--cache <path>` enables cache/resume for analysis units

The OpenAI provider disables response storage in its API requests. Secrets are not committed to repository files.

### Private offline browser editing

For a completed translation, use **Save private browser workspace** in the
desktop Workflow view, or export the same private chapter list from the CLI:

~~~bash
literary-engine project workspace-html ./my-book ./book-browser
~~~

Open `book-browser/index.html` in your browser. The folder contains your
manuscript, so keep it private. Chapter edits download locally; confirm them
with `editor-review` and apply explicitly with `editor-apply`. A browser
workspace is a saved snapshot, not an online workspace or a live project.
The command creates a new directory and never overwrites an existing one.
For books beyond 100 chapters or a 32 MiB workspace, export chapters individually.

For a project with a completed current translation plan, create a local chapter
editor (chapter numbers start at 1). Open the resulting HTML in a browser,
compare the source and Persian, and download the changed paragraphs as one chapter packet:

```bash
literary-engine project editor-html ./my-book 1 ./chapter-01-editor.html --ui-language en
literary-engine project editor-apply ./my-book ./book-edits-c1.json
literary-engine project preview-html ./my-book --output ./updated-preview.html
literary-engine project export ./my-book --export-format docx
```

The desktop app exports this private browser editor with English controls.
The CLI accepts English (en) or Persian (fa), and retains Persian when the
option is omitted. Both use the same RTL Persian manuscript text and local
edit file; changing the interface language does not save to the project.

Use the edited-paragraph filter to review pending drafts in a long
chapter. Paragraph numbers stay the same as in the full list, and
switching views does not save, discard or reorder drafts.
Use chapter search to find exact text in the source or the latest Persian
drafts. Press Enter or use Next/Previous to jump without changing any drafts.
Typing a query does not switch the active paragraph. With the edited-only
filter on, search stays within those edited paragraphs. Search keeps
half-spaces and punctuation as typed; it never replaces text or writes
the query to a project file.

Saving a draft in the browser creates a JSON file, not a manuscript change.
`editor-apply` validates every edit in the packet before saving the
chapter once through the normal project revision mechanism. Conflicts
with newer work reject the whole packet, even if a later edit restored
the same words. Generate a fresh editor file and reconcile your drafts
if this happens. Packets contain at most 64 edits from one chapter and
are limited to 2 MiB. Older single-paragraph packets are still accepted.
If the chapter saves but its derived plain-text copy cannot refresh,
reopen the chapter rather than reapplying the packet.
This does not approve literary quality, edit chapter titles, save browser
drafts across reloads, or publish. Existing EPUB eligibility still applies;
this does not add PDF export.

Both HTML and the downloaded JSON contain book text. Use a private local
folder, not a public or synced location. The application creates the HTML
without replacing an existing file (owner-only permissions on Unix); downloaded
files follow your browser and operating system rules. Import only edits you
made or reviewed, since the revision guard is not a signature. The editor runs
without a local server, network assets, or browser storage. It is an offline
bridge, not the roadmap's hosted/direct-save publishing studio.

Developers can verify the actual browser download with a locally installed
Chromium headless shell and Node on Linux, using synthetic input only and a
separate network namespace. The normal Rust suite does not require Chromium:

```bash
cargo build --manifest-path engine/Cargo.toml --locked -p literary-engine
unshare --user --map-current-user --net "$(command -v node)" \
  engine/cli/tests/offline_editor_browser.mjs \
  "$PWD/engine/target/debug/literary-engine" /absolute/path/to/chrome-headless-shell
```

## Runtime Flow

```text
Source manuscript
      ↓
Document ingestion
      ↓
Chapter segmentation
      ↓
Deterministic manuscript intelligence
      ↓
Persistent human review + explicit canon promotion
      ↓
Passage-relevant project memory
      ↓
Translation provider
      ↓
Revision / quality-review passes
      ↓
Deterministic quality gate
      ↓
Chapter artifacts + manifest
      ↓
Persian RTL manuscript.docx
```

## Structured Manuscript Contract

`document_engine::ingest_file` is the canonical ingestion entry point for TXT, Markdown, DOCX,
EPUB, and text-based PDF files. It returns a JSON-serializable `Manuscript`; its ordered chapters
feed the existing translation, project-memory, and quality-gate flow directly. Scene separators
such as `***` are preserved as scene boundaries, while stable IDs and `SourceLocation` values make
each paragraph traceable to its source file, format, page or archive resource, chapter, scene, and
paragraph position.

New formats can be added by implementing `ManuscriptParser` and registering the parser with
`DocumentIngestor`, without changing the manuscript model or downstream translation pipeline.

### Local AO3 / fanfiction source interoperability

AO3 and FanFicFare EPUB downloads can be imported through the normal local EPUB path. During
ingestion the document engine preserves bounded OPF metadata such as identifier, publisher, source,
description, rights, date, and subjects. If the package metadata contains a recognized AO3 work URL,
the manuscript metadata also records:

- `source_site=archiveofourown.org`
- a normalized `source_url=https://archiveofourown.org/works/<id>`
- `ao3_work_id=<id>`

This is deliberately a **local-file interoperability boundary**, not an AO3 client. The translation
engine does not log in to AO3, store passwords/cookies, scrape reading history/bookmarks, or perform
account actions such as kudos, comments, subscriptions, or bookmark changes. Those concerns remain
outside the literary runtime so source provenance can improve without expanding the credential or
network attack surface. See `docs/AO3_SOURCE_INTEROPERABILITY.md`.

## Repository Map

- `engine/` — Rust workspace and executable runtime
- `prompts/` — translation and editing instructions
- `glossary/` — names, terms, and fixed translation decisions
- `character_bible/` — voice/personality references
- `translation_memory/` — previous translation decisions
- `docs/` — architecture, milestones, and development plans
- `.github/workflows/` — CI, security audit, and release automation

## Design Principle

The system prioritizes a natural Persian reading experience over word-for-word translation. Its goal is to combine translation accuracy, literary editing, character-voice preservation, and long-range consistency in one reproducible workflow.

## Launch Tracking

The v0.1.0 launch checklist was completed in GitHub issue #10. Post-launch work is tracked through the development-cycle roadmap in `docs/NEXT_DEVELOPMENT_CYCLES.md`.
