# Repository guidance

## Project purpose

This repository is a professional English-to-Persian literary translation engine. It must preserve authorial voice, narrative intent, character identity and psychology, emotional impact, dialogue authenticity, relationship evolution, terminology consistency, and cultural meaning while producing publication-oriented Persian.

The product flow is:

```text
Literary Intelligence
        ↓
Translation Runtime
        ↓
Quality Gate
        ↓
Human Review
        ↓
Publishing
```

This project is independent from every other repository. Do not import assumptions, code, architecture, terminology, or project memory from the Jeonghan Daily Review Bot or any unrelated project.

## Architecture rules

- Rust is the primary implementation language. The active workspace, CLI, tests, and release build live under `engine/`.
- Keep document ingestion, segmentation, literary/project memory retrieval, provider execution, revision, deterministic quality checks, artifact generation, and RTL DOCX/EPUB publishing as explicit boundaries.
- Keep translation providers replaceable and provider-neutral; credential-free deterministic execution must remain available.
- Treat glossary, character bible, relationship context, and translation memory as durable literary intelligence with stable, documented schemas.
- Quality gates must report evidence and must not silently rewrite or accept degraded output.
- Use Python only for document parsing, model-backed analysis/evaluation, document tooling, or isolated developer tooling when a Rust solution is impractical. Keep every Python adapter isolated from the Rust domain model and orchestration.
- Preserve compatibility of persisted project memory, runtime manifests, CLI behavior, and published artifacts unless a migration path is included.
- Human review remains an explicit stage; automation must not claim literary approval on a reviewer's behalf.
- Heavy models and external tools must remain optional unless a numbered roadmap phase explicitly promotes them after benchmark, licensing, resource, privacy, and failure-mode review.

## Approved external integrations

- BookForge is the approved structured EPUB boundary. Keep `bookforge-core` and `bookforge-epub` revision-pinned as documented in `docs/EXTERNAL_INTEGRATIONS.md`; map their IR into native `document-engine` types and never persist BookForge types in project schemas.
- When the BookForge feature is enabled, a BookForge EPUB validation/parsing failure is actionable and must not silently fall back to the legacy parser. The legacy path exists only for explicit builds without the feature. Malformed archive/decompression preflight failures may be normalized to the public `CorruptedFile` contract, but validation must remain strict.
- COMET/XCOMET/DocCOMET are optional external quality evidence only. Keep them behind the isolated `quality-engine::comet` process boundary; do not import PyTorch/COMET into the Rust runtime, auto-download models in default CI, or use a COMET score as human approval.
- Lingua is approved only as optional English/Persian diagnostic evidence. Keep the crate exactly pinned as documented, disable its default all-language feature set, enable only English/Persian models, and keep `language-diagnostics` off by default. Lingua must not change deterministic quality results, rewrite text, reject intentional multilingual prose by itself, or act as human approval.
- EPUBCheck 5.3.0 is the Phase 20 publication-conformance gate because the product currently targets the stable W3C EPUB 3.3 Recommendation. Do not vendor its distribution. Keep the installer version/checksum pinned and install only under ignored local tool storage. EPUBCheck 5.4.x evaluates EPUB 3 against EPUB 3.4 rules; treat it as future-compatibility research while EPUB 3.4 remains a Candidate Recommendation unless a deliberate standards migration is approved.
- `projectmem` 0.3.3 is approved only as optional **developer-side coding memory**, as documented in `docs/PROJECT_MEMORY_INTEGRATIONS.md`. It is not translation/runtime memory and must never be imported or invoked by production Rust paths. Use the repository's safe initialization profile: no Git hooks, no watcher, no history backfill, no global-memory inheritance, and no automatic `AGENTS.md`/`CLAUDE.md` edits. Its absence or failure must never block build, translation, review, or export.
- OpenSSH SSHSIG (`ssh-keygen -Y sign/verify`) is approved only for the explicit Phase-37 schema-v2 blind-review authenticity commands. Keep private signing keys, `allowed_signers` trust roots and revocation files outside project persistence. Sign and verify exact completed-ledger bytes under the fixed project namespace; never reserialize before signing, never silently fall back to unsigned verification, and never treat a valid reviewer signature as literary approval or production provider admission.
- PMC and projectmem have different ownership: PMC is the intended curated durable engineering knowledge vault; projectmem is operational issue/attempt/fix/decision history. Canonical repository docs remain authoritative when either local tool is unavailable. Never put manuscripts, generated book translations, credentials, or private reviewer material in projectmem.
- ContextWeaver is an architecture reference, not a dependency. Stable IDs, bounded selective context, resume fingerprints, review history, and canon ownership stay native to this repository unless a future gap analysis proves otherwise.
- Do not copy code from `TranslateBooksWithLLMs`; selective glossary injection is already native in `memory-engine`, and any licensing change must be deliberate.
- TransAgents may inform agent-role separation but is not a runtime dependency. Provider/model judgments remain separate from deterministic quality checks and human review.
- BGE-M3 is approved only through the optional Rust/FastEmbed boundaries introduced for Phase 18/19. Model weights are never downloaded by normal builds or default CI, deterministic native behavior remains available without the model, and BGE evidence never owns canon or human approval.
- Phase 19 literary review stays in the native `literary-review-engine` plus the optional `tools/literary-alignment` process boundary. Source/target alignment is monotonic, bounded, schema-validated, and advisory. A failed/missing aligner must not block translation, mutate canon, or be interpreted as a clean review.
- Hazm is **blocked**, not approved, while its required NLTK dependency is affected by an unpatched security advisory. Reconsider only after a patched compatible NLTK release exists and a fresh dependency/security audit passes. Do not add an advisory waiver merely to enable Hazm.
- Vecalign and SentWeave are Phase 19 research references only. Their alignment design may inform native code, but do not add their Python/Cython stacks while the native Rust aligner plus the already-approved BGE boundary satisfies the measured requirement.
- DadmaTools remains conditional on a measured Persian NLP gap after native review/benchmarking. SacreBLEU 2.6.0/chrF2++ is approved only through the optional Phase 21 benchmark sidecar over project-supplied references; it must not download external corpora through project workflows or act as literary approval.
- Serena, Global Agent Memory, MemoryWiki, and automatic chat-history memory systems are project-memory research references only unless a new gap analysis changes that decision. Do not install multiple overlapping memory systems by default.

