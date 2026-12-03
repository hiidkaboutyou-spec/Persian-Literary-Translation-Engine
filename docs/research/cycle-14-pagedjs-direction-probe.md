# Cycle 14: synthetic Paged.js direction and completeness probe

**Decision:** keep native Chromium printing as the research control. Paged.js
0.4.3 is not ready to replace it for Persian books: the unchanged right-to-left
root lost most of the printable text, and making only the pagination container
left-to-right recovered the text but did not satisfy scene placement or exact
Persian extraction. No renderer or PDF export is enabled by this note.

## Controlled comparison

The input was the checked-in
[synthetic Book IR book](https://github.com/hiidkaboutyou-spec/Persian-Literary-Translation-Engine/blob/4741a653720fadbc6ce67949b76862a6d70ec9be/engine/crates/document-engine/examples/synthetic_print_probe.rs)
rendered with each experimental paper profile. It has 60 repeated URL and
email anchors, four half-spaces per paragraph, three scene markers, and a
final Persian sentence with a combining mark. No user manuscript, networked
browser assets, project upload, or real translation provider was involved.

| Print path | A5 pages | ISO B5 pages | Exact URL / email / half-space counts, A5; B5 | Scene markers, A5; B5 |
| --- | ---: | ---: | --- | --- |
| Native Chromium, unchanged HTML | 10 | 11 | 60 / 60 / 240; 60 / 60 / 240 | 3; 3 |
| Paged.js, unchanged `html[dir=rtl]` | 1 | 1 | 5 / 5 / 20; 4 / 4 / 16 | 0; 0 |
| Paged.js, left-to-right container and right-to-left `main` | 10 | 11 | 60 / 60 / 240; 60 / 60 / 240 | 3; 3 |

The unmodified Paged.js runs reported all 61 paragraph IDs in the live DOM,
even though most visible print content was lost. This is a negative control
for accepting page count or DOM existence as proof of publication completeness.

In the split-direction runs, the computed heading/text direction stayed RTL
and all 21 pages were visually inspected. A5 placed a scene marker on the last
nonblank line of page 5 and the first line of page 9; B5 put markers at the
end of pages 2 and 9. Native controls had text on both sides of each marker
on its page. Replacing only the scene rule's `avoid-page` values with
`avoid` in the diagnostic CSS did not eliminate this regression.

Neither renderer retained the final word byte-for-byte in Poppler layout
extraction. The source `پایانِ` (U+0650 after U+0646) extracted as
`پایاِن` (U+0650 before U+0646) in both split-direction runs and both
native controls. Consequently these results do not establish Persian
copy/search correctness, even where page counts and visual direction agree.

## Reproduction boundaries

1. At the linked fixture commit use `cargo run --locked --quiet -p
   document-engine --example synthetic_print_probe -- compact-paperback`
   from `engine`, then repeat with `large-reading`. Redirect stdout to
   separate local HTML files. Do not mix in real books.
2. Use Chrome for Testing Headless Shell 158.0.8127.107 for Linux x64 and
   the local [Paged.js 0.4.3 package](https://registry.npmjs.org/pagedjs/0.4.3)
   (MIT). The package's published integrity is
   `sha512-YtAN9JAjsQw1142gxEjEAwXvOF5nYQuDwnQ67RW2HZDkMLI+b4RsBE37lULZa9gAr6kDAOGBOhXI4wGMoY3raw==`.
   Extract just `dist/paged.polyfill.js`: its SHA-256 is
   `f59f361802416c770d549a647958649af2cf6601999924bc00e4f507dad5269f`.
   This is verification for the diagnostic, not permission to vendor or use a
   CDN at runtime.
3. With the browser sandbox enabled in a separate no-egress network namespace,
   open each local file through the DevTools pipe. Print the unmodified
   control with `Page.printToPDF` and `preferCSSPageSize: true`. For the Paged.js
   trials, set `window.PagedConfig = {auto: false}`, evaluate the pinned,
   locally verified bundle via DevTools on the synthetic page only, await
   `window.PagedPolyfill.preview()` and `document.fonts.ready`, and print.
   The split-direction variant changes only the diagnostic DOM before preview:
   set `document.documentElement.dir = 'ltr'` and
   `document.querySelector('main').dir = 'rtl'`. The application HTML and its
   content security policy remain unchanged. See the [Paged.js Previewer
   docs](https://pagedjs.org/devdocs/Previewer.html) for the pagination API.
4. Use `pdfinfo` to verify page count and trim, `pdftoppm` to inspect the
   rendering, and `pdftotext -layout` to compare exact Unicode and scene
   placements. Count anchors and verify the end text rather than relying
   on DOM metrics. Repeat against additional synthetic cases and actual
   viewer search/clipboard before considering any product integration.
