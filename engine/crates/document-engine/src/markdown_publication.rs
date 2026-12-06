//! Prove the existing Markdown importer did not flatten structure before
//! allowing authored EPUB. This is intentionally not a Markdown renderer.
use crate::parser::looks_like_chapter_heading;
use crate::{DocumentError, Manuscript};

/// Admit only explicit, sidecar-free prose whose source blocks match the
/// already imported manuscript. Never interpret unsupported Markdown as text.
pub fn verify_markdown_prose_for_epub(
    bytes: &[u8],
    manuscript: &Manuscript,
) -> Result<(), DocumentError> {
    let source = std::str::from_utf8(bytes)
        .map_err(|_| invalid(1, "expected UTF-8 prose with a title header"))?;
    let mut lines = source.split('\n').enumerate();
    if lines.next() != Some((0, "---")) {
        return Err(invalid(1, "start with a title header delimited by ---"));
    }
    let (_, title) = lines
        .next()
        .and_then(|(i, line)| line.strip_prefix("title: ").map(|value| (i, value)))
        .filter(|(_, title)| metadata_value(title))
        .ok_or_else(|| invalid(2, "use one title: line with a plain book title"))?;
    let (mut line_no, mut delimiter) = lines
        .next()
        .ok_or_else(|| invalid(3, "close the title header with ---"))?;
    let mut author = None;
    if let Some(value) = delimiter.strip_prefix("author: ") {
        if !metadata_value(value) {
            return Err(invalid(line_no + 1, "use an unquoted plain author name"));
        }
        author = Some(value);
        (line_no, delimiter) = lines
            .next()
            .ok_or_else(|| invalid(line_no + 2, "close the title header with ---"))?;
    }
    if delimiter != "---" {
        return Err(invalid(
            line_no + 1,
            "only title and optional author are supported in the prose header",
        ));
    }
    if manuscript.book.title != title || manuscript.book.author.as_deref() != author {
        return Err(invalid(
            2,
            "the title header differs from the imported book",
        ));
    }

    let mut chapters = manuscript.chapters.iter();
    let mut has_chapter = false;
    let mut chapter_scenes = None;
    let mut paragraphs = None;
    let mut last_prose = false;
    let mut separated = false;
    let mut last = line_no + 1;
    for (i, line) in lines {
        last = i + 1;
        if line.is_empty() {
            separated = true;
            continue;
        }
        if !separated {
            return Err(invalid(
                last,
                "separate headings, paragraphs and scenes with a blank line",
            ));
        }
        separated = false;
        if let Some(title) = line.strip_prefix("# ") {
            if !plain(title) {
                return Err(invalid(last, "use a plain unclosed # chapter heading"));
            }
            if has_chapter && (!last_prose || !exhausted(&mut paragraphs, &mut chapter_scenes)) {
                return Err(invalid(
                    last,
                    "the preceding chapter does not match the imported prose",
                ));
            }
            let actual = chapters
                .next()
                .filter(|actual| actual.title == title)
                .ok_or_else(|| invalid(last, "the heading differs from the imported chapter"))?;
            has_chapter = true;
            let mut scenes = actual.scenes.iter();
            paragraphs = scenes.next().map(|scene| scene.paragraphs.iter());
            chapter_scenes = Some(scenes);
            last_prose = false;
        } else if line == "***" {
            if !last_prose || paragraphs.as_mut().and_then(Iterator::next).is_some() {
                return Err(invalid(
                    last,
                    "a scene break must separate two complete prose passages",
                ));
            }
            paragraphs = chapter_scenes
                .as_mut()
                .and_then(Iterator::next)
                .map(|scene| scene.paragraphs.iter());
            if paragraphs.is_none() {
                return Err(invalid(
                    last,
                    "the scene break has no corresponding imported scene",
                ));
            }
            last_prose = false;
        } else {
            if !plain(line) || looks_like_chapter_heading(line) {
                return Err(invalid(
                    last,
                    "only standalone plain paragraphs, # chapter headings and *** scene breaks are supported; links, images and other markup are not flattened",
                ));
            }
            if !paragraphs
                .as_mut()
                .and_then(Iterator::next)
                .is_some_and(|p| p.original_text == line)
            {
                return Err(invalid(
                    last,
                    "the paragraph differs from the imported prose",
                ));
            }
            last_prose = true;
        }
    }
    if !has_chapter
        || !last_prose
        || !exhausted(&mut paragraphs, &mut chapter_scenes)
        || chapters.next().is_some()
    {
        return Err(invalid(
            last,
            "expected complete imported chapters and a final prose paragraph",
        ));
    }
    Ok(())
}