## External-source and long-running-agent adoption gate

When an external repository, awesome-list, plugin, or agent-runtime idea is proposed, treat it as untrusted discovery evidence until it passes this repository's own architecture and quality gates.

- Curated lists such as Awesome Selfhosted, Awesome Go, and Awesome Flutter are catalogs, not dependency bundles. Evaluate each candidate independently for the exact gap, maintenance, license, Rust/Tauri fit, privacy/network impact, benchmark evidence, and rollback.
- Do not introduce a Go or Flutter runtime/component merely because a catalog contains a useful library. The default product stack remains Rust + Tauri; a new language/runtime requires a measured gap that cannot be solved cleanly inside the current boundaries.
- Public operational/security handbooks may inform non-destructive diagnostics and runbooks, but never copy a destructive shell command into CI/production without understanding, bounding, and testing it.
- OpenMinis build 32 is an architecture reference only. Adapt useful long-run patterns independently: prune stale/large context incrementally while retaining unresolved blockers, keep one mutation authority per repository/branch, make stop/steer boundaries explicit, revalidate provider/runtime state after resume, and recover from interrupted work from durable repository truth. Do not copy GPL-3.0 implementation code into this project.
- Provider fallback must obey the existing provider qualification/admission boundary. A disabled, removed, slow, or unavailable provider may trigger an explicit safe fallback or resumable failure, but must never silently promote an unqualified model.
- Local-provider response timeouts are provider-specific and bounded. The existing Ollama qualification adapter already owns a configurable timeout boundary; do not add a second timeout/control plane without measured evidence.
- Context7 and Firecrawl are developer-side research tools only: use current library/API documentation and upstream repository evidence when they materially reduce implementation uncertainty. They must never become translation/runtime dependencies or receive manuscript/reviewer content.
- PostHog is not enabled as default product telemetry. This is a local/private manuscript application; any future analytics proposal must be explicit opt-in, technical/aggregate only, prove that manuscript text, reviewer material, credentials, prompts, paths and identifiers cannot leave the machine, and justify the new network/dependency surface before adoption.

For scheduled or resumed engineering agents, parallel read-only research is acceptable, but only one agent/session may hold mutation authority over the same branch or canonical integration path at a time. After compaction/resume, current GitHub state and exact-head CI outrank remembered tool output.

## Phase 20 publication invariants

