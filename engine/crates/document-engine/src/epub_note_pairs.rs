//! Cross-check candidate EPUB note links against the pinned EPUB IR.
//! Unsupported XHTML remains importable without acquiring inferred note roles.
use bookforge_core::ir::{Block, BlockKind};
use quick_xml::{events::Event, name::ResolveResult, NsReader};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_NOTE_RESOURCE: u64 = 512 * 1024;
const XHTML: &[u8] = b"http://www.w3.org/1999/xhtml";
const EPUB: &[u8] = b"http://www.idpf.org/2007/ops";

struct Node {
    name: String,
    start: bool,
    note: bool,
    endnotes_group: bool,
    ordered_start: Option<u32>,
    list_item_override: bool,
    noteref: bool,
    backlink: bool,
    hidden: bool,
    authored_prose_title: bool,
    id: Option<String>,
    href: Option<String>,
    label: Option<String>,
    parent: usize,
    children: Vec<usize>,
}

/// (source marker, exact source body block). Stable IDs come only from the IR.
pub(crate) type NotePairs = BTreeMap<String, Vec<crate::models::EpubNoteReference>>;

pub(crate) fn find_pairs(xhtml: &str, member: &str, blocks: &[&Block]) -> Option<NotePairs> {
    let nodes = xml_nodes(xhtml)?;
    // The pinned reader may re-segment packed notes at empty named anchors.
    // Avoid correlating raw DOM positions after such a potential transform.
    if nodes
        .iter()
        .any(|n| n.name == "a" && n.id.is_some() && n.href.is_none())
    {
        return None;
    }
    let mut ids = BTreeMap::new();
    let mut duplicate_ids = BTreeSet::new();
    let mut incoming = BTreeMap::<&str, Vec<usize>>::new();
    let basename = member.rsplit('/').next()?;
    for (ix, node) in nodes.iter().enumerate() {
        if let Some(id) = node.id.as_deref() {
            if ids.insert(id, ix).is_some() {
                duplicate_ids.insert(id);
            }
        }
        if let Some(href) = node.href.as_deref() {
            let Some((address, fragment)) = href.split_once('#') else {
                continue;
            };
            if (address.is_empty() || address == basename) && simple_id(fragment) {
                incoming.entry(fragment).or_default().push(ix);
            }
        }
    }

    let mut verified_notes = BTreeMap::new();
    for block in blocks.iter().filter(|b| b.kind == BlockKind::Footnote) {
        let Some(ix) = from_dom_path(&nodes, &block.dom_path.0) else {
            continue;
        };
        let node = &nodes[ix];
        if let Some(id) = node.id.as_deref() {
            if node.note
                && simple_id(id)
                && !duplicate_ids.contains(id)
                && ids.get(id) == Some(&ix)
                && marks_match(&nodes, ix, block).is_some()
            {
                verified_notes.insert(id, block.id.0.as_str());
            }
        }
    }
    let mut pairs = NotePairs::new();
    for block in blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Paragraph | BlockKind::Heading(_)))
    {
        if !block.inline_marks.iter().any(|m| m.kind == "a") {
            continue;
        }
        let Some(ix) = from_dom_path(&nodes, &block.dom_path.0) else {
            continue;
        };
        if !matches!(
            nodes[ix].name.as_str(),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ) {
            continue;
        }
        let Some(mark_nodes) = marks_match(&nodes, ix, block) else {
            continue;
        };
        for (marker, j) in block.inline_marks.iter().zip(mark_nodes) {
            let node = &nodes[j];
            if !node.noteref || !node.start || !node.children.is_empty() {
                continue;
            }
            let Some((address, fragment)) = node.href.as_deref().and_then(|v| v.split_once('#'))
            else {
                continue;
            };
            if !address.is_empty() && address != basename {
                continue;
            }
            if incoming
                .get(fragment)
                .is_none_or(|values| values.as_slice() != [j])
            {
                continue;
            }
            let Some(label) = node.label.as_deref().filter(|v| valid_label(v)) else {
                continue;
            };
            let Some(exact_ir_label) = ir_marker_label(block, &marker.id) else {
                continue;
            };
            if exact_ir_label != label {
                continue;
            }
            if let Some(target) = verified_notes.get(fragment) {
                pairs.entry(block.id.0.clone()).or_default().push(
                    crate::models::EpubNoteReference {
                        marker_id: marker.id.clone(),
                        target_block_id: target.to_string(),
                        target_resource: None,
                        endnote: false,
                        return_marker_id: None,
                        label: label.to_owned(),
                    },
                );
            }
        }
    }
    Some(pairs)
}

