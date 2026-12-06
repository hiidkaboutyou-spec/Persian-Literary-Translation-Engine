use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Current persisted schema version for the canonical publishing model.
///
/// Book IR is intentionally format-neutral: DOCX, EPUB, PDF and the web editor
/// must consume the same semantic document instead of inventing parallel models.
pub const BOOK_IR_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookIr {
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    pub blocks: Vec<BookBlock>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_references: Vec<BookNoteReference>,
    /// Source-owned Word output placement, separate from note roles and text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docx_footnote_placement: Option<crate::models::DocxFootnotePlacement>,
}

impl BookIr {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            schema_version: BOOK_IR_SCHEMA_VERSION,
            id: id.into(),
            title: title.into(),
            author: None,
            metadata: BTreeMap::new(),
            blocks: Vec::new(),
            note_references: Vec::new(),
            docx_footnote_placement: None,
        }
    }

    pub fn set_verified_note_references(
        &mut self,
        references: Vec<BookNoteReference>,
    ) -> Result<(), BookIrError> {
        if references.is_empty() {
            return Ok(());
        }
        self.validate()?;
        self.note_references = self
            .valid_note_references(references.iter())
            .into_iter()
            .cloned()
            .collect();
        Ok(())
    }

    fn valid_note_references<'a>(
        &self,
        references: impl Iterator<Item = &'a BookNoteReference>,
    ) -> Vec<&'a BookNoteReference> {
        use std::collections::{BTreeMap, BTreeSet};
        let paragraphs = self
            .blocks
            .iter()
            .filter_map(|block| match block {
                BookBlock::Paragraph(p) => Some((p.id.as_str(), p)),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let mut references = references.collect::<Vec<_>>();
        let mut occurrences = BTreeMap::new();
        let mut sources = BTreeSet::new();
        for r in &references {
            *occurrences
                .entry(r.target_block_id.as_str())
                .or_insert(0_u32) += 1;
            sources.insert(r.source_block_id.as_str());
        }
        references.sort_by_key(|r| (r.source_block_id.as_str(), r.span.start, r.span.end));
        let mut styled_by_source = BTreeMap::new();
        let mut accepted: Vec<&BookNoteReference> = Vec::new();
        for r in references {
            let Some(source) = paragraphs.get(r.source_block_id.as_str()) else {
                continue;
            };
            let Some(target) = paragraphs.get(r.target_block_id.as_str()) else {
                continue;
            };
            if occurrences.get(r.target_block_id.as_str()) != Some(&1)
                || sources.contains(r.target_block_id.as_str())
                || target.quote
                || target.runs.iter().all(|run| run.text.trim().is_empty())
                || r.span.start >= r.span.end
                || r.label.is_empty()
                || accepted.last().is_some_and(|prior| {
                    prior.source_block_id == r.source_block_id && prior.span.end > r.span.start
                })
            {
                continue;
            }
            let styled = styled_by_source
                .entry(r.source_block_id.as_str())
                .or_insert_with(|| styled_segments(&source.runs));
            let matched = styled
                .partition_point(|(off, _)| *off <= r.span.start)
                .checked_sub(1)
                .and_then(|i| styled.get(i))
                .and_then(|(off, text)| text.get(r.span.start - off..r.span.end - off))
                == Some(r.label.as_str());
            if matched {
                accepted.push(r);
            }
        }
        accepted
    }

    pub(crate) fn has_quotes(&self) -> bool {
        self.blocks
            .iter()
            .any(|block| matches!(block, BookBlock::Paragraph(p) if p.quote))
    }

    pub fn validate(&self) -> Result<(), BookIrError> {
        if self.schema_version != BOOK_IR_SCHEMA_VERSION {
            return Err(BookIrError::UnsupportedSchema(self.schema_version));
        }
        if self.id.trim().is_empty() {
            return Err(BookIrError::MissingId("book"));
        }

        let mut ids = std::collections::BTreeSet::new();
        for block in &self.blocks {
            let id = block.id();
            if id.trim().is_empty() {
                return Err(BookIrError::MissingId("block"));
            }
            if !ids.insert(id) {
                return Err(BookIrError::DuplicateId(id.to_string()));
            }
            let runs = match block {
                BookBlock::Paragraph(paragraph) => &paragraph.runs,
                BookBlock::ChapterHeading(heading) => &heading.runs,
                BookBlock::SceneBreak(_) => continue,
            };
            for run in runs {
                if run.text.is_empty() && matches!(block, BookBlock::Paragraph(_)) {
                    return Err(BookIrError::EmptyInlineRun(id.to_string()));
                }
                if !valid_inline_spans(&run.text, &run.strong_spans) {
                    return Err(BookIrError::InvalidStrongSpan(id.to_string()));
                }
                if !valid_inline_spans(&run.text, &run.em_spans) {
                    return Err(BookIrError::InvalidEmSpan(id.to_string()));
                }
                if !valid_inline_spans(&run.text, &run.sup_spans)
                    || !valid_inline_spans(&run.text, &run.sub_spans)
                    || script_spans_overlap(&run.sup_spans, &run.sub_spans)
                {
                    return Err(BookIrError::InvalidScriptSpan(id.to_string()));
                }
            }
        }
        if !self.note_references.is_empty() {
            let found = self.valid_note_references(self.note_references.iter());
            if found.len() != self.note_references.len()
                || !found.into_iter().eq(&self.note_references)
            {
                return Err(BookIrError::InvalidNoteReferences);
            }
        }
        Ok(())
    }
}

