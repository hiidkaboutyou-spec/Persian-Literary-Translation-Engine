//! Word navigation for source-verified endnotes that stay in the Notes chapter.
//! In-flow text and the document's native footnote story are untouched.
use super::{notes, Bookmark, DocxNavigation};
use crate::{BookBlock, BookIr, InlineSpan};
use std::collections::BTreeMap;

const MAX_LINKS: usize = 256;

pub(super) struct Link<'a> {
    pub span: InlineSpan,
    pub target: &'a str,
}

#[derive(Default)]
pub(super) struct EndnoteLinks<'a> {
    by_source: BTreeMap<&'a str, Vec<(InlineSpan, &'a str)>>,
    by_target: BTreeMap<&'a str, Bookmark>,
}

impl<'a> EndnoteLinks<'a> {
    pub fn from_book(
        book: &'a BookIr,
        navigation: &DocxNavigation<'_>,
        native: Option<&notes::Notes<'_>>,
    ) -> Self {
        let references = || book.note_references.iter().filter(|r| r.endnote);
        let count = references().count();
        let Some(last) = navigation
            .heading_count()
            .checked_add(count)
            .and_then(|n| u32::try_from(n).ok())
        else {
            return Self::default();
        };
        if count == 0 || count > MAX_LINKS {
            return Self::default();
        }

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
            // Book IR guarantees the exact label occupies a styled segment.
            // A Word hyperlink must not nest inside another link's run.
            let Some(source) = paragraphs.get(from) else {
                continue;
            };
            let mut offset = 0;
            let can_link = source.runs.iter().any(|run| {
                let start = offset;
                offset += run.text.len();
                start <= reference.span.start
                    && reference.span.end <= offset
                    && navigation.relationship_id(run).is_none()
            });
            if !can_link || !paragraphs.contains_key(to) {
                continue;
            }
            let Some(id) = ids.next() else {
                return Self::default();
            };
            result.by_target.insert(
                to,
                Bookmark {
                    id,
                    name: format!("BookEndnote_{id}"),
                },
            );
            result
                .by_source
                .entry(from)
                .or_default()
                .push((reference.span, to));
        }
        result
    }

    pub fn bookmark(&self, block_id: &str) -> Option<&Bookmark> {
        self.by_target.get(block_id)
    }

    pub fn links(&self, block_id: &str) -> Vec<Link<'_>> {
        self.by_source
            .get(block_id)
            .into_iter()
            .flatten()
            .filter_map(|(span, to)| {
                Some(Link {
                    span: *span,
                    target: &self.by_target.get(to)?.name,
                })
            })
            .collect()
    }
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
