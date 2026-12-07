# Literary Engine: desktop and browser experience

## Product direction

An English workspace for English-to-Persian literary translation. Give the manuscript the quiet visual hierarchy of a book interior: paper, dark green ink, clear section markers, and no decorative distractions in the editing pane. Keep Persian prose, punctuation, and the intended RTL direction intact. Desktop is the full local project manager; the initial browser experience is a private, standalone chapter workspace. A runnable local browser experience is not a hosted web application.

## Delivery sequence

| Track | Build | Acceptance |
| --- | --- | --- |
| 1. Desktop workspace | Give Project, Workflow, and Translation Editor a clear order; group secondary reviews and tools. Improve open/create and first-use guidance without adding a required setup step. | Existing controls and draft guards behave the same. Usable at 320, 412, 768 and 1440 CSS pixels; tab navigation and visible focus; light and dark. |
| 2. Chapter editing | Use parallel source and Persian panels when wide, then stack without losing selection or edits. Put review/restore actions, edited state and save outcome near the text. | Persian content stays RTL, English chrome stays LTR, and mixed words/URLs don't reorder surrounding controls. Loading, stale, invalid, unsaved and saved states are distinguishable. |
| 3. Browser workspace | Give the generated chapter editor English controls and the same visual language. Open loaded projects through a safe, scoped local workflow; clearly distinguish opening draft files, previewing them, and writing a project revision. Work toward a usable browser entry point rather than exposing the desktop bridge. | Start from the documented web entry point with a synthetic manuscript, edit and review, download and reopen a draft and regenerate checked outputs without losing text. No private manuscript uploads or scope expansion. A URL served only for local use must be labeled local. |
| 4. Release candidate | Verify the actual desktop package and browser on real entrypoints, preserve the publication contracts, and close or list known blockers. | Synthetic end-to-end including keyboard, zoom and RTL; no inaccessible traps or clipping on tested surfaces; native Word click/update/save/reopen, independent PDF copy/search, and retail macOS trust gates remain distinct. Do not equate green CI with deployment, platform sign-off, or completion. |

## Reference decisions

- [Novalist](https://github.com/Novalist-Project/novalist-official) and [Tinta](https://github.com/whitealyan/tinta): take inspiration from clear divisions between planning, writing, review, and a private local workspace; do not copy source or visual assets.
- [W3C Reflow](https://www.w3.org/WAI/WCAG22/Understanding/reflow) and [Focus Not Obscured](https://www.w3.org/WAI/WCAG22/Understanding/focus-not-obscured-minimum): test keyboard focus and the 320 CSS pixel viewport alongside wide layouts. These checks do not imply blanket compliance.
- [MDN directionality](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Global_attributes/dir): set explicit language/direction on known Persian prose; let unknown project names follow their own content direction. Do not use page direction as a substitute for manuscript direction.

## Scope boundaries

Keep the Book IR and revision authority in the Rust application. Do not connect a broad desktop or experimental loopback bridge to an external URL. The public release also depends on the [publishing gates](PERSIAN_PUBLISHING_ENGINE.md); Word, exact Persian PDF text, and retail macOS signing are deliberately not bypassed by UI work.
