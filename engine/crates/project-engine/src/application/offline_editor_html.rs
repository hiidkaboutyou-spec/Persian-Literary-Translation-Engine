//! A private standalone chapter editor shared by native and CLI entry points.
use super::book_editor::{
    BookEditDraft, OfflineLayoutEditBundle, OfflineTitleEdit, OfflineTitleEditBundle,
};
use super::{ApplicationError, BookEditorChapter, OfflineBookEdit, OfflineBookEditBundle};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const PERSIAN_TEMPLATE: &str = include_str!("offline_editor_html/editor.html");
const ENGLISH_TEMPLATE: &str = include_str!("offline_editor_html/editor.en.html");
const SCRIPT: &str = include_str!("offline_editor_html/editor.js");
const STYLE: &str = include_str!("offline_editor_html/editor.css");
// CSP hashes over the two checked-in assets with LF newlines.
const SCRIPT_SHA: &str = "sha256-ndVULw4cX26kAQYrTz/+nNdTy/0VZyKotB8ZqaI6LYQ=";
const STYLE_SHA: &str = "sha256-Ss2DtqDVJqh+LGXkwlbS4JBdSX5wB113MVQXNnB5oJc=";
const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
const MAX_EDIT_BYTES: u64 = 2 * 1024 * 1024;

/// Language of the controls, independent of the manuscript's direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OfflineEditorLanguage {
    Persian,
    English,
}

pub(super) fn render(
    snapshot: &BookEditorChapter,
    language: OfflineEditorLanguage,
) -> Result<String, ApplicationError> {
    let data = serde_json::to_string(snapshot)
        .map_err(|_| ApplicationError::Internal("could not encode editor chapter".into()))?;
    if data.len() > MAX_SNAPSHOT_BYTES {
        return Err(ApplicationError::OfflineEditorFile(
            "chapter data is too large for the offline browser editor".into(),
        ));
    }
    // A JSON data block is still raw text to the HTML tokenizer. No manuscript
    // character can begin a tag here, and JavaScript uses only DOM text sinks.
    let data = data
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    let template = match language {
        OfflineEditorLanguage::Persian => PERSIAN_TEMPLATE,
        OfflineEditorLanguage::English => ENGLISH_TEMPLATE,
    };
    Ok(template
        .replacen("__SCRIPT_SHA__", SCRIPT_SHA, 1)
        .replacen("__STYLE_SHA__", STYLE_SHA, 1)
        .replacen("__STYLE__", STYLE, 1)
        .replacen("__SCRIPT__", SCRIPT, 1)
        .replacen("__SNAPSHOT__", &data, 1))
}

#[derive(Debug, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum EditPacket {
    Paragraph(OfflineBookEdit),
    Chapter(OfflineBookEditBundle),
    Layout(OfflineLayoutEditBundle),
    Title(OfflineTitleEditBundle),
}

impl EditPacket {
    pub(super) fn target(&self) -> (&str, usize) {
        match self {
            Self::Paragraph(edit) => (&edit.project_id, edit.chapter_index),
            Self::Chapter(bundle) => (&bundle.project_id, bundle.chapter_index),
            Self::Layout(bundle) => (&bundle.project_id, bundle.chapter_index),
            Self::Title(bundle) => (&bundle.project_id, bundle.chapter_index),
        }
    }

    pub(super) fn title(&self) -> Option<&OfflineTitleEdit> {
        match self {
            Self::Title(bundle) => Some(&bundle.title),
            _ => None,
        }
    }

    pub(super) fn validated_edits(&self) -> Result<Vec<BookEditDraft<'_>>, ApplicationError> {
        match self {
            Self::Paragraph(edit) => {
                edit.validate()?;
                Ok(vec![BookEditDraft {
                    paragraph_id: &edit.paragraph_id,
                    basis: &edit.basis,
                    new_text: &edit.new_text,
                    publication_split: None,
                }])
            }
            Self::Chapter(bundle) => bundle.validated_edits(),
            Self::Layout(bundle) => bundle.validated_edits(),
            Self::Title(bundle) => bundle.validated_edits(),
        }
    }
}

/// A selected packet verified against the project before preview. The exact
/// draft stays in process memory; only the numeric summary leaves this type.
pub struct PreparedOfflineEditorImport {
    pub(super) packet: EditPacket,
    pub(super) paragraphs: usize,
    pub(super) layout_changes: usize,
}

impl PreparedOfflineEditorImport {
    /// Zero-based index in the saved project.
    pub fn chapter_index(&self) -> usize {
        self.packet.target().1
    }

    pub fn paragraphs(&self) -> usize {
        self.paragraphs
    }

    pub fn changes_title(&self) -> bool {
        self.packet.title().is_some()
    }

    pub fn layout_changes(&self) -> usize {
        self.layout_changes
    }
}

#[derive(Debug, serde::Serialize)]
pub struct OfflineEditorImport {
    pub chapter_index: usize,
    pub saved_paragraphs: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub saved_title: bool,
    pub plain_text_refreshed: bool,
}

pub(super) fn read_edit_packet(path: &Path) -> Result<EditPacket, ApplicationError> {
    let bad_file = || {
        ApplicationError::OfflineEditorFile(
            "choose a readable local edit file of at most 2 MiB".into(),
        )
    };
    let acceptable =
        |metadata: std::fs::Metadata| metadata.is_file() && metadata.len() <= MAX_EDIT_BYTES;
    if !path.metadata().is_ok_and(acceptable) {
        return Err(bad_file());
    }
    let file = File::open(path).map_err(|_| bad_file())?;
    if !file.metadata().is_ok_and(acceptable) {
        return Err(bad_file());
    }
    let mut bytes = Vec::new();
    file.take(MAX_EDIT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| bad_file())?;
    if bytes.len() as u64 > MAX_EDIT_BYTES {
        return Err(bad_file());
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        ApplicationError::OfflineEditorFile(
            "invalid offline edit JSON; regenerate it in the local editor".into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_nonfiles_oversized_and_invalid_drafts_without_disclosing_paths() {
        let directory = tempfile::tempdir().unwrap();
        let packet = directory.path().join("not-for-logs.json");
        assert!(read_edit_packet(directory.path()).is_err());
        let file = File::create(&packet).unwrap();
        file.set_len(MAX_EDIT_BYTES + 1).unwrap();
        let error = read_edit_packet(&packet).unwrap_err();
        assert_eq!(error.code(), "offline_editor_file");
        assert!(!error.to_string().contains("not-for-logs"));
        fs::write(&packet, br#"{"text":"do not echo the packet"}"#).unwrap();
        assert!(!read_edit_packet(&packet)
            .unwrap_err()
            .to_string()
            .contains("do not echo"));
    }
}
