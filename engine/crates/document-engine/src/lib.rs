//! Document ingestion and publication-export layer.
//! V1 supports UTF-8 plain text, DOCX, EPUB, and text-based PDF files, plus chapter segmentation.

mod book_epub;
pub mod book_html;
pub mod book_ir;
pub mod book_ir_adapter;
pub mod chapter;
pub mod docx;
pub mod epub;
pub mod epub_export;
pub mod epub_figures;
#[cfg(feature = "bookforge-epub")]
mod epub_markers;
#[cfg(feature = "bookforge-epub")]
mod epub_nav_labels;
#[cfg(feature = "bookforge-epub")]
mod epub_note_pairs;
pub mod export;
mod markdown_publication;
pub mod models;
pub mod parser;
pub mod pdf;
mod text;

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use book_epub::{
    render_persian_book_epub, render_persian_book_epub_with_font,
    render_persian_prose_markdown_epub,
};
pub use book_html::{
    render_persian_book_html, render_persian_book_html_with_chapter_layout,
    render_persian_book_html_with_options, render_persian_book_html_with_print_profile,
    BookChapterLayout, BookFontProfile, BookHtmlOptions, BookParagraphStyle, BookPrintFolios,
    BookPrintMargins, BookPrintProfile, BookPrintSceneBreak, BookPrintText,
};
pub use book_ir::{
    BookBlock, BookIr, BookIrError, BookNoteReference, HeadingBlock, InlineRun, InlineSpan,
    ParagraphBlock, ProtectedKind, RunProtection, SceneBreakBlock, StrongSpan, TextDirection,
    BOOK_IR_SCHEMA_VERSION,
};
pub use book_ir_adapter::{
    manuscript_to_book_ir, manuscript_to_book_ir_with_inline_spans,
    manuscript_to_book_ir_with_script_spans, manuscript_to_book_ir_with_strong_spans,
    primary_heading_block_id,
};
pub use chapter::split_into_chapters;
pub use docx::load_docx_file;
pub use docx::local_note_graph::project_docx_local_note_markers;
pub use epub::load_epub_file;
pub use epub_export::{
    export_translated_epub, export_translated_epub_with_chapter_labels, EpubBlockTranslation,
    EpubExportReport,
};
#[cfg(feature = "bookforge-epub")]
pub use epub_markers::{
    preserves_epub_note_reference_labels, preserves_epub_paragraph_markers,
    visible_epub_flat_marker_span, visible_epub_note_spans, visible_epub_publication_text,
    visible_epub_publication_with_emphasis, visible_epub_publication_with_roles,
    visible_epub_publication_with_scripts, visible_epub_publication_with_strong,
    EpubEmphasisRanges,
};
pub use export::{
    export_book_ir_persian_docx, export_book_ir_persian_docx_with_contents,
    export_book_ir_persian_docx_with_verified_assets,
    export_book_ir_persian_docx_with_verified_notes, export_persian_docx,
};
pub use markdown_publication::verify_markdown_prose_for_epub;
pub use models::{
    Book, Chapter, DocumentFormat, ImportanceMetadata, Manuscript, Paragraph, Scene, SourceLocation,
};
pub use parser::{legacy_document_identity, DocumentIngestor, ManuscriptParser};
pub use pdf::load_pdf_file;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub title: String,
    pub text: String,
}

#[derive(Debug)]
pub enum DocumentError {
    Io(io::Error),
    Zip(zip::result::ZipError),
    UnsupportedFormat(PathBuf),
    CorruptedFile(String),
    EmptyDocument(PathBuf),
    ParsingFailure(String),
    InvalidStructure(String),
    MarkdownEpubChapterTooLong,
}

