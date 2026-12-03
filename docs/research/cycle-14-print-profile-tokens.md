# Cycle 14: bounded paper profiles for offline HTML

The semantic book renderer accepts two explicit print profiles. They change
only browser print styling. The default HTML output stays byte-for-byte
unchanged. No typeface is selected, embedded, or bundled by this patch; no
new export format is advertised.

| Profile | Trim | Top / side / bottom margins | Text |
| --- | --- | --- | --- |
| Compact Paperback | A5, 148 × 210 mm | 18 / 17 / 19 mm | 11 pt, 1.7 line height |
| Large Reading | ISO B5, 176 × 250 mm | 20 / 20 / 21 mm | 14 pt, 1.8 line height |

Both request at least three lines before and after a paragraph split when
the browser can honor that preference. They inherit the print preference
to keep scene separators with their surrounding text. These are starting
profiles, not fixed templates or promises of paperback-ready PDF.

Use only the rights-safe diagnostic example to reproduce this comparison:

```bash
cargo run --locked --manifest-path engine/Cargo.toml -p document-engine \
  --example synthetic_print_probe -- compact-paperback > compact-preview.html
cargo run --locked --manifest-path engine/Cargo.toml -p document-engine \
  --example synthetic_print_probe -- large-reading > large-preview.html
```

Use the offline rendering procedure in
[the original print probe](cycle-14-synthetic-pdf-print-probe.md) for each
HTML file. Chrome Headless Shell 158.0.8127.107 and Poppler 25.03.0 produced
10 A5 pages and 11 B5 pages, respectively. All three scene separators had
text before and after them on the same page. Both retained the 60 protected
URLs and emails and all 240 ZWNJs. The initial 15 pt B5 candidate stranded
the end of the fixture on a one-line final page; 14 pt at the measured
margins gave that page enough surrounding content.

Exact Persian text extraction is still a separate gate. Both profiles
preserve the underlying Book IR and HTML but still exhibit the known
combining-mark ordering difference when Poppler extracts PDF text. This
work does not promote offline HTML printing to a product PDF exporter.