fn exhausted<P: Iterator, S: Iterator>(paragraphs: &mut Option<P>, scenes: &mut Option<S>) -> bool {
    paragraphs.as_mut().and_then(Iterator::next).is_none()
        && scenes.as_mut().and_then(Iterator::next).is_none()
}

fn metadata_value(text: &str) -> bool {
    plain(text)
        && !text.starts_with(['"', '\'', '!'])
        && !text.ends_with(['"', '\''])
        && !text.contains(": ")
}

fn plain(text: &str) -> bool {
    let after_digits = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let ordered_item = after_digits.len() != text.len()
        && after_digits
            .strip_prefix(['.', ')'])
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    !text.is_empty()
        && text.len() <= 16_384
        && text == text.trim()
        && !text.starts_with(['-', '+', ':'])
        && !ordered_item
        && !text.chars().any(|c| {
            c.is_control()
                || c == '\u{feff}'
                || matches!(
                    c,
                    '[' | ']'
                        | '<'
                        | '>'
                        | '*'
                        | '_'
                        | '`'
                        | '\\'
                        | '|'
                        | '~'
                        | '#'
                        | '{'
                        | '}'
                        | '='
                        | '&'
                        | '$'
                )
        })
}

fn invalid(line: usize, reason: &str) -> DocumentError {
    DocumentError::InvalidStructure(format!("Markdown prose line {line}: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const HEADER: &str = "---\ntitle: The Lantern\nauthor: A. Writer\n---";
    const PROSE: &str =
        "\n\n# First chapter\n\nThe wind returned.\n\n***\n\n\"The lamp stayed lit.\"\n";

    fn read(value: &str) -> Manuscript {
        let mut file = tempfile::Builder::new().suffix(".md").tempfile().unwrap();
        file.write_all(value.as_bytes()).unwrap();
        crate::ingest_file(file.path()).unwrap()
    }

    #[test]
    fn exact_markdown_requires_proven_chapters_and_scenes() {
        let content = format!("{HEADER}{PROSE}");
        let mut manuscript = read(&content);
        assert!(verify_markdown_prose_for_epub(content.as_bytes(), &manuscript).is_ok());
        manuscript.chapters[0].scenes[1].paragraphs[0]
            .original_text
            .push('!');
        assert!(verify_markdown_prose_for_epub(content.as_bytes(), &manuscript).is_err());
    }

    #[test]
    fn refuses_unsupported_or_ambiguous_markdown_without_echoing_source() {
        let valid = format!("{HEADER}{PROSE}");
        let loaded = read(&valid);
        let bad = [
            "# Book\n\n# First chapter\n\nThe wind returned.".to_owned(),
            valid.replace("\n", "\r\n"),
            valid.replace("The wind returned.\n\n", "The wind returned.\n"),
            valid.replace("author: A. Writer", "author: A. Writer\nlayout: anything"),
            valid.replace("The wind returned.", "SecretName &amp; text"),
            valid.replace("The wind returned.", "> SecretName"),
            valid.replace("The wind returned.", "2. SecretName"),
            valid.replace(
                "The wind returned.",
                "SecretName [link](https://example.com)",
            ),
            valid.replace("The wind returned.", "![SecretName](local-image.png)"),
            valid.replace("The wind returned.", "SecretName *formatted*"),
            valid.replace("The wind returned.", "    indented code"),
            valid.replace("The wind returned.", "SecretName\n==="),
            valid.replace("# First chapter", "# First chapter #"),
            valid.replace("# First chapter", "## First chapter"),
            format!("{valid}\n***\n"),
            format!("{valid}\n# Empty chapter\n"),
        ];
        for input in bad {
            let error = verify_markdown_prose_for_epub(input.as_bytes(), &loaded)
                .unwrap_err()
                .to_string();
            assert!(error.contains("Markdown prose line") && !error.contains("SecretName"));
        }
    }
}
