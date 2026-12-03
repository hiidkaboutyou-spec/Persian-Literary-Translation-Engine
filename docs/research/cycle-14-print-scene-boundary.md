# Cycle 14: scene-break placement in the HTML print baseline

The synthetic print probe in #177 showed a scene marker as the first content
on the second page. The offline HTML renderer now discourages page breaks
immediately before and after a scene separator in print media. It leaves CSS
for screen preview, manuscript text, block IDs, and export capabilities
unchanged. This is a soft break preference under
[CSS Fragmentation](https://www.w3.org/TR/css-break-3/), not a pagination
guarantee in all browsers or forced-break situations.

The same three-chapter, 60-paragraph rights-safe fixture was printed with
Chrome Headless Shell 158.0.8127.107 under the same isolated-network
configuration, and checked with Poppler 25.03.0. Each variant printed six
Letter-size pages. Before the change the three printable markers appeared at
nonblank line 1 on page 2, line 19 on page 3, and line 11 on page 5.
Afterward they appeared at line 3 on page 2, line 22 on page 3, and line 15 on
page 5. All 60 URLs and email addresses, 240 ZWNJs, and three scene markers
remained extractable. When checking marker lines, strip BiDi control marks
from the extraction without removing ZWNJs from the manuscript assertions.

HTML printing is not yet a production PDF exporter. The baseline still has
mixed-direction text extraction differences and test words with misplaced
combining marks. An isolated one-paragraph trial adding replacement text
[via `ActualText`](https://pdf-issues.pdfa.org/32000-2-2020/clause14.html)
left the rendered pixels unchanged but did not make extraction exact in
Poppler or pypdf. Chromium already emitted character-level replacement text
in that sample; a coarse extra replacement is not a solution. Do not patch
production PDF streams or widen export capability based on these results.
