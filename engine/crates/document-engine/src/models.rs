use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentFormat {
    Pdf,
    Epub,
    Docx,
    Txt,
    Markdown,
}

impl DocumentFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pdf" => Some(Self::Pdf),
            "epub" => Some(Self::Epub),
            "docx" => Some(Self::Docx),
            "txt" => Some(Self::Txt),
            "md" | "markdown" => Some(Self::Markdown),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    pub path: PathBuf,
    pub format: DocumentFormat,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraph: Option<usize>,
    /// Stable source-format block identity when the parser exposes one.
    /// EPUB/BookForge uses this to rebuild translated XHTML without guessing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<String>,
    /// Paired marker IDs read from original EPUB XHTML strong elements.
    /// These are source roles, not formatting inferred from translated prose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_strong_marker_ids: Vec<String>,
    /// Paired marker IDs for source EPUB semantic em (not presentation-only CSS).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_em_marker_ids: Vec<String>,
    /// Paired marker IDs for verified source EPUB baseline shifts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_sup_marker_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_sub_marker_ids: Vec<String>,
    /// Native XHTML br markers; absent for earlier serialized analysis metadata.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_break_marker_ids: Vec<String>,
    /// Nested DOCX heading level retained on a paragraph, not a chapter boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading_level: Option<u8>,
    /// Source-confirmed EPUB block quote or known Word quotation style.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub publication_quote: bool,
    /// Native Word footnote body recovered from the generated note story.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docx_footnote: bool,
    /// Exact byte ranges of labels in the unchanged plain-text projection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docx_native_footnote_marks: Vec<DocxNativeNoteMark>,
    /// Exact label locations from a checked Word endnote story.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docx_native_endnote_marks: Vec<DocxNativeNoteMark>,
    /// Native Word endnote recovered from a verified document-end story.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docx_endnote: bool,
    /// In a recovered endnote containing adjacent LFs, which LF pairs were
    /// true native paragraph boundaries (zero-based LF ordinals). An empty
    /// known list means the pairs were all soft breaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docx_native_endnote_paragraph_breaks: Option<Vec<usize>>,
    /// Native main-story anchors in a verified engine-generated DOCX.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docx_local_note_anchors: Vec<DocxLocalNoteAnchor>,
    /// Generated Word caption style; its preceding shape is independently checked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub docx_figure_caption: bool,
    /// Pinned parser DOM path for a source-typed EPUB caption. Presentation only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_caption_dom_path: Vec<usize>,
    /// An actual XHTML head title with the same simple text as the next
    /// authoritative body heading. This does not change import identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epub_head_title_duplicates: Option<String>,
    /// Explicit, source-confirmed EPUB footnote body, not typography.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub epub_footnote: bool,
    /// Verified, uniquely bound EPUB note labels in this source block.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub epub_note_references: Vec<EpubNoteReference>,
    /// Explicit DOCX scene ornament immediately preceding this scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_break_marker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpubNoteReference {
    pub marker_id: String,
    pub target_block_id: String,
    /// Absent for the original same-document publication profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_resource: Option<String>,
    /// A protected endnote reference; the target stays in its own chapter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub endnote: bool,
    /// A verified flat typed backlink in the exact target block, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_marker_id: Option<String>,
    pub label: String,
}

/// An explicit non-default placement checked against the Word package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocxFootnotePlacement {
    BeneathText,
    SectionEnd,
}

impl DocxFootnotePlacement {
    pub(crate) fn word_name(self) -> &'static str {
        match self {
            Self::BeneathText => "beneathText",
            Self::SectionEnd => "sectEnd",
        }
    }
}

/// An exact native citation owned by the original paragraph and note story.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocxNativeNoteMark {
    /// True only when the original Word endnote used genuine automatic numbering.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic_endnote: bool,
    /// Non-default only, from a complete consistent automatic story.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footnote_placement: Option<DocxFootnotePlacement>,
    pub id: u32,
    pub start: usize,
    pub end: usize,
    pub label: String,
}

/// Citation and backlink use the same local ID within one verified DOCX source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocxLocalNoteAnchor {
    pub id: u16,
    /// Citation numbers are exact and protected. A return label may be edited.
    pub citation_label: Option<String>,
    pub endnote: bool,
}

impl SourceLocation {
    pub fn new(path: impl Into<PathBuf>, format: DocumentFormat) -> Self {
        Self {
            path: path.into(),
            format,
            page: None,
            resource: None,
            chapter: None,
            scene: None,
            paragraph: None,
            block_id: None,
            epub_strong_marker_ids: Vec::new(),
            epub_em_marker_ids: Vec::new(),
            epub_sup_marker_ids: Vec::new(),
            epub_sub_marker_ids: Vec::new(),
            epub_break_marker_ids: Vec::new(),
            heading_level: None,
            publication_quote: false,
            docx_footnote: false,
            docx_native_footnote_marks: Vec::new(),
            docx_native_endnote_marks: Vec::new(),
            docx_endnote: false,
            docx_native_endnote_paragraph_breaks: None,
            docx_local_note_anchors: Vec::new(),
            docx_figure_caption: false,
            epub_caption_dom_path: Vec::new(),
            epub_head_title_duplicates: None,
            epub_footnote: false,
            epub_note_references: Vec::new(),
            scene_break_marker: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ImportanceMetadata {
    pub score: Option<f32>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub language: Option<String>,
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    pub id: String,
    pub scene_id: String,
    pub original_text: String,
    pub position: usize,
    pub source: SourceLocation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: String,
    pub chapter_id: String,
    pub order: usize,
    pub text: String,
    pub importance: ImportanceMetadata,
    pub paragraphs: Vec<Paragraph>,
    pub source: SourceLocation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    pub order: usize,
    /// Compatibility with the original zero-based runtime contract.
    pub index: usize,
    pub content: String,
    pub scenes: Vec<Scene>,
    pub source: SourceLocation,
}

impl Chapter {
    pub fn translated(index: usize, title: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            id: format!("translated-chapter-{}", index + 1),
            title: title.into(),
            order: index + 1,
            index,
            content: content.into(),
            scenes: Vec::new(),
            source: SourceLocation::new("translated", DocumentFormat::Txt),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manuscript {
    pub book: Book,
    pub chapters: Vec<Chapter>,
    pub source: SourceLocation,
}

impl Manuscript {
    pub fn chapter_count(&self) -> usize {
        self.chapters.len()
    }
    pub fn paragraph_count(&self) -> usize {
        self.chapters
            .iter()
            .flat_map(|chapter| &chapter.scenes)
            .map(|scene| scene.paragraphs.len())
            .sum()
    }
    pub fn translation_units(&self) -> impl Iterator<Item = &Paragraph> {
        self.chapters
            .iter()
            .flat_map(|chapter| &chapter.scenes)
            .flat_map(|scene| &scene.paragraphs)
    }
}