impl fmt::Display for DocumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::Zip(error) => write!(formatter, "document archive error: {error}"),
            Self::UnsupportedFormat(path) => write!(
                formatter,
                "unsupported document format for {} (supported: .txt, .md, .docx, .epub, .pdf)",
                path.display()
            ),
            Self::CorruptedFile(message) => write!(formatter, "corrupted document: {message}"),
            Self::EmptyDocument(path) => write!(formatter, "document is empty: {}", path.display()),
            Self::ParsingFailure(message) => {
                write!(formatter, "document parsing failed: {message}")
            }
            Self::MarkdownEpubChapterTooLong => write!(formatter, "invalid document structure: a translated Markdown EPUB chapter exceeds the 512 KiB proof bound"),
            Self::InvalidStructure(message) => {
                write!(formatter, "invalid document structure: {message}")
            }
        }
    }
}

impl std::error::Error for DocumentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Zip(error) => Some(error),
            Self::UnsupportedFormat(_)
            | Self::CorruptedFile(_)
            | Self::EmptyDocument(_)
            | Self::ParsingFailure(_)
            | Self::InvalidStructure(_)
            | Self::MarkdownEpubChapterTooLong => None,
        }
    }
}

impl From<io::Error> for DocumentError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub fn load_document(title: impl Into<String>, text: impl Into<String>) -> Document {
    Document {
        title: title.into(),
        text: text.into(),
    }
}

pub fn load_text_file(path: impl AsRef<Path>) -> io::Result<Document> {
    let path = path.as_ref();
    let text = fs::read_to_string(path)?;
    let title = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("Untitled")
        .to_string();

    Ok(load_document(title, text))
}

pub fn load_file(path: impl AsRef<Path>) -> Result<Document, DocumentError> {
    let path = path.as_ref();
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);

    match extension.as_deref() {
        Some("txt") | Some("md") => load_text_file(path).map_err(DocumentError::Io),
        Some("docx") => load_docx_file(path),
        Some("epub") => load_epub_file(path),
        Some("pdf") => load_pdf_file(path),
        _ => Err(DocumentError::UnsupportedFormat(path.to_path_buf())),
    }
}

pub fn ingest_file(path: impl AsRef<Path>) -> Result<Manuscript, DocumentError> {
    ingest_file_inner(path.as_ref(), None)
}

/// Read the current file but seed structural IDs from the project's saved
/// book identity. The identity is never interpreted as a filesystem path.
pub fn ingest_file_for_book(path: &Path, book_id: &str) -> Result<Manuscript, DocumentError> {
    ingest_file_inner(path, Some(book_id))
}

fn ingest_file_inner(path: &Path, book_id: Option<&str>) -> Result<Manuscript, DocumentError> {
    let result = DocumentIngestor::default().ingest_with_book_id(path, book_id);

    // BookForge deliberately reports hostile/decompression preflight failures as
    // InvalidInput. At this public boundary those inputs are corrupted archives,
    // not merely well-formed EPUBs with invalid book structure. Preserve the
    // document-engine error contract while keeping BookForge's stricter checks.
    #[cfg(feature = "bookforge-epub")]
    if path.extension().and_then(|value| value.to_str()) == Some("epub") {
        return match result {
            Err(DocumentError::InvalidStructure(message))
                if message.contains("EPUB decompression ") =>
            {
                Err(DocumentError::CorruptedFile(message))
            }
            other => other,
        };
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_document_preserves_content() {
        let document = load_document("Story", "Hello world");
        assert_eq!(document.title, "Story");
        assert_eq!(document.text, "Hello world");
    }

    #[test]
    fn chapter_api_is_exposed() {
        let chapters = split_into_chapters("Chapter 1\nOne\nChapter 2\nTwo");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].index, 0);
        assert_eq!(chapters[1].content, "Two");
    }

    #[test]
    fn rejects_unsupported_extensions() {
        let error = load_file("story.rtf").expect_err("RTF is not supported");
        assert!(matches!(error, DocumentError::UnsupportedFormat(_)));
        assert!(error.to_string().contains(".txt, .md, .docx, .epub, .pdf"));
    }
}
