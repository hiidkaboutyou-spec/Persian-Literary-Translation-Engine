"""Synthetic XML controls are not evidence of running Microsoft Word."""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from compare import compare, main, ReviewError, W

NS = W[1:-1]
TAG = "PLTEBookContentsV1"
HEADINGS = (("فصل اوّل", 1), ("بخش اوّل", 2), ("فصل دوم", 1))


def p(style, content):
    return f'<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>{content}</w:p>'


def text(s):
    return f'<w:r><w:t>{s}</w:t></w:r>'


def field(code, label):
    return (f'<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
            f'<w:r><w:instrText>{code}</w:instrText></w:r>'
            f'<w:r><w:fldChar w:fldCharType="separate"/></w:r>{label}')


def end_field():
    return '<w:r><w:fldChar w:fldCharType="end"/></w:r>'


def document(updated):
    rows = []
    prose = []
    for i, (title, level) in enumerate(HEADINGS):
        a = ("_Toc" if updated else "Book") + str(i)
        b = f'<w:bookmarkStart w:id="{i}" w:name="{a}"/>'
        close = f'<w:bookmarkEnd w:id="{i}"/>'
        label = text(title) if not updated else text(title[:2]) + text(title[2:])
        pages = ""
        if updated:
            pages = ("<w:r><w:tab/></w:r>"
                     + field(f" PAGEREF {a} \\h ", text("۳۴۵"[i]))
                     + end_field())
        link = f'<w:hyperlink w:anchor="{a}">{label}{pages}</w:hyperlink>'
        rows.append(p(f"TOC{level}", (field(' TOC \\o "1-9" \\h ', "") if i == 0 else "") + link))
        prose += [p(f"Heading{level}", b + label + close), p("Normal", text("شیرین می‌رود."))]
    contents = (f'<w:sdt><w:sdtPr><w:tag w:val="{TAG}"/></w:sdtPr><w:sdtContent>'
                + p("TOCHeading", text("فهرست مطالب")) + "".join(rows)
                + p("Normal", end_field()) + "</w:sdtContent></w:sdt>")
    return (f'<w:document xmlns:w="{NS}"><w:body>' + p("Title", text("باغ روشن")) + contents
            + "".join(prose) + "<w:sectPr/></w:body></w:document>")


class CompareTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.before = self.write("before", document(False))
        self.expected = hashlib.sha256(self.before.read_bytes()).hexdigest()

    def write(self, name, xml):
        out = self.root / (name + ".docx")
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("word/document.xml", xml)
        return out

    def rejected(self, xml, reason):
        with self.assertRaisesRegex(ReviewError, "^" + reason + "$"):
            compare(self.before, self.write("after", xml), self.expected)

    def test_exact_book_matches_even_when_runs_and_bookmark_names_change(self):
        report = compare(self.before, self.write("updated", document(True)), self.expected)
        self.assertEqual(report["result"], "structural-pass")
        self.assertEqual(report["validated_heading_links"], 3)
        self.assertEqual(report["cached_page_fields"], 3)
        self.assertFalse(report["native_word_or_visual_signoff"])
        self.assertNotIn("شیرین", json.dumps(report, ensure_ascii=False))

    def test_original_does_not_count_as_updated(self):
        self.rejected(document(False), "page-field-count")

    def test_click_target_cannot_silently_change(self):
        self.rejected(document(True).replace('w:anchor="_Toc0"', 'w:anchor="_Toc1"'),
                      "contents-link-target-mismatch")

    def test_page_field_must_still_point_to_same_heading(self):
        self.rejected(document(True).replace("PAGEREF _Toc0", "PAGEREF _Toc1"),
                      "page-field-target-mismatch")

    def test_errors_or_non_chronological_page_numbers_cannot_pass(self):
        self.rejected(document(True).replace(text("۳"), text("خطا")),
                      "missing-or-mismatched-page-number")
        self.rejected(document(True).replace(text("۳"), text("۹")), "invalid-page-number-order")

    def test_half_space_loss_is_not_normalized_away(self):
        self.rejected(document(True).replace("شیرین می‌رود.", "شیرین می رود."),
                      "visible-manuscript-changed")

    def test_doctype_is_inconclusive_not_parsed(self):
        self.rejected("<!DOCTYPE x>" + document(True), "unsupported-document-xml")

    def test_sha_mismatch_cannot_produce_a_pass(self):
        with self.assertRaisesRegex(ReviewError, "baseline-sha256-mismatch"):
            compare(self.before, self.write("updated", document(True)), "0" * 64)

    def test_no_private_text_in_cli_diagnostics(self):
        after = self.write("after", document(True).replace("شیرین می‌رود.", "متن خصوصی"))
        out = io.StringIO()
        with patch("sys.argv", ["compare.py", str(self.before), str(after), "--expected-before-sha256", self.expected]):
            with contextlib.redirect_stdout(out):
                self.assertEqual(main(), 2)
        self.assertEqual(json.loads(out.getvalue()), {"result": "not-verified", "reason": "visible-manuscript-changed"})


if __name__ == "__main__":
    unittest.main()
