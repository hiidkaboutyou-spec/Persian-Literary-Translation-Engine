//! All-or-nothing native notes for verified Book IR note pairs.
use super::{directional_run_xml, DocxNavigation};
use crate::{docx::native_notes::AutomaticFormat, BookBlock, BookIr};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

pub(super) struct Mark<'a> {
    pub id: usize,
    pub start: usize,
    pub end: usize,
    pub label: &'a str,
    pub automatic: bool,
    pub endnote: bool,
}

pub(super) struct Notes<'a> {
    pub marks: BTreeMap<&'a str, Vec<Mark<'a>>>,
    pub bodies: BTreeSet<&'a str>,
    pub xml: String,
    pub automatic: Option<(AutomaticFormat, u32)>,
    pub endnote_text: Vec<(String, String)>,
    pub endnote_paragraph_layouts: Vec<Option<Vec<usize>>>,
    pub footnote_text: Vec<(String, String)>,
    pub mixed_footnotes_xml: Option<String>,
    pub mixed_footnote_numbering: Option<(AutomaticFormat, u32)>,
    footnote_placement: Option<crate::models::DocxFootnotePlacement>,
}

pub(super) const PART_TYPE: &str = r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#;
pub(super) const PART_REL: &str = r#"<Relationship Id="rIdBookFootnotes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>"#;

pub(super) const ENDNOTE_PART_TYPE: &str = r#"<Override PartName="/word/endnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"/>"#;
pub(super) const ENDNOTE_PART_REL: &str = r#"<Relationship Id="rIdBookEndnotes" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes" Target="endnotes.xml"/>"#;

pub(super) const SETTINGS_TYPE: &str = r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#;
pub(super) const SETTINGS_REL: &str = r#"<Relationship Id="rIdBookSettings" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#;

pub(super) fn plain_run(run: &crate::InlineRun) -> bool {
    run.strong_spans.is_empty()
        && run.em_spans.is_empty()
        && run.sup_spans.is_empty()
        && run.sub_spans.is_empty()
}

// The editable projection uses double LF for both true Word paragraph
// boundaries and two soft breaks. Only the source-owned ordinal map tells
// us which pairs should end a native paragraph.
fn endnote_text_paragraphs<'a>(body: &'a str, boundaries: &[usize]) -> Option<Vec<&'a str>> {
    if !body.contains("\n\n") || boundaries.len() >= 8 {
        return None;
    }
    let lfs = body.match_indices('\n').map(|(i, _)| i).collect::<Vec<_>>();
    let mut output = Vec::with_capacity(boundaries.len() + 1);
    let mut cursor = 0;
    for &boundary in boundaries {
        let at = *lfs.get(boundary)?;
        if at < cursor || lfs.get(boundary.checked_add(1)?) != Some(&(at + 1)) {
            return None;
        }
        output.push(body.get(cursor..at)?);
        cursor = at + 2;
    }
    output.push(body.get(cursor..)?);
    Some(output)
}