- The publication target is EPUB 3.3 until a deliberate standards migration says otherwise.
- Preserve source structure by reconstructing through the revision-pinned BookForge model; do not regenerate EPUB from flattened chapter text.
- Persist and use explicit source block provenance. Publication mapping is `BookForge block ID -> translated text`.
- Native project/application code owns completeness for literary translation units: every translated EPUB heading/paragraph must match its source block provenance exactly, and missing/mismatched native provenance must fail closed. Never guess by paragraph position or count.
- The lower `document-engine`/BookForge boundary validates only explicit mappings it receives: unknown IDs, duplicate IDs, empty translated blocks, damaged marker tokens, or invalid rebuilt structure fail closed. BookForge-only package/navigation/page-furniture blocks that are not native literary translation units may remain source-derived.
- Structural marker tokens such as `<m...>` / `</m...>` and `<r.../>` are immutable translation placeholders. Translation/revision/review must preserve marker identity, count, pairing, and relative order.
- BookForge owns source-aware XHTML reconstruction and target `dc:language` / XHTML `lang` / `xml:lang` rewriting. The native Phase 20 layer owns only the missing RTL publication metadata (`dir="rtl"` on XHTML roots and `page-progression-direction="rtl"` on the OPF spine).
- Images, CSS, navigation, links, footnotes/endnotes, and non-translatable resources remain source-derived and must survive round trip unless a documented publication transformation explicitly owns them.
- Publication export must be deterministic on the same source/artifacts, and exporting must not mutate the imported source EPUB.
- The default translation style remains `literary`. The `adult-intimacy` fidelity profile is explicit opt-in only and requires caller confirmation that every participant in sexual content is an adult. Never infer this confirmation. The profile preserves source explicitness/markedness, consent/refusal/coercion and power cues, agency/referents, sensory channels, POV, emotional intensity, and pacing; it must flag both sanitization and amplification and must not sexualize nonsexual source text. Its review evidence is never canon or human approval.

## Phase 21 benchmark invariants

- Committed literary benchmark source/reference text must be project-owned/rights-safe or have explicit dataset-level redistribution rights recorded in repository research.
- A GitHub repository license does not automatically license underlying third-party novels, subtitles, tweets, or other corpus material.
- Deterministic benchmark anchors are narrow regression assertions, not overall literary-quality scores.
- Every claimed contrastive failure dimension must have at least one anchor/evidence path that the deliberately degraded variant actually fails.
- Human scorecards remain a separate evidence channel and record reviewer expertise. Keep each evaluation pass focused; Phase 21 caps a case/pass at four dimensions.
- Reference metrics such as chrF2++ and neural metrics such as COMET/XCOMET remain advisory evidence. Never set a universal score threshold that marks literary output human-approved.
- Normal Rust build/test must not download external corpora or model weights. Optional benchmark sidecars stay isolated and failure-safe.
- Do not add a generic Persian NLP stack until the Phase 21 benchmark demonstrates a concrete failure class that the current native/evidence stack cannot measure or diagnose.

## Phase 22 desktop invariants

- The desktop UI is an adapter over `project_engine::application::ApplicationService`. Never orchestrate engine crates, project JSON files, canon stores, translation checkpoints, or publication artifacts directly from JavaScript.
- Keep `desktop/src-tauri` outside the core `engine/` Cargo workspace. Tauri/platform WebView dependencies must not become prerequisites for CLI/runtime builds.
- Use only locally bundled frontend assets. Do not add remote pages, CDN scripts/fonts, or a production localhost web server.
- Keep CSP restrictive and never render manuscript/provider/reviewer content with `innerHTML`.
- File/folder selection belongs to the bounded Rust/native-dialog bridge. Do not grant general frontend filesystem access without a separately measured need/security review.
- Provider credentials are session-only unless a future secrets-store phase explicitly designs encrypted OS-native persistence. Never write API keys to project files, frontend storage, logs, Git, PMC, or projectmem.
- Long-running desktop commands must execute outside the UI event loop and call the existing synchronous application facade. Pause/resume/progress semantics remain application-owned.
- Every UI-exposed provider/model option must map truthfully to application configuration; do not expose inert controls.
- Tauri updater remains disabled until signed artifacts and a trusted update endpoint are explicitly configured and verified.
- Public macOS distribution requires code signing/notarization. CI may prove an unsigned/ad-hoc app bundle, but never claim it is a notarized public release.
- Phase 22 is not canonical without a committed independent desktop lockfile and `--locked` validation of its exact dependency graph.

