# Synthetic Microsoft Word TOC evidence

The Cycle 14 Word export produces an editable DOCX with a live table of
contents. The [LibreOffice rendering probe](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/pull/169)
checks a different layer. This tool is a local before/after comparison for
the native Word review: it can flag a wrong chapter link, missing page field,
or changed manuscript text that a screenshot of the contents would miss.

Use the supplied **synthetic** proof or make a fresh one from the exact
candidate checkout. Do not use the real manuscript, overwrite the original
proof, or upload either file to a repository or CI run.

## Run the native check

1. Preserve and hash the untouched DOCX. Open a copy in **Microsoft Word
   desktop** (not Word on the web or LibreOffice). Record the Word version,
   OS, and the original SHA-256. Decline any unexpected links/prompts; the
   chapter jumps are internal.
2. Follow each contents link and check the exact heading it lands on. In
   **References**, choose **Update Table → Update entire table**, not just
   page numbers. Confirm right-to-left labels and page-number alignment;
   check Persian half-spaces, joined glyphs and the mixed-script sample in
   the chapters. Save, close, reopen in desktop Word, and verify those links
   and page numbers again. Keep the saved copy separate.
3. Compare the two local files using Python 3.10+ and the *original* digest.
   The structural report can accompany the human observation; it is not a
   substitute for it.

```bash
# Optional: generate a controlled package from the exact candidate checkout.
(cd engine && cargo run --locked -p document-engine --example synthetic_word_layout \
  -- /tmp/bookforge-word-before.docx --word-contents)
shasum -a 256 /tmp/bookforge-word-before.docx

# After desktop Word has saved and reopened a separate copy:
python3 tools/word-review/compare.py \
  /tmp/bookforge-word-before.docx /tmp/bookforge-word-after.docx \
  --expected-before-sha256 ORIGINAL_SHA256
```

The check reads only `word/document.xml` from each bounded package. It does
not extract files, open links, launch Word, change either file or reveal
manuscript text. It compares visible body paragraphs and chapter headings
without stripping half-spaces or normalizing punctuation, and matches each
table label and link to that exact heading. Word may rename bookmarks on
update. The supported saved format must retain one live linked TOC, a real
cached PAGEREF for each row and a positive, non-descending displayed page
sequence. The tool does not verify physical pages; do that in Word.

Exit `0` is a structural match, **not** proof that Word wrote the file, an
independent sign-off, or a release pass. Exit `2` means unverified, including
an unsupported Word XML variant. Preserve the files and review the reported
reason rather than weakening checks to make the result green. Review
evidence should say who ran Word and which version, whether each link was
clicked before/after updating, and whether the file reopened without layout
problems. This does not change the release workflow.

```bash
python3 -B -m unittest discover -s tools/word-review -v
```

Unit tests use fabricated packages to exercise data shapes and negative
controls; CI cannot claim a native app check from these.
