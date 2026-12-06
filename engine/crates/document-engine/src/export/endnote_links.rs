//! Word navigation for source-verified notes that stay in a separate chapter.
//! In-flow text and the document's native footnote story are untouched.
use super::{notes, Bookmark, DocxNavigation};
use crate::{BookBlock, BookIr, InlineSpan};
use std::collections::BTreeMap;

const MAX_LINKS: usize = 256;

pub(super) struct Link {
    pub span: InlineSpan,
    pub target: String,
    pub inline_bookmark: Option<Bookmark>,
}

#[derive(Default)]
pub(super) struct EndnoteLinks<'a> {
    by_source: BTreeMap<&'a str, Vec<Link>>,
    by_target: BTreeMap<&'a str, Bookmark>,
}

impl<'a> EndnoteLinks<'a> {
    pub fn from_book(
        book: &'a BookIr,
        navigation: &DocxNavigation<'_>,
        native: Option<&notes::Notes<'_>>,
    ) -> Self {
        let references = || {
            book.note_references
                .iter()
                .filter(|r| r.endnote || r.separate_resource)
        };
        let count = references().count();
        if count == 0 || count > MAX_LINKS {
            return Self::default();
        }
        let Some(last) = navigation
            .heading_count()
            .checked_add(count * 2)
            .and_then(|n| u32::try_from(n).ok())
        else {
            return Self::default();
        };

        let paragraphs = book
            .blocks
            .iter()
            .filter_map(|block| match block {
                BookBlock::Paragraph(p) => Some((p.id.as_str(), p)),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let mut result = Self::default();
        let mut ids = (1..=last).skip(navigation.heading_count());
        for reference in references() {
            let from = reference.source_block_id.as_str();
            let to = reference.target_block_id.as_str();
            if native.is_some_and(|notes| notes.bodies.contains(from) || notes.bodies.contains(to))
            {
                continue;
            }
            let (Some(source), Some(target)) = (paragraphs.get(from), paragraphs.get(to)) else {
                continue;
            };
            // A Word hyperlink must not nest inside another link's run.
            if !can_link(navigation, source, reference.span) {
                continue;
            }
            let (Some(id), Some(back_id)) = (ids.next(), ids.next()) else {
                return Self::default();
            };
            let name = if reference.endnote {
                format!("BookEndnote_{id}")
            } else {
                format!("BookSeparateNote_{id}")
            };
            let back_name = format!("BookNoteOrigin_{back_id}");
            let reverse = reference
                .return_span
                .filter(|span| can_link(navigation, target, *span));
            result.by_target.insert(
                to,
                Bookmark {
                    id,
                    name: name.clone(),
                },
            );
            result.by_source.entry(from).or_default().push(Link {
                span: reference.span,
                target: name,
                inline_bookmark: reverse.map(|_| Bookmark {
                    id: back_id,
                    name: back_name.clone(),
                }),
            });
            if let Some(span) = reverse {
                result.by_source.entry(to).or_default().push(Link {
                    span,
                    target: back_name,
                    inline_bookmark: None,
                });
            }
        }
        result
    }

    pub fn bookmark(&self, block_id: &str) -> Option<&Bookmark> {
        self.by_target.get(block_id)
    }

    pub fn links(&self, block_id: &str) -> &[Link] {
        self.by_source.get(block_id).map_or(&[], Vec::as_slice)
    }
}

pub(super) fn can_link(
    navigation: &DocxNavigation<'_>,
    paragraph: &crate::ParagraphBlock,
    span: InlineSpan,
) -> bool {
    if span.start >= span.end {
        return false;
    }
    let mut offset = 0;
    for run in &paragraph.runs {
        if navigation.relationship_id(run).is_some() {
            offset += run.text.len();
            continue;
        }
        let mut found = false;
        run.for_styled_text(|text, _, _, _| {
            if offset <= span.start && span.end <= offset + text.len() {
                found = text
                    .get(span.start - offset..span.end - offset)
                    .is_some_and(|s| {
                        !s.trim().is_empty() && s.trim() == s && !s.chars().any(char::is_control)
                    });
            }
            offset += text.len();
        });
        if found {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BookNoteReference, HeadingBlock, InlineRun, ParagraphBlock};
    use std::io::Read;

    const CITATION: &str = "کنارِ بندر ۹۸ هوا آرام شد.";
    const NOTE: &str = "متنِ فارسی یادداشتِ پایان کتاب.";
    const LABEL: &str = "۹۸";

    fn book() -> (BookIr, BookNoteReference) {
        let mut book = BookIr::new("book", "کتاب");
        let p = |id: &str, text: &str| {
            BookBlock::Paragraph(ParagraphBlock {
                id: id.into(),
                runs: vec![InlineRun::persian(text)],
                quote: false,
            })
        };
        book.blocks = vec![
            BookBlock::ChapterHeading(HeadingBlock {
                id: "chapter".into(),
                level: 1,
                runs: vec![InlineRun::persian("فصل")],
            }),
            p("reference", CITATION),
            BookBlock::ChapterHeading(HeadingBlock {
                id: "notes".into(),
                level: 1,
                runs: vec![InlineRun::persian("یادداشت‌ها")],
            }),
            p("body", NOTE),
        ];
        let start = CITATION.find(LABEL).unwrap();
        let r = BookNoteReference {
            source_block_id: "reference".into(),
            target_block_id: "body".into(),
            span: InlineSpan {
                start,
                end: start + LABEL.len(),
            },
            label: LABEL.into(),
            endnote: true,
            separate_resource: false,
            return_span: None,
        };
        (book, r)
    }

    #[test]
    fn exact_endnote_label_links_to_distinct_body_bookmark_without_new_text() {
        let (mut book, reference) = book();
        book.set_verified_note_references(vec![reference]).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        for with_contents in [false, true] {
            let path = tmp.path().join(if with_contents {
                "contents.docx"
            } else {
                "plain.docx"
            });
            super::super::export_canonical_book(&path, &book, with_contents, 0).unwrap();
            let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
            let read = |z: &mut zip::ZipArchive<std::fs::File>, name: &str| {
                let mut out = String::new();
                z.by_name(name).unwrap().read_to_string(&mut out).unwrap();
                out
            };
            let document = read(&mut z, "word/document.xml");
            let target = r#"w:id="3" w:name="BookEndnote_3"/>"#;
            assert_eq!(document.matches(target).count(), 1);
            let citation = document
                .split_once(r#"<w:hyperlink w:anchor="BookEndnote_3" w:history="1">"#)
                .unwrap();
            assert!(citation.0.contains("کنارِ بندر "));
            assert!(citation
                .1
                .split_once("</w:hyperlink>")
                .unwrap()
                .0
                .contains(">۹۸</w:t>"));
            assert!(citation.1.split_once(target).unwrap().1.contains(NOTE));
            assert_eq!(document.matches("۹۸").count(), 1);
            assert!(read(&mut z, "word/styles.xml").contains(r#"w:styleId="BookLink""#));
            assert!(!read(&mut z, "word/_rels/document.xml.rels").contains("BookEndnote_"));
            assert!(z.by_name("word/endnotes.xml").is_err());
            let imported = crate::ingest_file(path).unwrap();
            let text = imported
                .translation_units()
                .map(|p| p.original_text.as_str())
                .collect::<Vec<_>>();
            assert!(text.contains(&CITATION));
            assert!(text.contains(&NOTE));
        }
    }

    #[test]
    fn internal_link_and_native_footnote_share_a_run_without_moving_the_endnote() {
        let (mut book, endnote) = book();
        let text = format!("{CITATION} نشانهٔ دیگر 1");
        let start = text.find('1').unwrap();
        let BookBlock::Paragraph(reference) = &mut book.blocks[1] else {
            panic!("citation paragraph");
        };
        reference.runs = vec![InlineRun::persian(text.clone())];
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            id: "footnote".into(),
            runs: vec![InlineRun::persian("متنِ فارسی پانوشت.")],
            quote: false,
        }));
        book.set_verified_note_references(vec![
            endnote,
            BookNoteReference {
                source_block_id: "reference".into(),
                target_block_id: "footnote".into(),
                span: InlineSpan {
                    start,
                    end: start + 1,
                },
                label: "1".into(),
                endnote: false,
                separate_resource: false,
                return_span: None,
            },
        ])
        .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("both.docx");
        assert!(super::super::export_canonical_book(&path, &book, true, 1).unwrap());
        let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut body = String::new();
        z.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut body)
            .unwrap();
        let forward = body.find(r#"w:anchor="BookEndnote_3""#).unwrap();
        let foot = body.find("<w:footnoteReference ").unwrap();
        let end = body.find(r#"w:name="BookEndnote_3""#).unwrap();
        assert!(forward < foot && foot < end);
        assert!(body.contains(NOTE));
        assert!(z.by_name("word/footnotes.xml").is_ok());
        assert!(z.by_name("word/endnotes.xml").is_err());
        let imported = crate::ingest_file(path).unwrap();
        assert!(imported
            .translation_units()
            .any(|u| u.original_text == text));
        assert!(imported.translation_units().any(|u| {
            u.original_text == "متنِ فارسی پانوشت." && u.source.docx_footnote
        }));
    }

    #[test]
    fn sourced_return_links_to_exact_forward_mark_but_invalid_range_stays_plain() {
        let (mut original, mut reference) = book();
        let body = format!("{NOTE} بازگشت");
        let start = body.find("بازگشت").unwrap();
        let BookBlock::Paragraph(target) = &mut original.blocks[3] else {
            panic!("body paragraph");
        };
        target.runs = vec![InlineRun::persian(body.clone())];
        let tmp = tempfile::tempdir().unwrap();
        for (start, use_reverse) in [(start, true), (start + 1, false)] {
            let path = tmp.path().join(if use_reverse {
                "reverse.docx"
            } else {
                "unsafe-range.docx"
            });
            let mut book = original.clone();
            reference.return_span = Some(InlineSpan {
                start,
                end: body.len(),
            });
            book.set_verified_note_references(vec![reference.clone()])
                .unwrap();
            super::super::export_canonical_book(&path, &book, false, 0).unwrap();
            let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
            let mut body_xml = String::new();
            z.by_name("word/document.xml")
                .unwrap()
                .read_to_string(&mut body_xml)
                .unwrap();
            assert!(body_xml.contains(r#"w:anchor="BookEndnote_3""#));
            assert_eq!(
                body_xml.matches(r#"w:name="BookNoteOrigin_4""#).count(),
                usize::from(use_reverse)
            );
            assert_eq!(
                body_xml.matches(r#"w:anchor="BookNoteOrigin_4""#).count(),
                usize::from(use_reverse)
            );
            assert_eq!(body_xml.matches("بازگشت").count(), 1);
            let manuscript = crate::ingest_file(path).unwrap();
            assert!(manuscript
                .translation_units()
                .any(|u| u.original_text == body));
        }
    }

    #[test]
    fn two_notes_in_the_same_paragraph_return_to_their_own_citations() {
        let (mut book, mut first) = book();
        let other_label = "۹۹";
        let text = format!("{CITATION} نشانهٔ دیگر {other_label}");
        let other_start = text.find(other_label).unwrap();
        let BookBlock::Paragraph(source) = &mut book.blocks[1] else {
            panic!("source");
        };
        source.runs = vec![InlineRun::persian(text)];
        let label = "بازگشت";
        let first_body = format!("{NOTE} {label}");
        let BookBlock::Paragraph(body) = &mut book.blocks[3] else {
            panic!("body");
        };
        body.runs = vec![InlineRun::persian(first_body.clone())];
        first.return_span = Some(InlineSpan {
            start: first_body.len() - label.len(),
            end: first_body.len(),
        });
        let second_body = format!("یادداشتِ دوم. {label}");
        let second = BookNoteReference {
            source_block_id: first.source_block_id.clone(),
            target_block_id: "body2".into(),
            span: InlineSpan {
                start: other_start,
                end: other_start + other_label.len(),
            },
            label: other_label.into(),
            endnote: true,
            separate_resource: false,
            return_span: Some(InlineSpan {
                start: second_body.len() - label.len(),
                end: second_body.len(),
            }),
        };
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            id: "body2".into(),
            runs: vec![InlineRun::persian(second_body)],
            quote: false,
        }));
        book.set_verified_note_references(vec![second, first])
            .unwrap();
        let nav = DocxNavigation::from_book(&book).unwrap();
        let linked = EndnoteLinks::from_book(&book, &nav, None);
        let source = linked.links("reference");
        for (index, id) in ["body", "body2"].into_iter().enumerate() {
            let [returned] = linked.links(id) else {
                panic!("one return anchor per note");
            };
            assert_eq!(source[index].target, linked.bookmark(id).unwrap().name);
            assert_eq!(
                returned.target,
                source[index].inline_bookmark.as_ref().unwrap().name
            );
        }
        assert_ne!(
            linked.links("body")[0].target,
            linked.links("body2")[0].target
        );
    }

    #[test]
    fn separate_footnote_links_without_creating_a_native_note_story() {
        let (mut book, mut r) = book();
        r.endnote = false;
        r.separate_resource = true;
        book.set_verified_note_references(vec![r]).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("separate.docx");
        assert!(!super::super::export_canonical_book(&path, &book, true, 1).unwrap());
        let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut body = String::new();
        z.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut body)
            .unwrap();
        assert!(body.contains(r#"w:anchor="BookSeparateNote_3""#));
        assert!(body.contains(r#"w:name="BookSeparateNote_3""#));
        assert!(body.contains(NOTE));
        assert!(z.by_name("word/footnotes.xml").is_err());
        assert!(z.by_name("word/endnotes.xml").is_err());
    }

    #[test]
    fn ambiguous_target_stays_plain_and_never_earns_a_bookmark() {
        let (mut book, reference) = book();
        book.set_verified_note_references(vec![reference.clone(), reference])
            .unwrap();
        assert!(book.note_references.is_empty());
        let navigation = DocxNavigation::from_book(&book).unwrap();
        let linked = EndnoteLinks::from_book(&book, &navigation, None);
        assert!(linked.bookmark("body").is_none());
        assert!(linked.links("reference").is_empty());
    }
}
