# Vazirmatn Non-Latin preview faces

The two WOFF2 assets are unmodified faces from
[Vazirmatn v33.003](https://github.com/rastikerdar/vazirmatn/releases/tag/v33.003),
commit `83629f877e8f084cc07b47030b5d3a0ff06c76ec`, in
`misc/Non-Latin/fonts/webfonts/`. The upstream notice is in [OFL.txt](OFL.txt).
Verify all three upstream files with `sha256sum -c SHA256SUMS` from this
directory (or `shasum -a 256 -c SHA256SUMS` on macOS).

The faces are used by the explicit private preview font option and the
optional authored EPUB edition for plain TXT projects. That edition bundles
both unmodified faces and the original OFL notice; it does not change the
default EPUB or inject fonts into imported EPUBs. The faces are not installed
on the system, fetched at runtime, or added to DOCX or PDF. Protected
left-to-right text retains the reader's serif fallback. See [the controlled font probe](../../../../../docs/research/cycle-14-vazirmatn-font-probe.md)
for layout evidence and the open exact Persian PDF copy/search gate.
