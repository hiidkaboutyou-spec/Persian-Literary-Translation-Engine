//! Validate manual changes against the native source paragraph's EPUB markers.
//! Keep BookForge's grammar at the document boundary.

use bookforge_core::marker::{
    is_marker_token, parse_empty_marker, parse_marker_close, parse_paired_marker_open,
};
use std::borrow::Cow;

/// Whether the edit retains the exact link, note, and formatting anchor tree.
/// Independent sibling markers may move with Persian sentence order. Changing
/// their identity, multiplicity, kind, or parent is a structural edit, not prose.
pub fn preserves_epub_paragraph_markers(source: &str, edited: &str) -> bool {
    match (marker_tree(source), marker_tree(edited)) {
        (Some(source), Some(edited)) => source == edited,
        _ => false,
    }
}

/// Keep the exact labels of source-confirmed simple EPUB note references.
pub fn preserves_epub_note_reference_labels(
    edited: &str,
    references: &[crate::models::EpubNoteReference],
) -> bool {
    if references.is_empty() {
        return true;
    }
    let mut remaining = references
        .iter()
        .map(|r| (r.marker_id.as_str(), r.label.as_str()))
        .collect::<std::collections::BTreeMap<_, _>>();
    for (offset, part) in edited.match_indices('<') {
        debug_assert_eq!(part, "<");
        let tail = &edited[offset + 1..];
        let digit_count = tail
            .as_bytes()
            .iter()
            .skip(1)
            .take_while(|b| b.is_ascii_digit())
            .count();
        let size = 1 + digit_count;
        if digit_count == 0 || !tail.starts_with('m') || tail.as_bytes().get(size) != Some(&b'>') {
            continue;
        }
        let marker = &tail[..size];
        if let Some(label) = remaining.remove(marker) {
            let after = &tail[size + 1..];
            if !after
                .strip_prefix(label)
                .is_some_and(|s| s.starts_with(&format!("</{marker}>")))
            {
                return false;
            }
        }
    }
    remaining.is_empty()
}

/// Locate verified source note labels in visible edited prose. A caller has
/// already checked the complete source marker tree. Old altered labels are
/// skipped rather than linked to an incorrect number.
pub fn visible_epub_note_spans<'a>(
    edited: &str,
    location: &'a crate::models::SourceLocation,
) -> Vec<(&'a crate::models::EpubNoteReference, crate::InlineSpan)> {
    if location.epub_note_references.is_empty() {
        return Vec::new();
    }
    let references = location
        .epub_note_references
        .iter()
        .map(|r| (r.marker_id.as_str(), r))
        .collect::<std::collections::BTreeMap<_, _>>();
    let breaks = location
        .epub_break_marker_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let mut visible = 0;
    let mut scan = 0;
    let mut result = Vec::new();
    for piece in edited.split_inclusive('>') {
        scan += piece.len();
        let Some(start) = piece.rfind('<') else {
            visible += piece.len();
            continue;
        };
        let token = &piece[start..];
        if let Some(open) = parse_paired_marker_open(token) {
            visible += start;
            if let Some(r) = references.get(open.id.as_str()) {
                let tail = &edited[scan..];
                if tail
                    .strip_prefix(&r.label)
                    .is_some_and(|s| s.starts_with(&format!("</{}>", r.marker_id)))
                {
                    result.push((
                        *r,
                        crate::InlineSpan {
                            start: visible,
                            end: visible + r.label.len(),
                        },
                    ));
                }
            }
        } else if let Some(marker) = parse_empty_marker(token) {
            visible += start + usize::from(breaks.contains(marker.id.as_str()));
        } else if parse_marker_close(token).is_some() {
            visible += start;
        } else {
            visible += piece.len();
        }
    }
    result
}

/// A short existing plain link label in the visible saved text. An empty,
/// formatted, unknown, or repeated marker does not acquire a new link.
pub fn visible_epub_flat_marker_span(
    edited: &str,
    location: &crate::models::SourceLocation,
    id: &str,
) -> Option<crate::InlineSpan> {
    let mut visible = 0;
    let mut scan = 0;
    let close = format!("</{id}>");
    let mut result = None;
    for piece in edited.split_inclusive('>') {
        scan += piece.len();
        let Some(start) = piece.rfind('<') else {
            visible += piece.len();
            continue;
        };
        let token = &piece[start..];
        if let Some(open) = parse_paired_marker_open(token) {
            visible += start;
            if open.id == id {
                let tail = &edited[scan..];
                let end = tail.find('<')?;
                let label = &tail[..end];
                if result.is_some()
                    || !tail[end..].starts_with(&close)
                    || label.len() > 160
                    || label.trim().is_empty()
                    || label.trim() != label
                    || label.chars().any(char::is_control)
                {
                    return None;
                }
                result = Some(crate::InlineSpan {
                    start: visible,
                    end: visible + end,
                });
            }
        } else if let Some(marker) = parse_empty_marker(token) {
            visible += start + usize::from(location.epub_break_marker_ids.contains(&marker.id));
        } else if parse_marker_close(token).is_some() {
            visible += start;
        } else {
            visible += piece.len();
        }
    }
    result
}

