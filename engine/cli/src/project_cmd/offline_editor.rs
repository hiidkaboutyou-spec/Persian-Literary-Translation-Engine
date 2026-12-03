use super::{open, project_path, Result};
use project_engine::application::{
    ApplicationService, BookEditorChapter, OfflineBookEdit, OfflineBookEditBundle, VecEventSink,
};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

const TEMPLATE: &str = include_str!("offline_editor/editor.html");
const SCRIPT: &str = include_str!("offline_editor/editor.js");
const STYLE: &str = include_str!("offline_editor/editor.css");
// CSP hashes over the two checked-in assets with LF newlines.
const SCRIPT_SHA: &str = "sha256-sWC9mSJk1ZprHVfv1iDfAA8um5v2M4ZKTQKgR37wzYs=";
const STYLE_SHA: &str = "sha256-+h/YoMPLl1B17ZDNxtysJCpm8BeU9cV7I2VzZkGxZ4g=";
const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;
const MAX_EDIT_BYTES: u64 = 2 * 1024 * 1024;

pub(super) fn write_html(service: &ApplicationService, args: &[String]) -> Result<()> {
    let [_, chapter, destination] = args else {
        return Err("Usage: project editor-html <dir> <1-based chapter> <new .html file>".into());
    };
    let index = chapter
        .parse::<usize>()
        .ok()
        .and_then(|value| value.checked_sub(1))
        .ok_or("chapter must be a positive number")?;
    let destination = Path::new(destination);
    if !destination
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
    {
        return Err("offline editor destination must end in .html".into());
    }
    let project = open(service, &project_path(args, true)?)?;
    let snapshot = service
        .offline_book_editor_chapter(&project, index)
        .map_err(|error| error.to_string())?;
    write_new(destination, &render(&snapshot)?)?;
    println!("Local editor file created. Open it in your browser and keep it private.");
    Ok(())
}

pub(super) fn apply(service: &ApplicationService, args: &[String]) -> Result<()> {
    let [_, path] = args else {
        return Err("Usage: project editor-apply <dir> <edit.json>".into());
    };
    let bytes = read_bounded_edit(Path::new(path))?;
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Packet {
        Paragraph(OfflineBookEdit),
        Chapter(OfflineBookEditBundle),
    }
    let edit: Packet = serde_json::from_slice(&bytes)
        .map_err(|_| "invalid offline edit JSON; regenerate it in the local editor".to_owned())?;
    let project = open(service, &project_path(args, true)?)?;
    let mut sink = VecEventSink::default();
    match edit {
        Packet::Paragraph(edit) => {
            service
                .apply_offline_book_edit(&project, &edit, &mut sink)
                .map_err(|error| error.to_string())?;
            println!("One paragraph saved. Regenerate preview or exports to see the revision.");
        }
        Packet::Chapter(bundle) => {
            let edits = service
                .apply_offline_book_edit_bundle(&project, &bundle, &mut sink)
                .map_err(|error| error.to_string())?;
            println!(
                "{} paragraphs saved. Regenerate preview or exports to see the revisions.",
                edits.revisions.len()
            );
            if !edits.plain_text_refreshed {
                eprintln!("Chapter saved, but its derived plain-text copy could not refresh. Reopen the chapter; do not reapply the packet.");
            }
        }
    }
    Ok(())
}

fn render(snapshot: &BookEditorChapter) -> Result<String> {
    let data = serde_json::to_string(snapshot).map_err(|_| "could not encode editor chapter")?;
    if data.len() > MAX_SNAPSHOT_BYTES {
        return Err("chapter data is too large for the offline browser editor".into());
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

fn write_new(path: &Path, html: &str) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("could not create editor file without overwriting: {error}"))?;
    if let Err(error) = file
        .write_all(html.as_bytes())
        .and_then(|()| file.sync_all())
    {
        // Do not unlink by name: a concurrent local rename could put a different
        // file at that path. The message warns this new file may be incomplete.
        return Err(format!("editor file may be incomplete: {error}"));
    }
    Ok(())
}

fn read_bounded_edit(path: &Path) -> Result<Vec<u8>> {
    let metadata = path
        .metadata()
        .map_err(|error| format!("cannot read edit: {error}"))?;
    if !metadata.is_file() || metadata.len() > MAX_EDIT_BYTES {
        return Err("edit must be a regular file of at most 2 MiB".into());
    }
    let file = File::open(path).map_err(|error| format!("cannot open edit: {error}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_EDIT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read edit: {error}"))?;
    if bytes.len() as u64 > MAX_EDIT_BYTES {
        return Err("edit must be at most 2 MiB".into());
    }
    Ok(bytes)
}
