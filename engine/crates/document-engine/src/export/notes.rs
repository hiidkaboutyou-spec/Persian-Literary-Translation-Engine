//! All-or-nothing native notes for verified Book IR note pairs.
use super::{directional_run_xml, DocxNavigation};
use crate::{BookBlock, BookIr};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

pub(super) struct Mark<'a> {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub label: &'a str,
}

pub(super) struct Notes<'a> {
    pub marks: BTreeMap<&'a str, Vec<Mark<'a>>>,
    pub bodies: BTreeSet<&'a str>,
    pub xml: String,
}

pub(super) const PART_TYPE: &str = r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#;
pub(super) const PART_REL: &str = r#"<Relationship Id="rIdBookFootnotes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>"#;

impl<'a> Notes<'a> {
    pub fn from_book(book: &'a BookIr, nav: &DocxNavigation<'_>, expected: usize) -> Option<Self> {
        if expected == 0
            || expected != book.note_references.len()
            || expected > crate::docx::native_notes::MAX_NOTES
        {
            return None;
        }
        let paragraphs = book
            .blocks
            .iter()
            .filter_map(|b| match b {
                BookBlock::Paragraph(p) => Some((p.id.as_str(), p)),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let mut refs = BTreeMap::<&str, Vec<_>>::new();
        for r in &book.note_references {
            // In an independent office round-trip a multi-character custom
            // mark can also appear as ordinary body text. Single numeric
            // characters are verified; preserve all notes in flow otherwise.
            let mut label = r.label.chars();
            if !matches!(label.next(), Some('0'..='9' | '۰'..='۹' | '٠'..='٩'))
                || label.next().is_some()
            {
                return None;
            }
            refs.entry(&r.source_block_id).or_default().push(r);
        }
        let mut notes = Self {
            marks: BTreeMap::new(),
            bodies: BTreeSet::new(),
            xml: r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#.to_owned(),
        };
        let mut next = 1;
        for block in &book.blocks {
            let Some(references) = refs.remove(block.id()) else {
                continue;
            };
            let source = paragraphs.get(block.id())?;
            let mut marks = Vec::new();
            for r in references {
                let body = paragraphs.get(r.target_block_id.as_str())?;
                // This profile does not move additional external links into a
                // different story with its own relationship scope.
                if body
                    .runs
                    .iter()
                    .any(|run| nav.relationship_id(run).is_some())
                {
                    return None;
                }
                let mut offset = 0;
                for run in &source.runs {
                    let end = offset + run.text.len();
                    if offset <= r.span.start
                        && r.span.end <= end
                        && nav.relationship_id(run).is_some()
                    {
                        return None;
                    }
                    offset = end;
                }
                if !notes.bodies.insert(&body.id) {
                    return None;
                }
                marks.push(Mark {
                    id: next,
                    start: r.span.start,
                    end: r.span.end,
                    label: &r.label,
                });
                let _ = write!(
                    notes.xml,
                    r#"<w:footnote w:id="{next}"><w:p><w:pPr><w:pStyle w:val="BookFootnote"/><w:bidi/></w:pPr><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r>"#
                );
                let mut previous_cr = false;
                for run in &body.runs {
                    notes
                        .xml
                        .push_str(&directional_run_xml(run, false, &mut previous_cr));
                    if notes.xml.len() > crate::docx::native_notes::MAX_PART {
                        return None;
                    }
                }
                notes.xml.push_str("</w:p></w:footnote>");
                next += 1;
            }
            notes.marks.insert(block.id(), marks);
        }
        notes.xml.push_str("</w:footnotes>");
        (refs.is_empty() && notes.xml.len() <= crate::docx::native_notes::MAX_PART).then_some(notes)
    }
}

#[cfg(test)]
mod tests {
    use crate::{BookBlock, BookIr, BookNoteReference, InlineRun, InlineSpan, ParagraphBlock};

    #[test]
    fn exact_multiple_marks_keep_neighboring_text_and_fallback_has_no_partial_notes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.docx");
        let body = "سر ۳ میان 7\nآخر";
        let a = "یادداشتِ یک & <نشانه>";
        let b = "یادداشتِ دوم";
        let mut book = BookIr::new("notes", "کتاب");
        book.author = Some("نام نویسنده".into());
        book.blocks
            .push(BookBlock::ChapterHeading(crate::HeadingBlock {
                id: "opening".into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل اول")],
            }));
        for (id, value) in [("body", body), ("b", b), ("a", a)] {
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                id: id.into(),
                runs: vec![InlineRun::persian(value)],
                quote: false,
            }));
        }
        let reference = |target: &str, label: &str| {
            let start = body.find(label).unwrap();
            BookNoteReference {
                source_block_id: "body".into(),
                target_block_id: target.into(),
                label: label.into(),
                span: InlineSpan {
                    start,
                    end: start + label.len(),
                },
            }
        };
        book.set_verified_note_references(vec![reference("b", "7"), reference("a", "۳")])
            .unwrap();
        assert!(
            super::super::export_book_ir_persian_docx_with_verified_notes(&file, &book, true, 2)
                .unwrap()
        );
        let manuscript = crate::ingest_file(&file).unwrap();
        let units = manuscript.translation_units().collect::<Vec<_>>();
        assert_eq!(
            units
                .iter()
                .map(|p| p.original_text.as_str())
                .collect::<Vec<_>>(),
            [body, a, b]
        );
        assert!(
            !units[0].source.docx_footnote
                && units[1].source.docx_footnote
                && units[2].source.docx_footnote
        );
        assert!(units[1]
            .source
            .block_id
            .as_deref()
            .is_some_and(|s| s.ends_with("-1")));
        assert!(units[2]
            .source
            .block_id
            .as_deref()
            .is_some_and(|s| s.ends_with("-2")));

        assert!(
            !super::super::export_book_ir_persian_docx_with_verified_notes(&file, &book, true, 3)
                .unwrap()
        );
        let manuscript = crate::ingest_file(&file).unwrap();
        assert!(manuscript
            .translation_units()
            .all(|p| !p.source.docx_footnote));
        let plain = crate::load_docx_file(&file).unwrap();
        assert!(plain.text.contains(a) && plain.text.contains(b));
        let package = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
        assert!(!package
            .file_names()
            .any(|n| n.unwrap() == "word/footnotes.xml"));

        // A single unsupported mark keeps both note bodies in flow even if
        // the other note is fully verified.
        let BookBlock::Paragraph(main) = &mut book.blocks[1] else {
            panic!("expected opening body")
        };
        main.runs[0].text = body.replace('7', "[7]");
        let r = book
            .note_references
            .iter_mut()
            .find(|r| r.label == "7")
            .unwrap();
        r.span.end += 2;
        r.label = "[7]".into();
        assert!(
            !super::super::export_book_ir_persian_docx_with_verified_notes(&file, &book, true, 2)
                .unwrap()
        );
        let plain = crate::load_docx_file(&file).unwrap();
        assert!(plain.text.contains("[7]") && plain.text.contains(a) && plain.text.contains(b));
    }
}