/// A real spine member, analyzed only inside a fully bounded cross-resource
/// scan. Anchors are never interpreted as URLs outside this EPUB.
pub(crate) struct NoteDocument<'a> {
    pub member: &'a str,
    pub xhtml: &'a str,
    pub blocks: &'a [&'a Block],
}

pub(crate) const MAX_CROSS_NOTE_MEMBERS: usize = 64;
pub(crate) const MAX_CROSS_NOTE_BYTES: u64 = 8 * 1024 * 1024;

fn safe_path_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn safe_member(member: &str) -> bool {
    member.len() <= 512 && member.split('/').all(safe_path_component)
}

fn note_target(from: &str, href: &str) -> Option<(String, String)> {
    if !safe_member(from) || href.len() > 610 {
        return None;
    }
    let (to, fragment) = href.split_once('#')?;
    if !simple_id(fragment) {
        return None;
    }
    if to.is_empty() {
        return Some((from.to_owned(), fragment.to_owned()));
    }
    let mut parts = from.split('/').collect::<Vec<_>>();
    parts.pop();
    for piece in to.split('/') {
        match piece {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            s if safe_path_component(s) => parts.push(s),
            _ => return None,
        }
    }
    let normalized = parts.join("/");
    safe_member(&normalized).then(|| (normalized, fragment.to_owned()))
}

struct NoteIndex<'a> {
    document: &'a NoteDocument<'a>,
    nodes: Vec<Node>,
    ids: BTreeMap<String, Option<usize>>,
}

impl<'a> NoteIndex<'a> {
    fn build(document: &'a NoteDocument<'a>) -> Option<Self> {
        let nodes = xml_nodes(document.xhtml)?;
        // As with the same-member path, don't correlate DOM addresses after
        // a potential named-anchor re-segmentation by the pinned EPUB reader.
        if nodes
            .iter()
            .any(|n| n.name == "a" && n.id.is_some() && n.href.is_none())
        {
            return None;
        }
        let mut ids = BTreeMap::<String, Option<usize>>::new();
        for (ix, node) in nodes.iter().enumerate() {
            if let Some(id) = node.id.as_deref().filter(|v| simple_id(v)) {
                ids.entry(id.to_owned())
                    .and_modify(|previous| *previous = None)
                    .or_insert(Some(ix));
            }
        }
        Some(Self {
            document,
            nodes,
            ids,
        })
    }

    fn unique_id<'b>(&self, node: &'b Node, ix: usize) -> Option<&'b str> {
        let id = node.id.as_deref()?;
        (self.ids.get(id) == Some(&Some(ix))).then_some(id)
    }
}

/// Number only ordinary ordered-list items under dual-typed EPUB endnotes.
fn ordered_endnote_labels(nodes: &[Node]) -> BTreeMap<usize, u32> {
    let mut labels = BTreeMap::new();
    for list in nodes {
        let Some(start) = list.ordered_start else {
            continue;
        };
        let group = &nodes[list.parent];
        if !group.endnotes_group
            || list.hidden
            || list.children.len() > 512
            || group
                .children
                .iter()
                .filter(|&&ix| nodes[ix].name == "ol")
                .take(2)
                .count()
                != 1
            || list.children.iter().any(|&ix| {
                let item = &nodes[ix];
                item.name != "li" || item.hidden || !item.start || item.list_item_override
            })
        {
            continue;
        }
        let count = u32::try_from(list.children.len()).unwrap_or_default();
        if count == 0 || start + count - 1 > 9_999 {
            continue;
        }
        labels.extend(list.children.iter().copied().zip(start..));
    }
    labels
}