impl<'a> Notes<'a> {
    fn numbering(
        endnotes: bool,
        automatic: Option<(AutomaticFormat, u32)>,
        footnote_placement: Option<crate::models::DocxFootnotePlacement>,
    ) -> String {
        let (kind, position) = if endnotes {
            ("endnotePr", r#"<w:pos w:val="docEnd"/>"#.to_owned())
        } else {
            (
                "footnotePr",
                footnote_placement
                    .map(|p| format!(r#"<w:pos w:val="{}"/>"#, p.word_name()))
                    .unwrap_or_default(),
            )
        };
        automatic.map_or_else(String::new, |(format, start)| {
            let number_format = format.word_name();
            format!(
                r#"<w:{kind}>{position}<w:numFmt w:val="{number_format}"/><w:numStart w:val="{start}"/><w:numRestart w:val="continuous"/></w:{kind}>"#
            )
        })
    }

    pub fn properties(&self) -> String {
        format!(
            "{}{}",
            Self::numbering(
                false,
                self.mixed_footnote_numbering,
                self.footnote_placement
            ),
            Self::numbering(
                !self.endnote_text.is_empty(),
                self.automatic,
                self.footnote_placement
            )
        )
    }

    pub fn settings(&self) -> Option<String> {
        self.automatic.map(|_| format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{}</w:settings>"#,
            self.properties()
        ))
    }

    pub fn parts(&self) -> [Option<&str>; 2] {
        if self.endnote_text.is_empty() {
            [Some(&self.xml), None]
        } else {
            [self.mixed_footnotes_xml.as_deref(), Some(&self.xml)]
        }
    }

    pub fn with_automatic_footnotes(mut self, footnotes: Self) -> Option<Self> {
        if self.endnote_text.is_empty()
            || !footnotes.endnote_text.is_empty()
            || !self.bodies.is_disjoint(&footnotes.bodies)
        {
            return None;
        }
        self.mixed_footnote_numbering = Some(footnotes.automatic?);
        self.footnote_placement = footnotes.footnote_placement;
        self.mixed_footnotes_xml = Some(footnotes.xml);
        self.footnote_text = footnotes.footnote_text;
        self.bodies.extend(footnotes.bodies);
        for (id, marks) in footnotes.marks {
            let combined = self.marks.entry(id).or_default();
            combined.extend(marks);
            combined.sort_by_key(|m| m.start);
            if combined.windows(2).any(|pair| pair[0].end > pair[1].start) {
                return None;
            }
        }
        Some(self)
    }

    /// The caller has supplied only provenance-checked native endnote pairs
    /// and has verified the synthetic chapter separately. Do not mix stories.
    pub fn from_recovered_endnotes(
        book: &'a BookIr,
        nav: &DocxNavigation<'_>,
        layouts: &BTreeMap<String, Vec<usize>>,
    ) -> Option<Self> {
        use crate::docx::native_notes::{MAX_NOTES, MAX_PART};
        let count = book.note_references.iter().filter(|r| r.endnote).count();
        if count == 0 || count > MAX_NOTES {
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
            if !r.endnote {
                continue;
            }
            if !r.separate_resource || r.return_span.is_some() {
                return None;
            }
            refs.entry(&r.source_block_id).or_default().push(r);
        }
        let mut notes = Self {
            marks: BTreeMap::new(),
            bodies: BTreeSet::new(),
            automatic: None,
            endnote_text: Vec::with_capacity(count),
            endnote_paragraph_layouts: Vec::with_capacity(count),
            footnote_text: Vec::new(),
            mixed_footnotes_xml: None,
            mixed_footnote_numbering: None,
            footnote_placement: None,
            xml: r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:endnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:endnote>
<w:endnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:endnote>"#.to_owned(),
        };
        let mut applied_layouts = 0;
        for block in &book.blocks {
            let Some(references) = refs.remove(block.id()) else {
                continue;
            };
            let source = paragraphs.get(block.id())?;
            let mut marks = Vec::new();
            for r in references {
                if !super::endnote_links::can_link(nav, source, r.span) {
                    return None;
                }
                let index = notes.endnote_text.len();
                let (format, start) = match notes.automatic {
                    Some(first) => first,
                    None => {
                        let first = AutomaticFormat::start_from_checked_label(&r.label)?;
                        notes.automatic = Some(first);
                        first
                    }
                };
                if format.label_at(start, index).as_deref() != Some(r.label.as_str()) {
                    return None;
                }
                let body = paragraphs.get(r.target_block_id.as_str())?;
                if !notes.bodies.insert(&body.id)
                    || body
                        .runs
                        .iter()
                        .any(|run| nav.relationship_id(run).is_some() || !plain_run(run))
                {
                    return None;
                }
                let text = body
                    .runs
                    .iter()
                    .map(|r| r.text.as_str())
                    .collect::<String>();
                let prefix = format!("{}. ", r.label);
                let unlabelled = text.strip_prefix(&prefix)?;
                if unlabelled.len() > MAX_PART || unlabelled.contains(['\r', '\0']) {
                    return None;
                }
                let id = notes.endnote_text.len() + 1;
                let _ = write!(notes.xml, r#"<w:endnote w:id="{id}">"#);
                let layout = layouts.get(&r.target_block_id);
                let body_parts = if let Some(boundaries) = layout {
                    applied_layouts += 1;
                    endnote_text_paragraphs(unlabelled, boundaries)?
                } else if !unlabelled.contains("\n\n") {
                    vec![unlabelled]
                } else {
                    return None;
                };
                notes.endnote_paragraph_layouts.push(layout.cloned());
                let mut left = prefix.len();
                for (i, paragraph) in body_parts.into_iter().enumerate() {
                    if i >= 8
                        || paragraph.trim().is_empty()
                        || paragraph.starts_with('\n')
                        || paragraph.ends_with('\n')
                    {
                        return None;
                    }
                    notes.xml.push_str(
                        r#"<w:p><w:pPr><w:pStyle w:val="BookFootnote"/><w:bidi/></w:pPr>"#,
                    );
                    if i == 0 {
                        notes.xml.push_str(r#"<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:endnoteRef/></w:r>"#);
                    }
                    let right = left.checked_add(paragraph.len())?;
                    let mut offset = 0;
                    let mut previous_cr = false;
                    for run in &body.runs {
                        let end = offset + run.text.len();
                        let lo = left.max(offset);
                        let hi = right.min(end);
                        if lo < hi {
                            let mut bounded = run.clone();
                            bounded.text = run.text.get(lo - offset..hi - offset)?.to_owned();
                            notes.xml.push_str(&directional_run_xml(
                                &bounded,
                                false,
                                &mut previous_cr,
                            ));
                            if notes.xml.len() > MAX_PART {
                                return None;
                            }
                        }
                        offset = end;
                    }
                    notes.xml.push_str("</w:p>");
                    left = right + 2;
                }
                notes.xml.push_str("</w:endnote>");
                marks.push(Mark {
                    id,
                    start: r.span.start,
                    end: r.span.end,
                    label: &r.label,
                    automatic: true,
                    endnote: true,
                });
                notes
                    .endnote_text
                    .push((r.label.clone(), unlabelled.to_owned()));
            }
            notes.marks.insert(block.id(), marks);
        }
        notes.xml.push_str("</w:endnotes>");
        (refs.is_empty()
            && applied_layouts == layouts.len()
            && notes.endnote_text.len() == count
            && notes.xml.len() <= MAX_PART)
            .then_some(notes)
    }

    pub fn from_book(book: &'a BookIr, nav: &DocxNavigation<'_>, expected: usize) -> Option<Self> {
        let footnotes = || {
            book.note_references
                .iter()
                .filter(|r| !r.endnote && !r.separate_resource)
        };
        if expected == 0
            || expected != footnotes().count()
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
        for r in footnotes() {
            refs.entry(&r.source_block_id).or_default().push(r);
        }
        // Match physical citation order, not source-assigned block IDs.
        // Automatic numbering also avoids duplicate custom marks in some
        // editors, but only when it preserves every source label exactly.
        let mut labels = book
            .blocks
            .iter()
            .filter_map(|block| refs.get(block.id()))
            .flatten()
            .map(|r| crate::docx::native_notes::automatic_label(&r.label));
        let automatic_start = labels.next().flatten().filter(|start| {
            labels
                .zip((*start + 1)..)
                .all(|(label, expected)| label == Some(expected))
        });
        let automatic = automatic_start.is_some();
        if !automatic && book.docx_footnote_placement.is_some() {
            return None;
        }
        if !automatic
            && footnotes().any(|r| {
                let mut chars = r.label.chars();
                !matches!(chars.next(), Some('0'..='9' | '۰'..='۹' | '٠'..='٩'))
                    || chars.next().is_some()
            })
        {
            return None;
        }
        let mut notes = Self {
            marks: BTreeMap::new(),
            bodies: BTreeSet::new(),
            automatic: automatic_start.map(|start| (AutomaticFormat::Decimal, start)),
            endnote_text: Vec::new(),
            endnote_paragraph_layouts: Vec::new(),
            footnote_text: Vec::with_capacity(expected),
            mixed_footnotes_xml: None,
            mixed_footnote_numbering: None,
            footnote_placement: book.docx_footnote_placement,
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
                    automatic,
                    endnote: false,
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
                if automatic {
                    notes.footnote_text.push((
                        r.label.clone(),
                        body.runs.iter().map(|r| r.text.as_str()).collect(),
                    ));
                }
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
                endnote: false,
                separate_resource: false,
                return_span: None,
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
    #[test]
    fn only_a_complete_unpadded_decimal_sequence_gets_automatic_numbering() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("notes.docx");
        for (pair, automatic, native) in [
            (["1", "2"], true, true),
            (["4", "5"], true, true),
            (["9", "10"], true, true),
            (["1", "3"], false, true),
            (["1", "1"], false, true),
            (["2", "1"], false, true),
            (["0", "1"], false, true),
            (["۱", "۲"], false, true),
            (["1", "٢"], false, true),
            (["98", "100"], false, false),
            (["98", "۹۹"], false, false),
            (["100", "99"], false, false),
            (["098", "099"], false, false),
            (["1", "98"], false, false),
        ] {
            let text = format!("سر {} میان {} آخر", pair[0], pair[1]);
            let mut book = BookIr::new("notes", "کتاب");
            for (id, value) in [("body", &text[..]), ("a", "پاورقی یک"), ("b", "پاورقی دو")]
            {
                book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                    id: id.into(),
                    runs: vec![InlineRun::persian(value)],
                    quote: false,
                }));
            }
            let mut from = 0;
            let refs = pair
                .into_iter()
                .zip(["a", "b"])
                .map(|(label, target)| {
                    let start = from + text[from..].find(label).unwrap();
                    from = start + label.len();
                    BookNoteReference {
                        source_block_id: "body".into(),
                        target_block_id: target.into(),
                        label: label.into(),
                        endnote: false,
                        separate_resource: false,
                        return_span: None,
                        span: InlineSpan { start, end: from },
                    }
                })
                .collect();
            book.set_verified_note_references(refs).unwrap();
            assert_eq!(
                super::super::export_book_ir_persian_docx_with_verified_notes(
                    &path, &book, false, 2
                )
                .unwrap(),
                native,
                "{pair:?}"
            );
            let mut package = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
            let document = {
                use std::io::Read as _;
                let mut xml = String::new();
                package
                    .by_name("word/document.xml")
                    .unwrap()
                    .read_to_string(&mut xml)
                    .unwrap();
                xml
            };
            assert_eq!(document.contains("<w:numStart"), automatic, "{pair:?}");
            assert_eq!(
                document.contains("w:customMarkFollows"),
                native && !automatic,
                "{pair:?}"
            );
            let ingested = crate::ingest_file(&path).unwrap();
            let text_units = ingested.translation_units().collect::<Vec<_>>();
            assert_eq!(text_units[0].original_text, text, "{pair:?}");
            assert_eq!(
                text_units.iter().filter(|u| u.source.docx_footnote).count(),
                if native { 2 } else { 0 },
                "{pair:?}"
            );
            assert!(text_units.iter().any(|u| u.original_text == "پاورقی یک"));
            assert!(text_units.iter().any(|u| u.original_text == "پاورقی دو"));
        }
    }
    #[test]
    fn short_automatic_sequence_follows_book_order_not_block_ids() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("notes.docx");
        let mut book = BookIr::new("notes", "کتاب");
        for (id, value) in [
            ("z-first", "سر4"),
            ("extra", "عبارت معمولی8"),
            ("endnotes", "یادداشتِ پایانی."),
            ("a-later", "عبارت5"),
            ("note-first", "یادداشتِ چهار"),
            ("note-later", "یادداشتِ پنج"),
        ] {
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                id: id.into(),
                runs: vec![InlineRun::persian(value)],
                quote: false,
            }));
        }
        let reference = |source: &str, body: &str, notes: &str, label: &str| {
            let start = body.find(label).unwrap();
            BookNoteReference {
                source_block_id: source.into(),
                target_block_id: notes.into(),
                label: label.into(),
                endnote: false,
                separate_resource: false,
                return_span: None,
                span: InlineSpan {
                    start,
                    end: start + 1,
                },
            }
        };
        let endnote = BookNoteReference {
            endnote: true,
            ..reference("extra", "عبارت معمولی8", "endnotes", "8")
        };
        book.set_verified_note_references(vec![
            endnote,
            reference("a-later", "عبارت5", "note-later", "5"),
            reference("z-first", "سر4", "note-first", "4"),
        ])
        .unwrap();
        assert!(
            super::super::export_book_ir_persian_docx_with_verified_notes(&path, &book, false, 2)
                .unwrap()
        );
        let ingested = crate::ingest_file(&path).unwrap();
        assert_eq!(
            ingested
                .translation_units()
                .map(|u| u.original_text.as_str())
                .collect::<Vec<_>>(),
            [
                "سر4",
                "یادداشتِ چهار",
                "عبارت معمولی8",
                "یادداشتِ پایانی.",
                "عبارت5",
                "یادداشتِ پنج"
            ]
        );
        let mut package = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut document = String::new();
        use std::io::Read as _;
        package
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        assert!(document.contains(r#"<w:numStart w:val="4"/>"#));
        assert!(!document.contains("w:customMarkFollows"));
        assert_eq!(document.matches("<w:footnoteReference").count(), 2);
        assert!(package.by_name("word/endnotes.xml").is_err());
    }
}
