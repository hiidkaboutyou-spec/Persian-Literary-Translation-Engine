use super::{has_html_extension, open, project_path, write_new_local_html, Result};
use project_engine::application::{ApplicationService, OfflineEditorLanguage, VecEventSink};
use std::path::Path;

pub(super) fn write_html(service: &ApplicationService, args: &[String]) -> Result<()> {
    let (chapter, destination, language) = match args {
        [_, chapter, destination] => (chapter, destination, OfflineEditorLanguage::Persian),
        [_, chapter, destination, flag, locale] if flag == "--ui-language" => {
            let language = match locale.as_str() {
                "en" => OfflineEditorLanguage::English,
                "fa" => OfflineEditorLanguage::Persian,
                _ => return Err("editor interface language must be en or fa".into()),
            };
            (chapter, destination, language)
        }
        _ => return Err(
            "Usage: project editor-html <dir> <1-based chapter> <new .html file> [--ui-language en|fa]"
                .into(),
        ),
    };
    let index = chapter
        .parse::<usize>()
        .ok()
        .and_then(|value| value.checked_sub(1))
        .ok_or("chapter must be a positive number")?;
    let destination = Path::new(destination);
    if !has_html_extension(destination) {
        return Err("offline editor destination must end in .html".into());
    }
    let project = open(service, &project_path(args, true)?)?;
    let html = service
        .render_offline_book_editor_html_with_language(&project, index, language)
        .map_err(|error| error.to_string())?;
    write_new_local_html(destination, &html, "editor")?;
    println!("Local editor file created. Open it in your browser and keep it private.");
    Ok(())
}

pub(super) fn write_workspace(service: &ApplicationService, args: &[String]) -> Result<()> {
    let [_, destination] = args else {
        return Err("Usage: project workspace-html <dir> <new directory>".into());
    };
    let project = open(service, &project_path(args, true)?)?;
    let workspace = service
        .render_offline_book_workspace(&project)
        .map_err(|error| error.to_string())?;
    let path = Path::new(destination);
    let mut directory = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory
        .create(path)
        .map_err(|error| format!("could not create a new browser workspace directory: {error}"))?;
    // The index is the entry point; write it last so a failed chapter write
    // cannot leave an index advertising chapters that were never saved.
    for (filename, html) in workspace.chapters {
        write_new_local_html(&path.join(filename), &html, "workspace chapter")?;
    }
    write_new_local_html(
        &path.join("index.html"),
        &workspace.index_html,
        "workspace index",
    )?;
    println!(
        "Private browser workspace created. Open index.html locally; keep the folder private."
    );
    Ok(())
}

pub(super) fn review(service: &ApplicationService, args: &[String]) -> Result<()> {
    let [_, path] = args else {
        return Err("Usage: project editor-review <dir> <edit.json>".into());
    };
    let project = open(service, &project_path(args, true)?)?;
    let reviewed = service
        .prepare_offline_book_edit_file(&project, Path::new(path))
        .map_err(|error| error.to_string())?;
    println!("Chapter: {}", reviewed.chapter_index() + 1);
    println!(
        "Chapter-title revisions: {}",
        usize::from(reviewed.changes_title())
    );
    println!("Paragraph revisions: {}", reviewed.paragraphs());
    println!("Paragraph layout changes: {}", reviewed.layout_changes());
    println!("Review passed; nothing saved. Apply the local packet explicitly to save.");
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
    let count = if result.saved_title {
        match result.saved_paragraphs {
            0 => "Chapter title".to_owned(),
            1 => "Chapter title and one paragraph".to_owned(),
            count => format!("Chapter title and {count} paragraphs"),
        }
    } else if result.saved_paragraphs == 1 {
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