/// Pair one explicit numeric noteref with a typed note in another document,
/// only when a verified backlink returns to the exact source anchor. Endnotes
/// in a conventional ordered list must also agree with their source ordinal.
/// Same-document footnotes keep their independent bounded path.
pub(crate) fn find_cross_pairs(documents: &[NoteDocument<'_>]) -> Option<NotePairs> {
    if documents.len() < 2 || documents.len() > MAX_CROSS_NOTE_MEMBERS {
        return None;
    }
    let mut indexed = BTreeMap::new();
    let mut unique_members = BTreeSet::new();
    let mut incoming = BTreeMap::<(String, String), u32>::new();
    let mut total_nodes = 0_usize;
    for document in documents {
        if !safe_member(document.member)
            || !unique_members.insert(document.member.to_ascii_lowercase())
        {
            return None;
        }
        let doc = NoteIndex::build(document)?;
        total_nodes = total_nodes.checked_add(doc.nodes.len())?;
        if total_nodes > 65_536 {
            return None;
        }
        for node in &doc.nodes {
            if let Some(target) = node
                .href
                .as_deref()
                .and_then(|href| note_target(document.member, href))
            {
                *incoming.entry(target).or_default() += 1;
                if incoming.len() > 8192 {
                    return None;
                }
            }
        }
        indexed.insert(document.member, doc);
    }

    let mut targets = BTreeMap::new();
    for doc in indexed.values() {
        let endnote_labels = ordered_endnote_labels(&doc.nodes);
        for block in doc
            .document
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Footnote | BlockKind::ListItem))
        {
            let Some(ix) = from_dom_path(&doc.nodes, &block.dom_path.0) else {
                continue;
            };
            let node = &doc.nodes[ix];
            let endnote_label = match block.kind {
                BlockKind::Footnote if node.note => None,
                BlockKind::ListItem => {
                    let Some(&label) = endnote_labels.get(&ix) else {
                        continue;
                    };
                    Some(label.to_string())
                }
                _ => continue,
            };
            let Some(id) = doc.unique_id(node, ix).filter(|_| !node.hidden) else {
                continue;
            };
            let Some(mark_nodes) = marks_match(&doc.nodes, ix, block) else {
                continue;
            };
            // Only a single flat text note is supported at this stage.
            if endnote_label.is_some()
                && mark_nodes.iter().any(|&j| {
                    !matches!(
                        doc.nodes[j].name.as_str(),
                        "a" | "em" | "strong" | "i" | "b" | "sup" | "sub" | "span" | "br"
                    )
                })
            {
                continue;
            }
            let mut backlinks = mark_nodes
                .into_iter()
                .zip(&block.inline_marks)
                .map(|(j, mark)| (&doc.nodes[j], mark))
                .filter(|(n, _)| n.backlink && !n.noteref && !n.hidden);
            let Some((backlink, mark)) = backlinks.next() else {
                continue;
            };
            if backlinks.next().is_some() {
                continue;
            }
            let Some(destination) = backlink
                .href
                .as_deref()
                .and_then(|href| note_target(doc.document.member, href))
            else {
                continue;
            };
            let return_id =
                (backlink.start && backlink.children.is_empty()).then(|| mark.id.clone());
            if targets
                .insert(
                    (doc.document.member.to_owned(), id.to_owned()),
                    (block.id.0.as_str(), destination, endnote_label, return_id),
                )
                .is_some()
            {
                return None;
            }
        }
    }
    let mut pairs = NotePairs::new();
    let mut bound_nodes = BTreeSet::new();
    for doc in indexed.values() {
        for block in doc
            .document
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Paragraph | BlockKind::Heading(_)))
        {
            if !block.inline_marks.iter().any(|m| m.kind == "a") {
                continue;
            }
            let Some(ix) = from_dom_path(&doc.nodes, &block.dom_path.0) else {
                continue;
            };
            if !matches!(
                doc.nodes[ix].name.as_str(),
                "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            ) {
                continue;
            }
            let Some(mark_nodes) = marks_match(&doc.nodes, ix, block) else {
                continue;
            };
            for (marker, j) in block.inline_marks.iter().zip(mark_nodes) {
                let node = &doc.nodes[j];
                if !node.noteref
                    || node.backlink
                    || !node.start
                    || !node.children.is_empty()
                    || node.hidden
                {
                    continue;
                }
                let Some(id) = doc.unique_id(node, j) else {
                    continue;
                };
                let Some(target) = node
                    .href
                    .as_deref()
                    .and_then(|href| note_target(doc.document.member, href))
                    .filter(|(member, _)| member != doc.document.member)
                else {
                    continue;
                };
                let Some((body, reciprocal, endnote_label, return_id)) = targets.get(&target)
                else {
                    continue;
                };
                if incoming.get(&target) != Some(&1)
                    || reciprocal.0 != doc.document.member
                    || reciprocal.1 != id
                {
                    continue;
                }
                let Some(label) = node.label.as_deref().filter(|v| valid_label(v)) else {
                    continue;
                };
                if endnote_label
                    .as_deref()
                    .is_some_and(|number| number != label)
                    || ir_marker_label(block, &marker.id).as_deref() != Some(label)
                {
                    continue;
                }
                if !bound_nodes.insert((doc.document.member, j)) {
                    return None;
                }
                pairs.entry(block.id.0.clone()).or_default().push(
                    crate::models::EpubNoteReference {
                        marker_id: marker.id.clone(),
                        target_block_id: (*body).to_owned(),
                        target_resource: Some(target.0),
                        endnote: endnote_label.is_some(),
                        return_marker_id: return_id.clone(),
                        label: label.to_owned(),
                    },
                );
            }
        }
    }
    Some(pairs)
}

