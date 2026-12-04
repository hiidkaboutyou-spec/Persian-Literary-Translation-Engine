use super::{open, project_path, Result};
use project_engine::application::{ApplicationService, VecEventSink};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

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
    let html = service
        .render_offline_book_editor_html(&project, index)
        .map_err(|error| error.to_string())?;
    write_new(destination, &html)?;
    println!("Local editor file created. Open it in your browser and keep it private.");
    Ok(())
}

pub(super) fn apply(service: &ApplicationService, args: &[String]) -> Result<()> {
    let [_, path] = args else {
        return Err("Usage: project editor-apply <dir> <edit.json>".into());
    };
    let project = open(service, &project_path(args, true)?)?;
    let mut sink = VecEventSink::default();
    let result = service
        .apply_offline_book_edit_file(&project, Path::new(path), &mut sink)
        .map_err(|error| error.to_string())?;
    let count = if result.saved_paragraphs == 1 {
        "One paragraph".to_owned()
    } else {
        format!("{} paragraphs", result.saved_paragraphs)
    };
    println!("{count} saved. Regenerate preview or exports to see the revision.");
    if !result.plain_text_refreshed {
        eprintln!("Chapter saved, but its derived plain-text copy could not refresh. Reopen the chapter; do not reapply the packet.");
    }
    Ok(())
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
