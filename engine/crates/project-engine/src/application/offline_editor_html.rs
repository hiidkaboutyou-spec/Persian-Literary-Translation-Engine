//! A private standalone chapter editor shared by native and CLI entry points.
use super::book_editor::OfflineLayoutEditBundle;
use super::{ApplicationError, BookEditorChapter, OfflineBookEdit, OfflineBookEditBundle};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const TEMPLATE: &str = include_str!("offline_editor_html/editor.html");
const SCRIPT: &str = include_str!("offline_editor_html/editor.js");
const STYLE: &str = include_str!("offline_editor_html/editor.css");
// CSP hashes over the two checked-in assets with LF newlines.
const SCRIPT_SHA: &str = "sha256-S1SkL1a+lnFPSZlqRa7jsAs0S/JPhL6wsbV3wwrD7RA=";
const STYLE_SHA: &str = "sha256-3r05JphSkwzbmOcWPh2osG7qjxLd5jRpRrzG4sOLc48=";
const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
const MAX_EDIT_BYTES: u64 = 2 * 1024 * 1024;

pub(super) fn render(snapshot: &BookEditorChapter) -> Result<String, ApplicationError> {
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
    Ok(TEMPLATE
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
}

#[derive(Debug, serde::Serialize)]
pub struct OfflineEditorImport {
    pub chapter_index: usize,
    pub saved_paragraphs: usize,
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