## Optional product-identity skill

- The reviewed `ip-as-logo` Agent Skill is vendored at `tools/agent-skills/ip-as-logo/SKILL.md` from upstream commit `acb834c717bcd0a487c49732d08397ba280d690b`.
- Use it only for an explicitly requested mascot, product-identity, app-icon exploration, or related visual-branding task. It is developer/design guidance, not application runtime behavior.
- Before using it, read `tools/agent-skills/ip-as-logo/SOURCE.md` and the vendored `SKILL.md`. Do not auto-sync from upstream or run an installer.
- The skill must never become a dependency of translation, review, project persistence, EPUB/DOCX publishing, CI core tests, or provider configuration.
- Generated visual candidates are non-canonical until a human explicitly selects them. Do not silently replace the current app icon or product identity.
- Updating the vendored skill requires a new pinned upstream commit plus provenance, license, and security review.

## Coding standards

- Follow idiomatic stable Rust and the module patterns already present in `engine/`.
- Keep domain types explicit, serializable where persisted, and separated from provider and filesystem concerns.
- Prefer deterministic behavior, bounded passage processing, actionable errors, and no hidden global state.
- Avoid `unwrap`/`expect` in production paths when errors can be propagated with context.
- Never log, commit, or embed API keys, proprietary manuscripts, private translations, or reviewer data.
- Update documentation and examples when CLI, configuration, schemas, or output contracts change.
- Add focused unit tests and end-to-end regression coverage for behavior changes.

## Testing and validation

