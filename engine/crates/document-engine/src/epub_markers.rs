//! Validate manual changes against the native source paragraph's EPUB markers.
//! Keep BookForge's grammar at the document boundary.

use bookforge_core::marker::{parse_empty_marker, parse_marker_close, parse_paired_marker_open};

/// Whether the edit retains the exact link, note, and formatting anchor tree.
/// Independent sibling markers may move with Persian sentence order. Changing
/// their identity, multiplicity, kind, or parent is a structural edit, not prose.
pub fn preserves_epub_paragraph_markers(source: &str, edited: &str) -> bool {
    match (marker_tree(source), marker_tree(edited)) {
        (Some(source), Some(edited)) => source == edited,
        _ => false,
    }
}

fn marker_tree(text: &str) -> Option<Vec<(Option<&str>, &str)>> {
    let mut markers = Vec::new();
    let mut stack = Vec::new();
    // Bound the grammar helpers to one angle-delimited candidate at a time.
    // They never rescan the whole rest of the paragraph for every literal '<'.
    for part in text.split_inclusive('>') {
        let Some(start) = part.rfind('<') else {
            continue;
        };
        let token = &part[start..];
        if let Some(marker) = parse_paired_marker_open(token) {
            markers.push((stack.last().map(|(open, _)| *open), token));
            stack.push((token, marker.tag_name));
        } else if parse_empty_marker(token).is_some() {
            markers.push((stack.last().map(|(open, _)| *open), token));
        } else if let Some(close) = parse_marker_close(token) {
            let (_, expected) = stack.pop()?;
            if close.tag_name != expected {
                return None;
            }
        }
    }
    if !stack.is_empty() {
        return None;
    }
    markers.sort_unstable();
    Some(markers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_legacy_and_short_markers_allow_prose_and_sibling_order_changes() {
        let source = "<m id=\"em\">A<keep id=\"name\">B</keep></m> C<r1/>";
        assert!(preserves_epub_paragraph_markers(
            source,
            "<r1/> پ. <m id=\"em\">الف<keep id=\"name\">ب</keep></m>"
        ));
        assert!(!preserves_epub_paragraph_markers(
            source,
            "<r1/> پ. <m id=\"em\">الف</m><keep id=\"name\">ب</keep>"
        ));
        assert!(!preserves_epub_paragraph_markers(
            "<m1>B</m1>",
            "<m1>C</m1><m1>D</m1>"
        ));
        assert!(preserves_epub_paragraph_markers("A < B", "الف < ب"));
    }
}