fn valid_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 16
        && value
            .chars()
            .any(|c| c.is_ascii_digit() || matches!(c, '۰'..='۹' | '٠'..='٩'))
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '*' | '[' | ']' | '۰'..='۹' | '٠'..='٩'))
}

fn ir_marker_label(block: &Block, id: &str) -> Option<String> {
    let open = format!("<{id}>");
    let close = format!("</{id}>");
    let mut runs = block
        .text_runs
        .iter()
        .map(|r| r.text.as_str())
        .skip_while(|r| *r != open);
    runs.next()?;
    let mut visible = String::new();
    for r in runs {
        if r == close {
            return Some(visible);
        }
        if visible.len() + r.len() > 16 {
            return None;
        }
        visible.push_str(r);
    }
    None
}

fn simple_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn from_dom_path(nodes: &[Node], path: &[usize]) -> Option<usize> {
    path.iter()
        .try_fold(0, |parent, &i| nodes.get(parent)?.children.get(i).copied())
}

/// Bind only the unique flat head title and the following real h1 from
/// the same XHTML member. The caller also checks exact pinned IR text.
pub(crate) fn repeated_head_title(xhtml: &str, title: &Block, heading: &Block) -> Option<()> {
    repeated_head_title_for_profile(xhtml, title, heading, false)
}

pub(crate) fn authored_prose_head_title(xhtml: &str, title: &Block, heading: &Block) -> Option<()> {
    repeated_head_title_for_profile(xhtml, title, heading, true)
}

fn repeated_head_title_for_profile(
    xhtml: &str,
    title: &Block,
    heading: &Block,
    authored: bool,
) -> Option<()> {
    let nodes = xml_nodes(xhtml)?;
    let html = nodes.first()?.children.first().copied()?;
    if nodes[html].name != "html"
        || nodes
            .iter()
            .any(|n| n.name == "a" && n.id.is_some() && n.href.is_none())
    {
        return None;
    }
    let h = from_dom_path(&nodes, &title.dom_path.0)?;
    let body_heading = from_dom_path(&nodes, &heading.dom_path.0)?;
    let head = nodes[h].parent;
    if nodes[h].name != "title"
        || !nodes[h].children.is_empty()
        || nodes[head].name != "head"
        || nodes[head].parent != html
        || nodes[h].hidden
        || nodes[head]
            .children
            .iter()
            .filter(|&&ix| nodes[ix].name == "title")
            .count()
            != 1
        || nodes[body_heading].name != "h1"
        || nodes[body_heading].hidden
        || (!authored && !nodes[body_heading].children.is_empty())
        || (authored && (!nodes[h].authored_prose_title || nodes[body_heading].id.is_none()))
    {
        return None;
    }
    let mut branch = body_heading;
    while nodes[branch].parent != html {
        branch = nodes[branch].parent;
        if branch == 0 {
            return None;
        }
    }
    (nodes[branch].name == "body"
        && (!authored
            || (nodes[head].children.first() == Some(&h)
                && nodes[branch].children.first() == Some(&nodes[body_heading].parent)
                && nodes[nodes[body_heading].parent].name == "section"
                && nodes[nodes[body_heading].parent].children.first() == Some(&body_heading)))
        && ["head", "body"].iter().all(|name| {
            nodes[html]
                .children
                .iter()
                .filter(|&&ix| nodes[ix].name == *name)
                .count()
                == 1
        }))
    .then_some(())
}

fn marks_match(nodes: &[Node], root: usize, ir: &Block) -> Option<Vec<usize>> {
    let mut actual = Vec::new();
    let mut queue = nodes[root]
        .children
        .iter()
        .copied()
        .rev()
        .collect::<Vec<_>>();
    while let Some(ix) = queue.pop() {
        actual.push(ix);
        if actual.len() > ir.inline_marks.len() {
            return None;
        }
        let node = &nodes[ix];
        queue.extend(node.children.iter().copied().rev());
    }
    (actual.len() == ir.inline_marks.len()
        && actual
            .iter()
            .zip(&ir.inline_marks)
            .enumerate()
            .all(|(ordinal, (&ix, mark))| {
                let node = &nodes[ix];
                let kind = if node.start { 'm' } else { 'r' };
                !node.name.is_empty()
                    && node.name == mark.kind
                    && mark.id == format!("{kind}{}", ordinal + 1)
            }))
    .then_some(actual)
}