Run from `engine/` before proposing a merge:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p literary-engine
cargo run --quiet -p literary-engine -- --help
cargo run --quiet -p literary-engine -- --version
```

Use non-mutating lockfile verification in CI (`cargo metadata --locked` or an equivalent `--locked` command). Do not use `cargo generate-lockfile` as a freshness check because it may refresh otherwise compatible transitive dependencies and create unrelated diffs/failures.

For pipeline changes, also run a credential-free `EchoProvider` smoke test through ingestion, translation, quality gate, artifact generation, and `manuscript.docx` export. Run `cargo audit` when dependencies change. Test each affected document format and verify Persian RTL output when parsing or publishing code changes. Real provider tests require explicit credentials and must never expose manuscript content or secrets.

For BookForge changes, exercise EPUB ingestion with the default feature and verify an explicit `--no-default-features` document-engine build where practical. For COMET changes, test the JSON protocol without downloading a model in default CI; a real model smoke test requires explicit local setup and any model-specific license/authentication approval.

For Lingua changes, run:

```bash
cargo test -p quality-engine --features language-diagnostics
```

The normal workspace build must still pass with the feature disabled. For EPUBCheck wrapper changes, syntax-check both scripts without downloading the distribution in normal Rust CI. The dedicated Phase 20 publication gate may install the checksum-pinned EPUBCheck 5.3.0 distribution and Java to validate a generated rights-safe EPUB fixture.

For projectmem integration changes, run the dedicated `Project Memory Tooling` workflow. Its smoke test must confirm the selected package version and prove that safe initialization does not create/alter Git hooks, create `AGENTS.md`/`CLAUDE.md`, or start watcher state. Do not make normal Rust CI depend on projectmem.

For Phase 37 reviewer-ledger-authenticity changes, run the dedicated `Phase 37 Reviewer Ledger Authentication` workflow. It must exercise real local OpenSSH SSHSIG signing/verification on rights-safe synthetic ledger data on Linux and Apple Silicon, prove exact-byte tamper rejection, wrong-principal rejection and KRL revocation, and keep legacy unsigned evidence separate. Never commit generated private keys, reviewer trust files, signatures from real reviews, manuscripts or private reviewer text. Do not describe a valid reviewer-ledger signature as authenticity of the reveal-key Candidate A/B mapping; that authority/provenance boundary remains separate.

For Phase 19 literary-review changes, run the dedicated `Phase 19 Literary Review` workflow. Credential-free tests must cover native review, artifact persistence/staleness, provider-schema validation, alignment protocol validation, and deterministic operation with alignment/provider tooling absent. Compile the optional BGE alignment adapter on Linux and Apple Silicon without fetching model weights in CI. Never convert an unavailable provider/aligner into a silent pass.

For Phase 20 publishing changes, run the dedicated `Phase 20 EPUB Round Trip` workflow. It must use only project-owned/synthetic fixture text and assets, validate input/output with EPUBCheck 5.3.0, exercise create -> import -> analyze -> EchoProvider translate -> EPUB export, byte-compare repeated exports, prove the source EPUB remains unchanged, assert language/RTL metadata, preserve representative CSS/image/link/inline markup, run the no-default-features compatibility build, and compile/test publication surfaces on Apple Silicon arm64. The final branch/PR must contain no write-enabled Phase 20 one-shot workflows.

## Forbidden actions

- Do not replace literary translation with unreviewed word-for-word or generic machine translation.
- Do not bypass deterministic quality gates or mark automated output as human-approved.
- Do not silently discard glossary, character, relationship, or translation-memory decisions.
- Do not introduce Python into the core runtime when Rust can reasonably implement the requirement.
- Do not turn optional ML models, external validators, or developer-memory tools into hidden runtime requirements.
- Do not commit manuscripts, generated translations, credentials, private review material, downloaded model checkpoints, or downloaded EPUBCheck binaries.
- Do not put manuscript/translation content into PMC or projectmem as a substitute for native runtime memory.
- Do not guess EPUB structure/provenance when native literary block provenance is incomplete; fail publication export instead.
- Do not break CLI, persistence, manifest, or publishing contracts without migration and documentation.
- Do not force-push shared branches, bypass failing CI/security checks, or mix this repository with another product.

## Development workflow

1. Inspect `README.md`, relevant architecture/roadmap documents, the affected Rust modules, tests, and current GitHub state.
2. Make the smallest coherent change on a focused branch.
3. Add tests for behavior, literary-decision consistency, and regressions.
4. Run formatting, Clippy, tests, build, and task-specific smoke checks; fix failures.
5. Review the diff for secret/manuscript exposure, persistence compatibility, provider coupling, external-dependency provenance, runtime-cost changes, licensing, and quality-gate regressions.
6. Open a concise pull request describing behavior, contracts, and validation.
7. Merge only after required CI and security checks pass and the change is safe; otherwise record the blocker and leave the pull request open.

## Mandatory evidence-first task contract

For every substantive bugfix, feature, refactor, dependency/model/tool decision, persisted-contract change, publishing/format change, performance/reliability change, or task that could end with a claim such as "fixed", "works", "complete", "safe", or "production-ready":

1. Read and follow `.agents/skills/evidence-first-engineering/SKILL.md`.
2. Read and follow `.agents/skills/literary-production-acceptance/SKILL.md` for engine, provider, format, artifact, persistence, desktop, quality, or release behavior.
3. For bugs, establish root cause and reproduce the failure (or gather equivalent concrete evidence) **before** the real fix.
4. Add a regression that exercises the same concrete implementation boundary that failed. A helper/trait-unit test is insufficient when the real path uses another adapter/provider/application/publisher implementation.
5. Research primary/upstream sources before implementation when file-format, platform, provider, model, dependency, licensing, security, rights, or privacy behavior is material.
6. Verify in a ladder: focused regression -> related crate/integration tests -> repository baseline -> affected phase/format/security/platform CI -> artifact/runtime/editorial acceptance where applicable.
7. Perform an explicit convergence review before merge against the original product outcome, not merely the implementation checklist.
8. Do not equate deterministic correctness with literary/editorial quality; human/editorial claims require the corresponding review evidence.
9. Do not equate a generated artifact existing/opening with publication correctness; inspect the contract actually changed.
10. Completion claims must name the strongest actually-proven level: implemented, regression verified, affected CI verified, artifact/runtime verified, editorially reviewed, merged, release/real-project verified.

For broad next-stage requests, this contract applies **in addition to** `project-next-stage`; it does not reduce the required stage scope.\n\nFor scheduled/hourly, long-running, resumed, or tool-heavy engineering work, also read and follow `.agents/skills/agent-session-safety/SKILL.md` before mutation. Revalidate prior checkpoints against current GitHub/phase truth, gate repository/external/destructive actions before execution, and verify the returned result after every mutation.

## Deep next-stage requests

When the user asks to "do the next stage", "continue deeply", "advance the project", or gives an equivalent broad continuation request, do not interpret that as a request for the smallest possible diff.

Read `docs/AGENT_NEXT_STAGE_PROTOCOL.md` and, when the active agent supports repository skills, use `.agents/skills/project-next-stage/SKILL.md`.

For these requests:

- recover current GitHub/repository truth before selecting work;
- choose the **largest safe coherent slice** at the actual frontier;
- perform deep external research when it can materially change architecture, dependency, licensing, security, privacy, platform, or quality decisions;
- include implementation, regression protection, validation, documentation, and durable handoff in the stage;
- use stacked PRs when needed for reviewability rather than jumping over non-canonical prerequisites;
- run an explicit convergence pass and repair material gaps before calling the stage complete;
- update durable project memory when available, while treating verified repository/GitHub state as authoritative implementation evidence.

This special scope rule overrides "smallest coherent change" only for explicit broad next-stage requests. It does **not** permit unrelated scope creep or bypass any repository invariant, forbidden action, test gate, human-review boundary, or merge requirement.

## Phase 24 literary-precision invariants

- Preserve `text-normalization::normalize()` as the comparison/search normalization contract. Use separate publication-quality Persian APIs for typography work.
- Never auto-rewrite literary punctuation, expressive repeated marks, register, slang or prose style under the label of normalization.
- Native Persian typography diagnostics are evidence only; they cannot mark a translation human-approved.
- A literary-review revision proposal is inert until an explicit human acceptance action. Reject stale, multi-target, structurally ambiguous or non-concrete proposals.
- Accepted review patches must flow through the normal translation revision ledger and must stale old quality/review evidence.
- `rbook` is dev/CI-only independent EPUB evidence. Do not move it into normal document-engine dependencies or replace the pinned BookForge reconstruction boundary.
- Do not add BookNLP, FastCoref, Hazm, DadmaTools or another model/NLP stack to defaults without a rights-safe benchmark proving a concrete gap plus license/security review.
- Do not duplicate existing Context Packet v2 or relevant-only glossary/canon selection when adopting ideas from document-translation research.

## Phase 25 narrative-speaker invariants

- Speaker attribution belongs to `literary-intelligence-engine`; canonical character identity remains owned by `CharacterBible`.
- Resolve only supported high-precision explicit name/alias + speech-verb patterns by default. Do not guess pronoun/coreference or conversational turn-taking.
- Never infer character gender from names or use gender assumptions to resolve `he/she/they`.
- Do not treat a vocative/name inside quoted text as the speaker.
- Preserve the `asked <object>` guard and quote-local cue isolation; cues cannot cross another quotation or a hard pre-quote sentence boundary, and conflicting local character cues fail closed.
- Unresolved/ambiguous dialogue is a valid output. Never turn lack of attribution into a silent pass or fabricated character.
- Context Packet speaker maps have Deterministic authority, not Canonical/HumanApproved authority.
- Keep speaker context bounded; do not dump whole-book dialogue or model traces into provider context.
- Permanent speaker-attribution CI must remain project-owned/network-free unless a future phase explicitly adopts an external benchmark with reviewed rights.
- Do not add BookNLP, ModernBookNLP, FastCoref, Maverick, BookCoref, Renard, Torch, Transformers or spaCy to default dependencies without a new benchmark/license/security decision.
- Any future speaker/coreference sidecar is optional evidence only and must fail without breaking normal translation.

For Phase 25 changes, run the dedicated `Phase 25 Narrative Speaker Intelligence` workflow. It must cover native speaker attribution, project-owned benchmark provenance, zero incorrect resolved labels on the committed corpus, Context Packet integration, locked Linux validation and Apple Silicon compilation/tests.

## Phase 26 coreference-evidence invariants

- Coreference model output is evidence only. It must never create, merge, rename, or mutate CharacterBible canon automatically.
- A model cluster may enter translation context only when explicit canonical-name/approved-alias mentions inside that cluster resolve to exactly one existing canonical character.
- Clusters with no canonical anchor or multiple conflicting canonical anchors fail closed and are omitted.
- Validate schema, source fingerprint binding, globally unique bounded/safe mention IDs, unique bounded/safe cluster IDs, non-reused spans, aggregate mention limits, character-offset bounds, and exact source-slice text before consuming a response.
- Bound sidecar stdin/stdout/stderr execution: concurrent pipe draining, timeout, stdout/stderr byte ceilings, and explicit oversized-output failure are part of the protocol safety contract.
- Canonicalize accepted clusters/mentions by source position before bounded Context Packet rendering; model return order must not control which evidence survives the output budget.
- Coreference Context Packet items have Inferred authority. Do not upgrade them to Deterministic, Canonical, or HumanApproved merely because they contain a canonical anchor.
- Existing non-coreference translation/context paths must remain usable when the optional sidecar is missing, malformed, timed out, or disabled.
- Keep optional sidecars bounded by input size, cluster/mention limits, and timeout. Do not silently send manuscripts to a remote service.
- Permanent Phase-26 CI uses project-owned synthetic data. External corpora/models require explicit code/checkpoint/data license review before use.
- BookCoref/xCoRe/Maverick remain research-only under reviewed non-commercial terms. FastCoref is not approved until exact model/license/security/resource and measured literary long-span gain are reviewed.
- Do not add Torch, Transformers, spaCy, xCoRe, Maverick, BookCoref, FastCoref, CorPipe or another model stack to default dependencies as part of Phase 26.

For Phase 26 changes, run the dedicated `Phase 26 Long-Span Coreference Evidence` workflow plus the existing Rust/Security/Phase regression gates.

## Phase 27 real-book pilot invariants

- Treat Phase 27 as stacked/non-canonical until Phase 26 PR #111 lands and canonical `main` is verified.
- Chapter reuse requires matching source fingerprint, Context Packet fingerprint, and translation-plan fingerprint. Do not weaken this to source-only or source+context-only reuse.
- The translation-plan fingerprint must represent semantic execution choices: resolved provider/model, target language, style profile, versioned pipeline contract. Do not include `max_chapters` or other purely operational budgets.
- Rebuild completed chapter/paragraph progress from currently valid checkpoints on resume. Never increment old persisted paragraph totals for checkpoints being rediscovered.
- Count completed source paragraphs for operational progress; do not derive completion from the translated alignment-record count.
- A reusable checkpoint requires its structured chapter artifact to match chapter identity, source, context, and plan; EPUB still requires block provenance.
- Export is fail-closed for the current translation plan: partial progress, legacy/mixed-plan chapter artifacts, or stale source artifacts must not be combined into a publishable book.
- Apply `max_chapters` only before new provider work. Reused checkpoints do not consume it, and later valid checkpoints may still be reconstructed after the new-work budget is exhausted.
- `max_chapters` limits newly translated chapters in the current invocation. Reusing a valid checkpoint must not consume that budget.
- Missing/legacy/mismatched plan fingerprints invalidate reuse and trigger regeneration. Never silently mix chapters produced by different provider/model/target/style plans.
- A paused partial run may contain old artifacts on disk, but project status/export authority comes from current-plan progress. Do not mark a mixed partial run complete.
- Permanent Phase-27 CI must use only project-owned synthetic manuscripts and must prove repeated bounded resume reaches exact completion and durable reopen/export.
- Real/user manuscript text and generated translation text must never be copied to GitHub, PMC/projectmem, Linear, CI logs/artifacts, or external evaluation services merely for tracking. Store only non-text operational metadata outside the native project workspace.
- Do not adopt a new document-level metric, workflow engine, cloud persistence layer, translation provider, or model stack in Phase 27 without a separate measured gap and rights/security review.
- Research findings about refinement granularity are advisory. Do not change the EN→FA production pipeline default until project-owned/real-pilot evidence demonstrates improvement.

For Phase 27 changes, run the dedicated `Phase 27 Real-Book Pilot Readiness` workflow plus Rust/Security/Phase 18–26/Desktop/Trusted Release/Project Memory regression gates.

## Phase 28 private whole-book audit invariants

- Never serialize manuscript, translation, revision, Character Bible or glossary prose into the Phase-28 audit.
- Keep mechanical export safety and human-review workflow state as separate fields; do not collapse them into a quality score or overall verdict.
- A mechanically ready book still requires human literary judgment; an attention/stale review is evidence for review, not automatic rejection.
- Review targets must use stable chapter/paragraph identifiers and remain bounded.
- Sampling must preserve early/middle/late coverage and may add longest/dialogue-heavy/manual-edit/stale-review/attention/quality-stale targets.
- Do not add LLM-as-a-judge, a cloud telemetry service, database, new provider/model or external metric to this phase without a separately measured gap and privacy/license/security review.
- Permanent Phase-28 CI must prove text-free serialized output and run on Linux plus Apple Silicon.

- Partial-run sampling must exclude untranslated and stale-plan chapters.
- Respect `max_review_targets = 0`; do not force a minimum sample count.
- `human_review_clear` is meaningful only for mechanically current artifacts; mixed-plan/source-invalid state must keep it false.
- Desktop callers may invoke the audit through Tauri, but all computation remains in Rust `ApplicationService`.


## Phase 29 human pilot review invariants

- Human pilot review records are append-only; never overwrite an earlier decision to make history look current.
- A record is current only when full-chapter source/translation SHA-256 fingerprints plus translation-context and translation-plan fingerprints all match; neighboring chapter edits must stale earlier sign-off.
- Never auto-create `clear` or `accepted_as_is` from model/metric evidence.
- `accepted_as_is` cannot retain a human critical finding; `needs_revision` requires a warning/critical finding.
- Validate source/target spans as Unicode character offsets against the exact current target.
- Do not automatically copy manuscript/translation prose into the ledger or history events.
- Reviewer-authored notes are private local project data; never bridge them into GitHub, PMC/projectmem, CI logs, telemetry or external services automatically.
- `sample_review_complete` is sampled workflow state, not a quality score, export approval, or canon authority.
- Keep all pilot-review rules in Rust `ApplicationService`; Tauri/frontend only invokes and renders them.
- No new QE model, LLM judge, database, telemetry SDK or cloud review service without a separately measured gap and privacy/license/security review.


## Phase 30 desktop pilot-review invariants

- The Pilot Review WebView is a presentation/input surface only. Target selection, currentness, staleness, outcome validation, span validation and sample completion stay in Rust `ApplicationService`.
- Render source, translation and reviewer-authored text only through DOM text nodes/`textContent`; never introduce `innerHTML`/`outerHTML` for project data.
- Do not persist manuscript text, translated text, reviewer notes or pilot-review state in localStorage, sessionStorage, IndexedDB, cookies, telemetry or another frontend-owned store.
- Do not add frontend network `fetch`, remote scripts/assets, analytics or cloud review calls to operate the pilot.
- Preserve `max_review_targets = 0` as a valid explicit caller choice.
- Selecting a target or recording `clear`/`accepted_as_is`/`needs_revision` must never mutate translation text.
- Repairs must use the existing translation editor/manual revision ledger so old quality/review evidence becomes stale and requires re-review.
- Keep `accepted_as_is` available as an explicit human literary decision; automated evidence never creates it.
- Optional finding dimension/severity/span inputs reuse Phase-19/29 schemas; do not create a second taxonomy or duplicate Rust validation rules in JavaScript.
- Phase 30 adds no QE model, LLM judge, automatic highlighter/rewrite, database, telemetry SDK, provider or runtime dependency.
- For Phase 30 changes, run the dedicated `Phase 30 Pilot Review Workspace` workflow plus every existing Phase/Desktop/Trusted Release/Project Memory workflow triggered by the diff. Rust CI, Security and Phase-20 publication are inherited only while the diff has no engine/Cargo/publication changes; if that scope changes, those exact-head gates are mandatory before merge.


## Phase 31 provider qualification invariants

- `AtriaProvider` is experimental/research-only in Phase 31. Do not add `atria` to ApplicationService provider selection, `ApplicationCapabilities.translation_providers`, desktop provider controls, or `auto`.
- Never send a user manuscript to a new provider merely to test compatibility. The qualification command may use only a corpus whose existing schema validation marks it rights-safe.
- Read Atria credentials only from `ATRIA_API_KEY`; never commit, persist, log, or bridge provider secrets to project memory.
- Use Atria's documented Responses endpoint/model/output-limit contract directly; do not reuse OpenAI-specific undocumented request fields.
- Keep Atria `max_output_tokens` within 1..=65,536 and fail closed on invalid configuration.
- Qualification must exercise the existing default literary pipeline and save a normal Phase-21 candidate submission so evidence stays comparable.
- Partial qualification runs must be clearly marked incomplete.
- Deterministic anchors/reference metrics/LLM judges never grant production admission or choose an overall literary winner.
- Human blind literary review is required before proposing any new production provider.
- Phase 31 reports must state that production admission is not granted.
- The dedicated Phase-31 workflow must prove the experimental adapter, offline EchoProvider qualification path, no accidental production wiring, no dependency-manifest change, and Apple Silicon compatibility.

- Qualification must measure provider-call latency and capture Responses input/output token usage when returned; absence of token telemetry must be explicit rather than silently treated as zero.