fn styled_segments(runs: &[InlineRun]) -> Vec<(usize, &str)> {
    let mut segments = Vec::new();
    let mut offset = 0;
    for run in runs {
        let mut local = 0;
        run.for_styled_text(|text, _, _, _| {
            if !text.is_empty() {
                let end = local + text.len();
                segments.push((offset + local, &run.text[local..end]));
                local = end;
            }
        });
        offset += run.text.len();
    }
    segments
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BookBlock {
    ChapterHeading(HeadingBlock),
    Paragraph(ParagraphBlock),
    SceneBreak(SceneBreakBlock),
}

impl BookBlock {
    pub fn id(&self) -> &str {
        match self {
            Self::ChapterHeading(block) => &block.id,
            Self::Paragraph(block) => &block.id,
            Self::SceneBreak(block) => &block.id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadingBlock {
    pub id: String,
    pub level: u8,
    pub runs: Vec<InlineRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParagraphBlock {
    pub id: String,
    pub runs: Vec<InlineRun>,
    /// Indented, source-confirmed block quotation; false for ordinary prose.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quote: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneBreakBlock {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineRun {
    pub text: String,
    #[serde(default)]
    pub direction: TextDirection,
    #[serde(default)]
    pub protection: RunProtection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Nonoverlapping UTF-8 byte ranges for verified semantic strong emphasis.
    /// Keep them inside a single direction/protection run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strong_spans: Vec<StrongSpan>,
    /// Nonoverlapping UTF-8 ranges for semantic emphasis, independent of strong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub em_spans: Vec<InlineSpan>,
    /// Exact, source-confirmed horizontal text retained at a different baseline.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sup_spans: Vec<InlineSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_spans: Vec<InlineSpan>,
}

impl InlineRun {
    pub(crate) fn for_styled_text(
        &self,
        mut visit: impl FnMut(&str, bool, bool, Option<InlineScript>),
    ) {
        let tracks = [
            &self.strong_spans,
            &self.em_spans,
            &self.sup_spans,
            &self.sub_spans,
        ];
        if tracks.iter().all(|track| track.is_empty()) {
            visit(&self.text, false, false, None);
            return;
        }
        let mut positions = [0; 4];
        let mut position = 0;
        while position < self.text.len() {
            let mut active = [false; 4];
            let mut next = self.text.len();
            for (index, spans) in tracks.iter().enumerate() {
                let left = &mut positions[index];
                while spans.get(*left).is_some_and(|span| span.end <= position) {
                    *left += 1;
                }
                if let Some(span) = spans.get(*left) {
                    active[index] = span.start <= position;
                    next = next.min(if active[index] { span.end } else { span.start });
                }
            }
            let script = if active[2] {
                Some(InlineScript::Sup)
            } else if active[3] {
                Some(InlineScript::Sub)
            } else {
                None
            };
            visit(&self.text[position..next], active[0], active[1], script);
            position = next;
        }
    }

    pub fn persian(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            direction: TextDirection::Rtl,
            protection: RunProtection::Editable,
            lang: Some("fa-IR".to_string()),
            strong_spans: Vec::new(),
            em_spans: Vec::new(),
            sup_spans: Vec::new(),
            sub_spans: Vec::new(),
        }
    }

    pub fn protected_ltr(text: impl Into<String>, kind: ProtectedKind) -> Self {
        Self {
            text: text.into(),
            direction: TextDirection::Ltr,
            protection: RunProtection::Protected(kind),
            lang: Some("en-US".to_string()),
            strong_spans: Vec::new(),
            em_spans: Vec::new(),
            sup_spans: Vec::new(),
            sub_spans: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookNoteReference {
    pub source_block_id: String,
    pub target_block_id: String,
    /// Byte range of the exact label in the concatenated visible source runs.
    pub span: InlineSpan,
    pub label: String,
    /// An endnote retains its position in the notes chapter; not a footnote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub endnote: bool,
    /// The note body was source-verified in a separate EPUB resource.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub separate_resource: bool,
    /// Byte range of an existing source-verified backlink within the note body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_span: Option<InlineSpan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineSpan {
    pub start: usize,
    pub end: usize,
}

pub type StrongSpan = InlineSpan;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InlineScript {
    Sup,
    Sub,
}
impl InlineScript {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Sup => "sup",
            Self::Sub => "sub",
        }
    }
}

pub(crate) fn script_spans_overlap(sup: &[InlineSpan], sub: &[InlineSpan]) -> bool {
    let (mut a, mut b) = (0, 0);
    while let (Some(s), Some(t)) = (sup.get(a), sub.get(b)) {
        if s.end <= t.start {
            a += 1;
        } else if t.end <= s.start {
            b += 1;
        } else {
            return true;
        }
    }
    false
}

pub(crate) fn valid_inline_spans(text: &str, spans: &[StrongSpan]) -> bool {
    let mut previous_end = 0;
    spans.iter().all(|span| {
        let valid = previous_end <= span.start
            && span.start < span.end
            && text.is_char_boundary(span.start)
            && text.is_char_boundary(span.end);
        previous_end = span.end;
        valid
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TextDirection {
    Rtl,
    Ltr,
    #[default]
    Auto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", content = "kind", rename_all = "snake_case")]
pub enum RunProtection {
    #[default]
    Editable,
    Protected(ProtectedKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedKind {
    Url,
    Email,
    Isbn,
    Identifier,
    Code,
    FilePath,
    ExplicitLatin,
    Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookIrError {
    UnsupportedSchema(u32),
    MissingId(&'static str),
    DuplicateId(String),
    EmptyInlineRun(String),
    InvalidStrongSpan(String),
    InvalidEmSpan(String),
    InvalidScriptSpan(String),
    InvalidNoteReferences,
    PrintBookRequiresPaper,
    ParagraphStyleRequiresPaper,
    PrintTextRequiresPaper,
    TighterPrintTextRequiresB5,
    PrintSceneRuleRequiresPaper,
    PrintBindingMarginsRequirePaper,
    OuterFoliosRequirePrintBook,
    PrintBookRequiresTitleAndOpeningChapter,
}

/// One auto-direction isolate already resolves on its own. For a fragmented
/// paragraph, admit only ASCII Latin prose and a fixed set of neutral
/// typography; other scripts, explicit RTL, and bidi controls stay as authored.
pub(crate) fn bounded_latin_prose_group(runs: &[InlineRun]) -> bool {
    if runs.len() < 2 {
        return false;
    }
    let mut has_prose = false;
    for run in runs {
        if run.direction == TextDirection::Rtl {
            return false;
        }
        for ch in run.text.chars() {
            if ch.is_ascii_alphabetic() && matches!(run.protection, RunProtection::Editable) {
                has_prose = true;
            }
            if !(ch.is_ascii_graphic()
                || matches!(ch, ' ' | '\n' | '\t' | '\u{a0}' | '\u{2010}'..='\u{2015}'
                    | '\u{2018}'..='\u{201f}' | '\u{2026}'))
            {
                return false;
            }
        }
    }
    has_prose
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersecting_roles_do_not_split_the_direction_run() {
        let mut run = InlineRun::persian("ابجد");
        run.strong_spans.push(InlineSpan { start: 0, end: 6 });
        run.em_spans.push(InlineSpan { start: 2, end: 8 });
        let mut pieces = Vec::new();
        run.for_styled_text(|value, strong, em, _| pieces.push((value.to_string(), strong, em)));
        assert_eq!(
            pieces,
            [
                ("ا".to_string(), true, false),
                ("بج".to_string(), true, true),
                ("د".to_string(), false, true),
            ]
        );
        assert_eq!(run.direction, TextDirection::Rtl);
        assert!(valid_inline_spans(&run.text, &run.em_spans));
        run.em_spans[0].start = 1;
        assert!(!valid_inline_spans(&run.text, &run.em_spans));
    }

    #[test]
    fn validated_strong_ranges_use_visible_utf8_bytes_and_keep_old_json_readable() {
        let old_json = r#"{"text":"باغِ نو","direction":"rtl","protection":{"mode":"editable"}}"#;
        let mut run: InlineRun = serde_json::from_str(old_json).unwrap();
        assert!(run.strong_spans.is_empty());
        assert_eq!(serde_json::to_string(&run).unwrap(), old_json);
        run.strong_spans.push(StrongSpan {
            start: 0,
            end: "باغِ".len(),
        });
        let mut pieces = Vec::new();
        run.for_styled_text(|value, strong, em, _| {
            assert!(!em);
            pieces.push((value.to_string(), strong));
        });
        assert_eq!(
            pieces,
            [("باغِ".to_owned(), true), (" نو".to_owned(), false)]
        );
        let mut book = BookIr::new("book", "title");
        let p = ParagraphBlock {
            quote: false,
            id: "p".into(),
            runs: vec![run],
        };
        book.blocks.push(BookBlock::Paragraph(p.clone()));
        let serialized = serde_json::to_string(&book).unwrap();
        let reread: BookIr = serde_json::from_str(&serialized).unwrap();
        assert_eq!(reread, book);
        assert!(reread.validate().is_ok());
        let mut malformed = p;
        malformed.runs[0].strong_spans[0].end = 1; // Interior of a Persian code point.
        book.blocks[0] = BookBlock::Paragraph(malformed);
        assert_eq!(
            book.validate(),
            Err(BookIrError::InvalidStrongSpan("p".into()))
        );
    }

    #[test]
    fn versioned_book_ir_round_trips_without_losing_protected_runs() {
        let mut book = BookIr::new("book-1", "نمونه");
        book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
            quote: false,
            id: "p-1".to_string(),
            runs: vec![
                InlineRun::persian("به "),
                InlineRun::protected_ltr("OpenAI.com", ProtectedKind::Url),
                InlineRun::persian(" نگاه کن."),
            ],
        }));

        book.validate().unwrap();
        let json = serde_json::to_string(&book).unwrap();
        let restored: BookIr = serde_json::from_str(&json).unwrap();

        assert_eq!(restored, book);
        assert_eq!(restored.schema_version, BOOK_IR_SCHEMA_VERSION);
        let BookBlock::Paragraph(paragraph) = &restored.blocks[0] else {
            panic!("expected paragraph");
        };
        assert_eq!(paragraph.id, "p-1");
        assert_eq!(paragraph.runs[1].direction, TextDirection::Ltr);
        assert_eq!(
            paragraph.runs[1].protection,
            RunProtection::Protected(ProtectedKind::Url)
        );
    }

    #[test]
    fn validation_rejects_duplicate_stable_block_ids() {
        let mut book = BookIr::new("book-1", "نمونه");
        for _ in 0..2 {
            book.blocks.push(BookBlock::Paragraph(ParagraphBlock {
                quote: false,
                id: "same-id".to_string(),
                runs: vec![InlineRun::persian("متن")],
            }));
        }
        assert_eq!(
            book.validate(),
            Err(BookIrError::DuplicateId("same-id".to_string()))
        );
    }

    #[test]
    fn validation_fails_closed_on_unknown_schema_version() {
        let mut book = BookIr::new("book-1", "نمونه");
        book.schema_version = BOOK_IR_SCHEMA_VERSION + 1;
        assert_eq!(
            book.validate(),
            Err(BookIrError::UnsupportedSchema(BOOK_IR_SCHEMA_VERSION + 1))
        );
    }
}