fn xml_nodes(source: &str) -> Option<Vec<Node>> {
    if source.len() as u64 > MAX_NOTE_RESOURCE {
        return None;
    }
    let mut reader = NsReader::from_str(source);
    let mut nodes = vec![Node {
        name: String::new(),
        start: true,
        note: false,
        endnotes_group: false,
        ordered_start: None,
        list_item_override: false,
        noteref: false,
        backlink: false,
        hidden: false,
        authored_prose_title: false,
        id: None,
        href: None,
        label: None,
        parent: 0,
        children: Vec::new(),
    }];
    let mut parent = 0;
    let mut depth = 0;
    loop {
        let (tag, start) = match reader.read_event().ok()? {
            Event::Start(tag) => (tag, true),
            Event::Empty(tag) => (tag, false),
            Event::End(_) => {
                if parent == 0 {
                    return None;
                }
                parent = nodes[parent].parent;
                depth -= 1;
                continue;
            }
            Event::Text(text) => {
                if let Some(label) = nodes[parent].label.as_mut() {
                    let chunk = text.xml_content(quick_xml::XmlVersion::Implicit1_0).ok()?;
                    if label.len() + chunk.len() > 16 {
                        nodes[parent].label = None;
                    } else {
                        label.push_str(&chunk);
                    }
                }
                continue;
            }
            Event::CData(_) | Event::GeneralRef(_) => {
                nodes[parent].label = None;
                continue;
            }
            Event::DocType(_) => return None,
            Event::Eof => return (parent == 0 && nodes[0].children.len() == 1).then_some(nodes),
            _ => continue,
        };
        if depth >= 64 || nodes.len() >= 16_384 {
            return None;
        }
        let (namespace, local) = reader.resolver().resolve_element(tag.name());
        let is_xhtml = matches!(namespace, ResolveResult::Bound(ns) if ns.as_ref() == XHTML);
        let name = if is_xhtml {
            std::str::from_utf8(local.as_ref()).ok()?.to_owned()
        } else {
            String::new()
        };
        if name == "base" {
            return None;
        }
        let mut roles = None;
        let mut aria_endnotes = false;
        let mut ordered_start = (name == "ol").then_some(1);
        let mut list_unsupported = false;
        let mut list_item_override = false;
        let mut id = None;
        let mut href = None;
        let mut hidden = nodes[parent].hidden;
        let mut authored_prose_title = false;
        for attribute in tag.attributes() {
            let attr = attribute.ok()?;
            let (namespace, key) = reader.resolver().resolve_attribute(attr.key);
            match (namespace, key.as_ref()) {
                (ResolveResult::Unbound, b"id")
                | (
                    ResolveResult::Bound(quick_xml::name::Namespace(
                        b"http://www.w3.org/XML/1998/namespace",
                    )),
                    b"id",
                ) => {
                    let value = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .ok()?
                        .into_owned();
                    if id.replace(value).is_some() {
                        return None;
                    }
                }
                (ResolveResult::Unbound, b"data-literary-engine-title") if name == "title" => {
                    authored_prose_title = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .ok()?
                        .as_ref()
                        == "markdown-prose-v1";
                }
                (ResolveResult::Unbound, b"hidden") if is_xhtml => hidden = true,
                (ResolveResult::Unbound, b"aria-hidden") if is_xhtml => {
                    hidden |= attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .ok()?
                        .eq_ignore_ascii_case("true");
                }
                (ResolveResult::Unbound, b"role") if name == "section" => {
                    aria_endnotes = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .ok()?
                        .trim()
                        == "doc-endnotes";
                }
                (ResolveResult::Unbound, b"start") if name == "ol" => {
                    ordered_start = crate::docx::native_notes::automatic_label(
                        &attr
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()?,
                    );
                }
                (ResolveResult::Unbound, b"reversed") if name == "ol" => list_unsupported = true,
                (ResolveResult::Unbound, b"type") if name == "ol" => {
                    list_unsupported |= attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .ok()?
                        .as_ref()
                        != "1";
                }
                (ResolveResult::Unbound, b"value") if name == "li" => list_item_override = true,
                (ResolveResult::Unbound, b"href") if name == "a" => {
                    href = Some(
                        attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .ok()?
                            .into_owned(),
                    );
                }
                (ResolveResult::Bound(ns), b"type") if ns.as_ref() == EPUB => {
                    let value = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .ok()?
                        .into_owned();
                    if roles.replace(value).is_some() {
                        return None;
                    }
                }
                (ResolveResult::Bound(ns), b"base")
                    if ns.as_ref() == b"http://www.w3.org/XML/1998/namespace" =>
                {
                    return None
                }
                _ => {}
            }
        }
        let has_role = |role: &str| {
            roles
                .as_deref()
                .is_some_and(|s| s.split_ascii_whitespace().any(|v| v == role))
        };
        let ix = nodes.len();
        nodes[parent].children.push(ix);
        let is_ref = name == "a" && has_role("noteref");
        nodes.push(Node {
            note: name == "aside" && has_role("footnote"),
            endnotes_group: aria_endnotes && has_role("endnotes") && !has_role("footnotes"),
            ordered_start: if list_unsupported {
                None
            } else {
                ordered_start
            },
            list_item_override,
            noteref: is_ref,
            backlink: name == "a" && has_role("backlink"),
            hidden,
            authored_prose_title,
            name,
            start,
            id,
            href,
            label: is_ref.then(String::new),
            parent,
            children: Vec::new(),
        });
        if start {
            parent = ix;
            depth += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookforge_core::ir::{BlockId, DomPath, InlineMark, SectionId, TextRun};

    const SOURCE: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:e="http://www.idpf.org/2007/ops"><body><p>Opening<sup><a id="r" e:type="noteref" href="#n">1</a></sup></p><aside e:type="footnote" id="n">Note.</aside></body></html>"##;

    fn blocks() -> [Block; 2] {
        let block = |id: &str, kind, ordinal, runs: &[&str], marks: &[(&str, &str)]| Block {
            id: BlockId(id.into()),
            section_id: SectionId("sec".into()),
            kind,
            dom_path: DomPath(vec![0, 0, ordinal]),
            text_runs: runs
                .iter()
                .map(|text| TextRun {
                    id: String::new(),
                    text: (*text).into(),
                })
                .collect(),
            inline_marks: marks
                .iter()
                .map(|(id, kind)| InlineMark {
                    id: (*id).into(),
                    kind: (*kind).into(),
                })
                .collect(),
            protected_spans: Vec::new(),
            token_estimate: 1,
        };
        [
            block(
                "prose",
                BlockKind::Paragraph,
                0,
                &["Opening", "<m1>", "<m2>", "1", "</m2>", "</m1>"],
                &[("m1", "sup"), ("m2", "a")],
            ),
            block("note-body", BlockKind::Footnote, 1, &["Note."], &[]),
        ]
    }

    #[test]
    fn duplicate_head_title_requires_real_unique_head_and_visible_body_heading() {
        let [mut title, mut heading] = blocks();
        title.dom_path = DomPath(vec![0, 0, 0]);
        heading.dom_path = DomPath(vec![0, 1, 0]);
        let xml = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Notes</title></head><body><h1>Notes</h1></body></html>"#;
        assert!(repeated_head_title(xml, &title, &heading).is_some());
        for cases in [
            xml.replace("http://www.w3.org/1999/xhtml", "urn:other"),
            xml.replace(
                "<title>Notes</title>",
                "<title>Notes</title><title>Notes</title>",
            ),
            xml.replace("</html>", "<head/></html>"),
            xml.replace("</html>", "<body/></html>"),
            xml.replace("<head>", "<head><meta/>"),
            xml.replace("<title>Notes</title>", "<title><span>Notes</span></title>"),
            xml.replace("<h1>Notes</h1>", "<p>Notes</p>"),
            xml.replace("<h1>Notes</h1>", "<h1><em>Notes</em></h1>"),
            xml.replace("<h1>", r#"<h1 aria-hidden="true">"#),
            xml.replace("</body>", r#"<a id="packed"/></body>"#),
        ] {
            assert!(repeated_head_title(&cases, &title, &heading).is_none());
        }
    }

    #[test]
    fn only_a_marked_flat_head_title_in_the_authored_spine_profile_is_metadata() {
        let [mut title, mut heading] = blocks();
        title.kind = BlockKind::Paragraph;
        title.dom_path = DomPath(vec![0, 0, 0]);
        heading.kind = BlockKind::Heading(1);
        heading.dom_path = DomPath(vec![0, 1, 0, 0]);
        let xml = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title data-literary-engine-title="markdown-prose-v1">Notes</title></head><body><section><h1 id="b-100"><bdi>Notes</bdi></h1></section></body></html>"#;
        assert!(authored_prose_head_title(xml, &title, &heading).is_some());
        for changed in [
            xml.replace(r#" data-literary-engine-title="markdown-prose-v1""#, ""),
            xml.replace("markdown-prose-v1", "other"),
            xml.replace(r#" id="b-100""#, ""),
            xml.replace("<section>", "<section><p>A real opening</p>"),
            xml.replace("></head>", "><title>Other</title></head>"),
        ] {
            assert!(authored_prose_head_title(&changed, &title, &heading).is_none());
        }
    }

    #[test]
    fn known_pairs_require_exact_role_namespace_path_and_literal_label() {
        let [main, target] = blocks();
        for src in [
            SOURCE.to_owned(),
            SOURCE.replace("href=\"#n\"", "href=\"chapter.xhtml#n\""),
        ] {
            let got = find_pairs(&src, "OPS/chapter.xhtml", &[&main, &target]).unwrap();
            let pair = got["prose"].first().unwrap();
            assert_eq!(pair.marker_id, "m2");
            assert_eq!(pair.label, "1");
            assert_eq!(pair.target_block_id, "note-body");
        }
        let negative = [
            SOURCE.replace("#n", "another.xhtml#n"),
            SOURCE.replace("#n", "#%6e"),
            SOURCE.replace("\"noteref\"", "\"link\""),
            SOURCE.replace("e:type=\"noteref\"", "type=\"noteref\""),
            SOURCE.replace("http://www.idpf.org/2007/ops", "urn:not-epub"),
            SOURCE.replace(">1</", ">2</"),
            SOURCE.replace(">1</", ">&#49;</"),
            SOURCE.replace("</body>", "<p id=\"n\">Duplicate ID</p></body>"),
            SOURCE.replace("</body>", "<p><a href=\"#n\">Second route</a></p></body>"),
            SOURCE.replace(
                "</body>",
                "<p><a id=\"packed\"/>Packed candidate</p></body>",
            ),
            SOURCE.replace("<body>", "<body xml:base=\"elsewhere/\">"),
            SOURCE.replace("<body>", "<body><p>Misaligned DOM</p>"),
        ];
        for src in negative {
            assert!(
                find_pairs(&src, "OPS/chapter.xhtml", &[&main, &target])
                    .unwrap_or_default()
                    .is_empty(),
                "{src}"
            );
        }
    }

    #[test]
    fn approximate_bookforge_marker_pairing_is_not_enough() {
        let [mut main, target] = blocks();
        main.inline_marks[1].id = "m7".to_string();
        assert!(find_pairs(SOURCE, "OPS/chapter.xhtml", &[&main, &target])
            .unwrap()
            .is_empty());
    }
    #[test]
    fn separate_notes_require_unique_spine_members_and_reciprocal_typed_links() {
        let [main, mut target] = blocks();
        target.dom_path = DomPath(vec![0, 0, 0]);
        target.inline_marks.push(InlineMark {
            id: "m1".into(),
            kind: "a".into(),
        });
        let start = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:e="http://www.idpf.org/2007/ops"><body>"#;
        let prose = format!(
            r##"{start}<p>Opening<sup><a id="r" e:type="noteref" href="../Notes/notes.xhtml#n">1</a></sup></p></body></html>"##
        );
        let notes = format!(
            r##"{start}<aside e:type="footnote" id="n">Note. <a e:type="backlink" href="../Text/chapter.xhtml#r">Return</a></aside></body></html>"##
        );
        let result = |source: &str, note: &str| {
            find_cross_pairs(&[
                NoteDocument {
                    member: "OPS/Text/chapter.xhtml",
                    xhtml: source,
                    blocks: &[&main],
                },
                NoteDocument {
                    member: "OPS/Notes/notes.xhtml",
                    xhtml: note,
                    blocks: &[&target],
                },
            ])
            .unwrap_or_default()
        };
        let found = result(&prose, &notes);
        assert_eq!(found["prose"][0].marker_id, "m2");
        assert_eq!(found["prose"][0].label, "1");
        assert_eq!(found["prose"][0].target_block_id, "note-body");
        for changed in [
            prose.replace("../Notes/", "../../Notes/"),
            prose.replace("../Notes/", "https://example.invalid/Notes/"),
            prose.replace("../Notes/", "../No%74es/"),
            prose.replace("id=\"r\"", "id=\"x\""),
            prose.replace("<p>", "<p hidden=\"hidden\">"),
            prose.replace("e:type=\"noteref\"", "e:type=\"link\""),
            prose.replace(">1</", ">2</"),
        ] {
            assert!(result(&changed, &notes).is_empty(), "{changed}");
        }
        for changed in [
            notes.replace("chapter.xhtml#r", "chapter.xhtml#other"),
            notes.replace("chapter.xhtml#r", "chapter.xhtml#%72"),
            notes.replace("e:type=\"backlink\"", "e:type=\"link\""),
            notes.replace("e:type=\"footnote\"", "e:type=\"endnote\""),
            notes.replace("</body>", "<p id=\"n\">Second</p></body>"),
            notes.replace("<body>", "<body xml:base=\"elsewhere/\">"),
        ] {
            assert!(result(&prose, &changed).is_empty(), "{changed}");
        }
        let extra = format!(
            r##"{start}<p><a href="Notes/notes.xhtml#n">An ordinary duplicate reference</a></p></body></html>"##
        );
        let duplicated = find_cross_pairs(&[
            NoteDocument {
                member: "OPS/Text/chapter.xhtml",
                xhtml: &prose,
                blocks: &[&main],
            },
            NoteDocument {
                member: "OPS/Notes/notes.xhtml",
                xhtml: &notes,
                blocks: &[&target],
            },
            NoteDocument {
                member: "OPS/extra.xhtml",
                xhtml: &extra,
                blocks: &[],
            },
        ])
        .unwrap_or_default();
        assert!(duplicated.is_empty());

        let members = (0..63)
            .map(|n| format!("OPS/chapter-{n}.xhtml"))
            .collect::<Vec<_>>();
        let ordinary = format!("{start}<p>Ordinary prose</p></body></html>");
        let source_blocks = [&main];
        let note_blocks = [&target];
        let mut long = vec![
            NoteDocument {
                member: "OPS/Text/chapter.xhtml",
                xhtml: &prose,
                blocks: &source_blocks,
            },
            NoteDocument {
                member: "OPS/Notes/notes.xhtml",
                xhtml: &notes,
                blocks: &note_blocks,
            },
        ];
        for member in &members[..22] {
            long.push(NoteDocument {
                member,
                xhtml: &ordinary,
                blocks: &[],
            });
        }
        assert_eq!(long.len(), 24);
        assert_eq!(find_cross_pairs(&long).unwrap()["prose"][0].label, "1");
        for member in &members[22..] {
            long.push(NoteDocument {
                member,
                xhtml: &ordinary,
                blocks: &[],
            });
        }
        assert_eq!(long.len(), 65);
        assert!(find_cross_pairs(&long).is_none());
    }
    #[test]
    fn only_a_verified_ordered_endnote_protects_the_matching_ascii_label() {
        let [main, mut target] = blocks();
        target.kind = BlockKind::ListItem;
        target.dom_path = DomPath(vec![0, 0, 0, 0, 0]);
        target.inline_marks.push(InlineMark {
            id: "m1".into(),
            kind: "a".into(),
        });
        let start = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:e="http://www.idpf.org/2007/ops"><body>"#;
        let prose = format!(
            r##"{start}<p>Opening<sup><a id="r" e:type="noteref" href="../Notes/notes.xhtml#n">1</a></sup></p></body></html>"##
        );
        let notes = format!(
            r##"{start}<section e:type="endnotes" role="doc-endnotes"><ol><li id="n">Note. <a e:type="backlink" href="../Text/chapter.xhtml#r">Return</a></li></ol></section></body></html>"##
        );
        let result = |note: &str| {
            find_cross_pairs(&[
                NoteDocument {
                    member: "OPS/Text/chapter.xhtml",
                    xhtml: &prose,
                    blocks: &[&main],
                },
                NoteDocument {
                    member: "OPS/Notes/notes.xhtml",
                    xhtml: note,
                    blocks: &[&target],
                },
            ])
            .unwrap_or_default()
        };
        let found = result(&notes);
        assert!(found["prose"][0].endnote);
        assert_eq!(found["prose"][0].label, "1");
        assert_eq!(
            found["prose"][0].target_resource.as_deref(),
            Some("OPS/Notes/notes.xhtml")
        );
        assert!(result(&notes.replace("<ol>", "<ol start=\"1\" type=\"1\">"))["prose"][0].endnote);
        for changed in [
            notes.replace("<ol>", "<ol start=\"2\">"),
            notes.replace("<ol>", "<ol start=\"01\">"),
            notes.replace("<ol>", "<ol start=\"0\">"),
            notes.replace("<ol>", "<ol reversed=\"reversed\">"),
            notes.replace("<ol>", "<ol type=\"i\">"),
            notes.replace("<li ", "<li value=\"1\" "),
            notes.replace("<li ", "<li hidden=\"hidden\" "),
            notes.replace(" e:type=\"endnotes\"", ""),
            notes.replace(" role=\"doc-endnotes\"", ""),
            notes.replace("e:type=\"endnotes\"", "e:type=\"endnotes footnotes\""),
            notes.replace("</ol>", "</ol><ol><li>Mixed group</li></ol>"),
            notes.replace("#r\"", "#unknown\""),
            notes.replace("e:type=\"backlink\"", "e:type=\"link\""),
            notes.replace(
                "e:type=\"backlink\"",
                "hidden=\"hidden\" e:type=\"backlink\"",
            ),
            notes.replace("Note. ", "<p>Different block structure</p>"),
        ] {
            assert!(result(&changed).is_empty(), "{changed}");
        }
    }
}