/// Project a BookForge-marked block as visible prose for plain Book IR runs.
/// This is not EPUB reconstruction: the original marked revisions remain
/// authoritative there. A mismatched anchored tree must not leak markers or
/// silently lose structure in a plausible-looking cross-format publication.
pub fn visible_epub_publication_text<'a>(source: &str, edited: &'a str) -> Option<Cow<'a, str>> {
    let source_tree = marker_tree(source)?;
    if source_tree != marker_tree(edited)? {
        return None;
    }
    if source_tree.is_empty() {
        return Some(Cow::Borrowed(edited));
    }

    let mut visible = String::with_capacity(edited.len());
    for part in edited.split_inclusive('>') {
        if let Some(start) = part.rfind('<') {
            if is_marker_token(&part[start..]) {
                visible.push_str(&part[..start]);
                continue;
            }
        }
        visible.push_str(part);
    }
    Some(Cow::Owned(visible))
}

/// Extract exact visible text and the union of verified strong ranges.
pub fn visible_epub_publication_with_strong<'a>(
    source: &str,
    edited: &'a str,
    strong_ids: &[String],
) -> Option<(Cow<'a, str>, Vec<crate::StrongSpan>)> {
    let (text, ranges) = visible_epub_publication_with_emphasis(source, edited, strong_ids, &[])?;
    Some((text, ranges.strong))
}

#[derive(Default)]
pub struct EpubEmphasisRanges {
    pub strong: Vec<crate::InlineSpan>,
    pub em: Vec<crate::InlineSpan>,
    pub sup: Vec<crate::InlineSpan>,
    pub sub: Vec<crate::InlineSpan>,
}

/// Resolve independently nested strong and em roles at the edited positions.
/// Transport identities and roles belong to the unchanged imported EPUB.
pub fn visible_epub_publication_with_emphasis<'a>(
    source: &str,
    edited: &'a str,
    strong_ids: &[String],
    em_ids: &[String],
) -> Option<(Cow<'a, str>, EpubEmphasisRanges)> {
    visible_epub_publication_with_roles(source, edited, strong_ids, em_ids, &[])
}

/// Also carry source-confirmed XHTML br markers into the visible Book IR,
/// without granting a new EPUB element to unverified input or rendering
/// unrelated empty anchors (notes, images) as line breaks.
pub fn visible_epub_publication_with_roles<'a>(
    source: &str,
    edited: &'a str,
    strong_ids: &[String],
    em_ids: &[String],
    break_ids: &[String],
) -> Option<(Cow<'a, str>, EpubEmphasisRanges)> {
    visible_epub_publication_with_scripts(source, edited, strong_ids, em_ids, break_ids, &[], &[])
}

/// Also carry source-confirmed superscripts and subscripts in the visible prose.
pub fn visible_epub_publication_with_scripts<'a>(
    source: &str,
    edited: &'a str,
    strong_ids: &[String],
    em_ids: &[String],
    break_ids: &[String],
    sup_ids: &[String],
    sub_ids: &[String],
) -> Option<(Cow<'a, str>, EpubEmphasisRanges)> {
    if [strong_ids, em_ids, break_ids, sup_ids, sub_ids]
        .iter()
        .all(|set| set.is_empty())
    {
        return visible_epub_publication_text(source, edited)
            .map(|text| (text, EpubEmphasisRanges::default()));
    }
    if !preserves_epub_paragraph_markers(source, edited) {
        return None;
    }
    let ids = [strong_ids, em_ids, sup_ids, sub_ids].map(|ids| {
        ids.iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>()
    });
    let breaks = break_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let mut visible = String::with_capacity(edited.len());
    let mut spans: [Vec<_>; 4] = std::array::from_fn(|_| Vec::new());
    let mut stack = Vec::new();
    let mut active = [0; 4];
    let mut beginning = [0; 4];
    for part in edited.split_inclusive('>') {
        let Some(start) = part.rfind('<') else {
            visible.push_str(part);
            continue;
        };
        let token = &part[start..];
        if let Some(open) = parse_paired_marker_open(token) {
            visible.push_str(&part[..start]);
            let styles = [
                ids[0].contains(open.id.as_str()),
                ids[1].contains(open.id.as_str()),
                ids[2].contains(open.id.as_str()),
                ids[3].contains(open.id.as_str()),
            ];
            stack.push(styles);
            for (index, marked) in styles.into_iter().enumerate() {
                if marked {
                    if active[index] == 0 {
                        beginning[index] = visible.len();
                    }
                    active[index] += 1;
                }
            }
        } else if parse_marker_close(token).is_some() {
            visible.push_str(&part[..start]);
            for (index, marked) in stack.pop()?.into_iter().enumerate() {
                if marked {
                    active[index] -= 1;
                    if active[index] == 0 && beginning[index] < visible.len() {
                        spans[index].push(crate::InlineSpan {
                            start: beginning[index],
                            end: visible.len(),
                        });
                    }
                }
            }
        } else if let Some(marker) = parse_empty_marker(token) {
            visible.push_str(&part[..start]);
            if breaks.contains(marker.id.as_str()) {
                visible.push('\n');
            }
        } else {
            visible.push_str(part);
        }
    }
    let [strong, em, sup, sub] = spans;
    if crate::book_ir::script_spans_overlap(&sup, &sub) {
        return None;
    }
    Some((
        Cow::Owned(visible),
        EpubEmphasisRanges {
            strong,
            em,
            sup,
            sub,
        },
    ))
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
    fn verified_reference_labels_can_move_but_cannot_be_renumbered() {
        let refs = [crate::models::EpubNoteReference {
            marker_id: "m2".into(),
            target_block_id: "b-1".into(),
            target_resource: None,
            endnote: false,
            return_marker_id: None,
            label: "[۳]".into(),
        }];
        assert!(preserves_epub_note_reference_labels(
            "یک <m1><m2>[۳]</m2></m1> بند",
            &refs
        ));
        assert!(preserves_epub_note_reference_labels(
            "<m1><m2>[۳]</m2></m1> در آغاز",
            &refs
        ));
        for candidate in ["<m2>[۴]</m2>", "<m2>[3]</m2>", "<m2>[۳] </m2>", "فقط [۳]"] {
            assert!(!preserves_epub_note_reference_labels(candidate, &refs));
        }
    }

    #[test]
    fn cross_format_projection_only_removes_matching_transport_tokens() {
        let source = "Read <m1>the <m2>old</m2> note</m1> <r1/>.";
        let edited = "به <m1>یادداشتِ <m2>قدیمی</m2></m1> نگاه می‌کند<r1/>. الف < ب و <code>.";
        assert_eq!(
            visible_epub_publication_text(source, edited).as_deref(),
            Some("به یادداشتِ قدیمی نگاه می‌کند. الف < ب و <code>.")
        );
        assert_eq!(
            visible_epub_publication_text(source, "بازنویسی بدون نشانه‌ها"),
            None
        );
        assert_eq!(
            visible_epub_publication_text(source, "<m1>الف</m1><m2>ب</m2><r1/>"),
            None
        );
        assert_eq!(
            visible_epub_publication_text("plain prose", "الف < ب و <code>."),
            Some(Cow::Borrowed("الف < ب و <code>."))
        );
        assert_eq!(
            visible_epub_publication_text("plain prose", "متن <m2>ساختگی</m2>"),
            None
        );
    }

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

#[cfg(test)]
mod script_tests {
    use super::*;

    #[test]
    fn baseline_roles_follow_their_verified_siblings_and_cannot_overlap() {
        let sup = ["m1".to_string()];
        let sub = ["m2".to_string()];
        let source = "<m1>3</m1> and H<m2>2</m2>O";
        let edited = "H<m2>۲</m2>O و <m1>۳</m1>؛ لفظ <sub>ساده</sub>.";
        let (text, ranges) =
            visible_epub_publication_with_scripts(source, edited, &[], &[], &[], &sup, &sub)
                .unwrap();
        assert_eq!(text, "H۲O و ۳؛ لفظ <sub>ساده</sub>.");
        assert_eq!(&text[ranges.sup[0].start..ranges.sup[0].end], "۳");
        assert_eq!(&text[ranges.sub[0].start..ranges.sub[0].end], "۲");
        let nested = "<m1>3<m2>2</m2></m1>";
        assert!(
            visible_epub_publication_with_scripts(nested, nested, &[], &[], &[], &sup, &sub)
                .is_none()
        );
    }
}
