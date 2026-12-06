//! Read the bounded, single-paragraph native note story emitted by the book
//! publisher. This is intentionally not an arbitrary OOXML story converter.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use quick_xml::{events::Event, name::ResolveResult, NsReader, XmlVersion};
use zip::ZipArchive;

pub(super) const WORD: &[u8] = b"http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const RELS: &[u8] = b"http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &[u8] = b"http://schemas.openxmlformats.org/package/2006/content-types";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
const MIME: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml";
pub(crate) const PART: &str = "word/footnotes.xml";
pub(crate) const ENDNOTE_PART: &str = "word/endnotes.xml";
const ENDNOTE_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes";
const ENDNOTE_MIME: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Story {
    Footnote,
    Endnote,
}

struct StoryNames {
    root: &'static str,
    item: &'static str,
    body_mark: &'static str,
    document_reference: &'static str,
    properties: &'static str,
}

impl Story {
    fn names(self) -> StoryNames {
        match self {
            Self::Footnote => StoryNames {
                root: "footnotes",
                item: "footnote",
                body_mark: "footnoteRef",
                document_reference: "footnoteReference",
                properties: "footnotePr",
            },
            Self::Endnote => StoryNames {
                root: "endnotes",
                item: "endnote",
                body_mark: "endnoteRef",
                document_reference: "endnoteReference",
                properties: "endnotePr",
            },
        }
    }
}

pub(crate) const SETTINGS: &str = "word/settings.xml";
const SETTINGS_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
const SETTINGS_MIME: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";
pub(crate) const MAX_PART: usize = 512 * 1024;
pub(crate) const MAX_DOCUMENT: usize = 8 * 1024 * 1024;
pub(crate) const MAX_NOTES: usize = 512;
const MAX_ENDNOTE_PARAGRAPHS: usize = 8;

#[derive(Default)]
pub(super) struct Node {
    pub(super) name: String,
    parent: usize,
    pub(super) children: Vec<usize>,
    pub(super) attrs: BTreeMap<String, String>,
    pub(super) text: String,
    pub(super) offset: usize,
    pub(super) foreign_attrs: bool,
    pub(super) other_foreign_attrs: bool,
    pub(super) hyperlink_relationship_id: Option<String>,
    end: usize,
    empty_element: bool,
}

pub(crate) struct Note {
    pub id: u32,
    pub text: String,
    pub automatic_label: Option<(usize, String)>,
    pub custom_label_slot: Option<(usize, String)>,
    pub paragraph_breaks: Option<Vec<usize>>,
    pub footnote_placement: Option<crate::models::DocxFootnotePlacement>,
}

pub(super) fn read_part<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    if entry.is_dir() || entry.size() > MAX_PART as u64 {
        return None;
    }
    let mut value = String::new();
    entry
        .take(MAX_PART as u64 + 1)
        .read_to_string(&mut value)
        .ok()?;
    (value.len() <= MAX_PART).then_some(value)
}

pub(super) fn parse_xml(xml: &str, namespace: &[u8], max_bytes: usize) -> Option<Vec<Node>> {
    if xml.len() > max_bytes {
        return None;
    }
    let mut reader = NsReader::from_str(xml);
    let mut nodes = vec![Node::default()];
    let (mut parent, mut depth) = (0, 0);
    loop {
        let offset = usize::try_from(reader.buffer_position()).ok()?;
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
            Event::Text(t) => {
                if nodes[parent].name == "t" {
                    nodes[parent]
                        .text
                        .push_str(&t.xml_content(XmlVersion::Implicit1_0).ok()?);
                } else if namespace != WORD && !t.decode().ok()?.trim().is_empty() {
                    return None;
                }
                continue;
            }
            Event::GeneralRef(r) if nodes[parent].name == "t" => {
                let c = if let Some(ch) = r.resolve_char_ref().ok()? {
                    ch
                } else {
                    match r.decode().ok()?.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return None,
                    }
                };
                nodes[parent].text.push(c);
                continue;
            }
            Event::DocType(_) | Event::CData(_) | Event::PI(_) => return None,
            Event::Eof => return (parent == 0 && nodes[0].children.len() == 1).then_some(nodes),
            _ => continue,
        };
        if depth >= 48 || nodes.len() >= 100_000 {
            return None;
        }
        let (resolved, local) = reader.resolver().resolve_element(tag.name());
        let name = match resolved {
            ResolveResult::Bound(ns) if ns.as_ref() == namespace => {
                std::str::from_utf8(local.as_ref()).ok()?.to_owned()
            }
            ResolveResult::Unknown(_) => return None,
            _ => String::new(),
        };
        let mut attrs = BTreeMap::new();
        let mut foreign_attrs = false;
        let mut other_foreign_attrs = false;
        let mut hyperlink_relationship_id = None;
        for attr in tag.attributes() {
            let attr = attr.ok()?;
            let (resolved, key) = reader.resolver().resolve_attribute(attr.key);
            match resolved {
                ResolveResult::Bound(ns)
                    if ns.as_ref() == b"http://www.w3.org/XML/1998/namespace"
                        && key.as_ref() == b"base" =>
                {
                    return None
                }
                ResolveResult::Bound(ns) if namespace == WORD && ns.as_ref() == WORD => {}
                ResolveResult::Bound(ns)
                    if namespace == WORD && name == "hyperlink" && key.as_ref() == b"id"
                        && ns.as_ref() == b"http://schemas.openxmlformats.org/officeDocument/2006/relationships" =>
                {
                    foreign_attrs = true;
                    if hyperlink_relationship_id.replace(attr.normalized_value(XmlVersion::Implicit1_0).ok()?.into_owned()).is_some() {
                        return None;
                    }
                    continue;
                }
                ResolveResult::Unbound if namespace != WORD => {}
                ResolveResult::Unknown(_) => return None,
                _ => {
                    foreign_attrs = true;
                    other_foreign_attrs = true;
                    continue;
                }
            }
            let key = std::str::from_utf8(key.as_ref()).ok()?.to_owned();
            let value = attr
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            if attrs.insert(key, value).is_some() {
                return None;
            }
        }
        let index = nodes.len();
        nodes[parent].children.push(index);
        nodes.push(Node {
            name,
            parent,
            attrs,
            foreign_attrs,
            other_foreign_attrs,
            hyperlink_relationship_id,
            offset,
            end: usize::try_from(reader.buffer_position()).ok()?,
            empty_element: !start,
            ..Node::default()
        });
        if start {
            depth += 1;
            parent = index;
        }
    }
}

fn root<'a>(nodes: &'a [Node], name: &str) -> Option<&'a Node> {
    let root = nodes.get(1)?;
    (root.name == name).then_some(root)
}

fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.attrs.get(name).map(String::as_str)
}

fn good_relationship(xml: &str, role: &str, member: &str) -> Option<()> {
    exact_relationship(xml, role, member, false)
}

pub(super) fn exact_relationship(
    xml: &str,
    role: &str,
    member: &str,
    root_relative: bool,
) -> Option<()> {
    let nodes = parse_xml(xml, RELS, MAX_PART)?;
    let parent = root(&nodes, "Relationships")?;
    let mut ids = BTreeSet::new();
    let mut found = false;
    for &child in &parent.children {
        let rel = &nodes[child];
        if rel.name != "Relationship" || !rel.children.is_empty() || !ids.insert(attr(rel, "Id")?) {
            return None;
        }
        let target = attr(rel, "Target")?;
        let same_target =
            target == member || (root_relative && target.strip_prefix('/') == Some(member));
        if attr(rel, "Type")? == role || same_target {
            if found
                || attr(rel, "Type")? != role
                || !same_target
                || !matches!(attr(rel, "TargetMode"), None | Some("Internal"))
            {
                return None;
            }
            found = true;
        }
    }
    found.then_some(())
}

pub(super) fn good_content_type(xml: &str, part: &str, mime: &str) -> Option<()> {
    let nodes = parse_xml(xml, TYPES, MAX_PART)?;
    let types = root(&nodes, "Types")?;
    let notes = types
        .children
        .iter()
        .map(|&i| &nodes[i])
        .filter(|n| attr(n, "PartName") == Some(part) || attr(n, "ContentType") == Some(mime))
        .collect::<Vec<_>>();
    match notes.as_slice() {
        [note]
            if note.name == "Override"
                && note.children.is_empty()
                && attr(note, "PartName") == Some(part)
                && attr(note, "ContentType") == Some(mime) =>
        {
            Some(())
        }
        _ => None,
    }
}

// Only a bounded, canonical ASCII source sequence is eligible for the
// automatic writer. Leading zeros, localized digits and brackets aren't
// interchangeable with decimal numbering.
pub(crate) fn automatic_label(label: &str) -> Option<u32> {
    if label.is_empty()
        || label.len() > 4
        || label.starts_with('0')
        || !label.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    label.parse().ok()
}

fn child_only<'a>(nodes: &'a [Node], parent: &Node, name: &str) -> Option<&'a Node> {
    let mut matching = parent
        .children
        .iter()
        .map(|&ix| &nodes[ix])
        .filter(|child| child.name == name);
    let node = matching.next()?;
    matching.next().is_none().then_some(node)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutomaticFormat {
    Decimal,
    LowerRoman,
    UpperRoman,
}

impl AutomaticFormat {
    pub(crate) fn word_name(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::LowerRoman => "lowerRoman",
            Self::UpperRoman => "upperRoman",
        }
    }

    pub(crate) fn start_from_checked_label(label: &str) -> Option<(Self, u32)> {
        if let Some(start) = automatic_label(label) {
            return Some((Self::Decimal, start));
        }
        if label.is_empty() || label.len() > 15 {
            return None;
        }
        let format = if label.bytes().all(|c| c.is_ascii_lowercase()) {
            Self::LowerRoman
        } else if label.bytes().all(|c| c.is_ascii_uppercase()) {
            Self::UpperRoman
        } else {
            return None;
        };
        let mut greatest = 0i32;
        let mut total = 0i32;
        for c in label.bytes().rev() {
            let value = match c.to_ascii_uppercase() {
                b'I' => 1,
                b'V' => 5,
                b'X' => 10,
                b'L' => 50,
                b'C' => 100,
                b'D' => 500,
                b'M' => 1000,
                _ => return None,
            };
            if value >= greatest {
                total += value;
                greatest = value;
            } else {
                total -= value;
            }
        }
        let start = u32::try_from(total).ok()?;
        (format.label_at(start, 0).as_deref() == Some(label)).then_some((format, start))
    }

    pub(crate) fn label_at(self, start: u32, ordinal: usize) -> Option<String> {
        AutomaticSequence {
            format: self,
            start,
            section_end: false,
            footnote_placement: None,
        }
        .label(ordinal)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AutomaticSequence {
    format: AutomaticFormat,
    start: u32,
    section_end: bool,
    footnote_placement: Option<crate::models::DocxFootnotePlacement>,
}

impl AutomaticSequence {
    fn label(self, ordinal: usize) -> Option<String> {
        let n = self.start.checked_add(u32::try_from(ordinal).ok()?)?;
        if self.format == AutomaticFormat::Decimal {
            return (1..=9999).contains(&n).then(|| n.to_string());
        }
        // Classic subtractive Roman notation only, no vendor-specific
        // overline or extended thousands representations.
        if !(1..=3999).contains(&n) {
            return None;
        }
        let mut rest = n;
        let mut roman = String::new();
        for (value, token) in [
            (1000, "M"),
            (900, "CM"),
            (500, "D"),
            (400, "CD"),
            (100, "C"),
            (90, "XC"),
            (50, "L"),
            (40, "XL"),
            (10, "X"),
            (9, "IX"),
            (5, "V"),
            (4, "IV"),
            (1, "I"),
        ] {
            while rest >= value {
                roman.push_str(token);
                rest -= value;
            }
        }
        if self.format == AutomaticFormat::LowerRoman {
            roman.make_ascii_lowercase();
        }
        Some(roman)
    }
}

fn automatic_properties(
    nodes: &[Node],
    parent: &Node,
    document_wide: bool,
    story: Story,
) -> Option<AutomaticSequence> {
    let StoryNames {
        item, properties, ..
    } = story.names();
    let props = child_only(nodes, parent, properties)?;
    if !props.attrs.is_empty() {
        return None;
    }
    let mut start = None;
    let mut format = None;
    let mut restart = false;
    let mut placement = None;
    let mut footnote_position = None;
    let mut specials = BTreeSet::new();
    for &ix in &props.children {
        let c = &nodes[ix];
        if !c.children.is_empty() || c.attrs.len() != 1 {
            return None;
        }
        match c.name.as_str() {
            "numFmt" if format.is_none() => {
                format = Some(match attr(c, "val")? {
                    "decimal" => AutomaticFormat::Decimal,
                    "lowerRoman" if story == Story::Endnote => AutomaticFormat::LowerRoman,
                    "upperRoman" if story == Story::Endnote => AutomaticFormat::UpperRoman,
                    _ => return None,
                });
            }
            "numStart" if start.is_none() => start = Some(automatic_label(attr(c, "val")?)?),
            "numRestart" if !restart && attr(c, "val") == Some("continuous") => restart = true,
            "pos" if story == Story::Endnote && placement.is_none() => {
                placement = Some(match attr(c, "val")? {
                    "docEnd" => false,
                    "sectEnd" => true,
                    _ => return None,
                });
            }
            "pos"
                if story == Story::Footnote && footnote_position.is_none() && !c.foreign_attrs =>
            {
                use crate::models::DocxFootnotePlacement::{BeneathText, SectionEnd};
                footnote_position = Some(match attr(c, "val")? {
                    "pageBottom" => None,
                    "beneathText" => Some(BeneathText),
                    "sectEnd" => Some(SectionEnd),
                    _ => return None,
                });
            }
            name if name == item && document_wide && specials.len() < 2 => {
                let id = attr(c, "id")?;
                if !matches!(id, "-1" | "0" | "1") || !specials.insert(id) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    // The start defaults to 1; still require an explicit format because
    // implementation defaults can differ for native Word endnotes.
    Some(AutomaticSequence {
        format: format?,
        start: start.unwrap_or(1),
        section_end: placement.unwrap_or(false),
        footnote_placement: footnote_position.flatten(),
    })
}

fn automatic_sequence(
    nodes: &[Node],
    body: &Node,
    settings_xml: &str,
    story: Story,
) -> Option<AutomaticSequence> {
    // Default continuous is equivalent only for this single-section profile.
    if nodes.iter().filter(|n| n.name == "sectPr").count() != 1 {
        return None;
    }
    let section = child_only(nodes, body, "sectPr")?;
    if !body
        .children
        .last()
        .is_some_and(|&ix| std::ptr::eq(section, &nodes[ix]))
    {
        return None;
    }
    if story == Story::Endnote
        && section
            .children
            .iter()
            .any(|&ix| nodes[ix].name == "suppressEndnotes")
    {
        return None;
    }
    // Writer may save docEnd as sectEnd. Those locations are equivalent
    // only because the sole unsuppressed section ends the document, and
    // the local and document settings must still agree.
    let local = automatic_properties(nodes, section, false, story)?;
    let settings = parse_xml(settings_xml, WORD, MAX_PART)?;
    let global = automatic_properties(&settings, root(&settings, "settings")?, true, story)?;
    (local == global).then_some(local)
}

fn note_id(node: &Node) -> Option<u32> {
    let s = attr(node, "id")?;
    if s.len() > 9 || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub(crate) fn label_ok(label: &str) -> bool {
    label.len() <= 16
        && label
            .chars()
            .any(|c| matches!(c, '0'..='9' | '۰'..='۹' | '٠'..='٩'))
        && label
            .chars()
            .all(|c| matches!(c, '0'..='9' | '۰'..='۹' | '٠'..='٩' | '*' | '[' | ']'))
}

fn custom_endnote_label_ok(label: &str) -> bool {
    fn script(c: char) -> Option<u8> {
        match c {
            '0'..='9' => Some(0),
            '۰'..='۹' => Some(1),
            '٠'..='٩' => Some(2),
            _ => None,
        }
    }
    let mut chars = label.chars();
    let first = chars.next().and_then(script);
    first.is_some() && chars.clone().take(4).count() <= 3 && chars.all(|c| script(c) == first)
}

fn separator(nodes: &[Node], note: &Node, kind: &str) -> Option<()> {
    let [p] = note.children.as_slice() else {
        return None;
    };
    let p = &nodes[*p];
    let [r] = p.children.as_slice() else {
        return None;
    };
    let r = &nodes[*r];
    let [leaf] = r.children.as_slice() else {
        return None;
    };
    let leaf = &nodes[*leaf];
    (p.name == "p"
        && r.name == "r"
        && leaf.name == kind
        && leaf.children.is_empty()
        && leaf.attrs.is_empty())
    .then_some(())
}

fn is_resaved_label(nodes: &[Node], run: &Node, label: &str, story: Story) -> bool {
    let [pr, text] = run.children.as_slice() else {
        return false;
    };
    let (pr, text) = (&nodes[*pr], &nodes[*text]);
    let [style] = pr.children.as_slice() else {
        return false;
    };
    let style = &nodes[*style];
    pr.name == "rPr"
        && style.name == "rStyle"
        && style.children.is_empty()
        && attr(style, "val")
            == Some(match story {
                Story::Footnote => "FootnoteCharacters",
                Story::Endnote => "EndnoteCharacters",
            })
        && text.name == "t"
        && text.children.is_empty()
        && text.text == label
}

fn note_paragraph(
    nodes: &[Node],
    paragraph: &Node,
    custom_label: Option<&str>,
    story: Story,
    first_paragraph: bool,
    multiple_paragraphs: bool,
) -> Option<String> {
    let story_ref = story.names().body_mark;
    let mut text = String::new();
    let mut has_ref = !first_paragraph;
    let mut first_run = true;
    for (i, &child) in paragraph.children.iter().enumerate() {
        let run = &nodes[child];
        if i == 0 && run.name == "pPr" {
            if multiple_paragraphs
                && run
                    .children
                    .iter()
                    .any(|&ix| matches!(nodes[ix].name.as_str(), "sectPr" | "numPr" | "framePr"))
            {
                return None;
            }
            continue;
        }
        if run.name != "r" {
            return None;
        }
        // Some writing applications save the custom mark as a separate,
        // explicitly styled body run. Require an exact main-story match.
        if first_paragraph
            && first_run
            && custom_label.is_some_and(|label| is_resaved_label(nodes, run, label, story))
        {
            first_run = false;
            has_ref = true;
            continue;
        }
        for (j, &child) in run.children.iter().enumerate() {
            let leaf = &nodes[child];
            if j == 0 && leaf.name == "rPr" {
                continue;
            }
            if !leaf.children.is_empty() {
                return None;
            }
            match leaf.name.as_str() {
                name if name == story_ref
                    && first_run
                    && !has_ref
                    && text.is_empty()
                    && leaf.attrs.is_empty() =>
                {
                    has_ref = true
                }
                "t" if has_ref => {
                    // A vendor can materialize the custom number twice. If a
                    // second separate leading run equals the mark, it could
                    // instead be manuscript text. Do not silently drop it.
                    if story == Story::Endnote
                        && text.is_empty()
                        && custom_label == Some(&leaf.text)
                    {
                        return None;
                    }
                    text.push_str(&leaf.text);
                }
                "tab" if has_ref && leaf.attrs.is_empty() => text.push('\t'),
                "br" if has_ref && leaf.attrs.is_empty() => text.push('\n'),
                "cr" if story == Story::Endnote && has_ref && leaf.attrs.is_empty() => {
                    text.push('\n')
                }
                _ => return None,
            }
        }
        first_run = false;
    }
    (has_ref && !text.trim().is_empty()).then_some(text)
}

fn note_body(
    nodes: &[Node],
    note: &Node,
    custom_label: Option<&str>,
    story: Story,
) -> Option<(String, Option<Vec<usize>>)> {
    let multiple_paragraphs = note.children.len() > 1;
    let mut paragraphs = note.children.iter().map(|&ix| &nodes[ix]);
    let first = paragraphs.next()?;
    let mut text = note_paragraph(nodes, first, custom_label, story, true, multiple_paragraphs)?;
    let line_breaks = |part: &str| part.bytes().filter(|&b| b == b'\n').count();
    let mut ordinal = line_breaks(&text);
    let mut boundaries = Vec::new();
    for continuation in paragraphs {
        let next = note_paragraph(nodes, continuation, None, story, false, multiple_paragraphs)?;
        boundaries.push(ordinal);
        ordinal += 2 + line_breaks(&next);
        text.push_str("\n\n");
        text.push_str(&next);
    }
    let layout = (story == Story::Endnote && text.contains("\n\n")).then_some(boundaries);
    Some((text, layout))
}

pub(super) fn read_notes<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    document: &str,
) -> Option<BTreeMap<usize, Vec<Note>>> {
    read_story(archive, document, Story::Footnote)
}

pub(super) fn read_endnotes<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    document: &str,
) -> Option<BTreeMap<usize, Vec<Note>>> {
    read_story(archive, document, Story::Endnote)
}

/// Positively identify native references through Word's namespace, not literal prose.
pub(super) fn reference_counts(document: &str) -> Option<(usize, usize)> {
    let nodes = parse_xml(document, WORD, MAX_DOCUMENT)?;
    root(&nodes, "document")?;
    let count = |story: Story| {
        nodes
            .iter()
            .filter(|n| n.name == story.names().document_reference)
            .count()
    };
    Some((count(Story::Footnote), count(Story::Endnote)))
}

fn read_story<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    document: &str,
    story: Story,
) -> Option<BTreeMap<usize, Vec<Note>>> {
    let (part, relative, mime, relationship, absolute) = match story {
        Story::Footnote => (PART, "footnotes.xml", MIME, REL, "/word/footnotes.xml"),
        Story::Endnote => (
            ENDNOTE_PART,
            "endnotes.xml",
            ENDNOTE_MIME,
            ENDNOTE_REL,
            "/word/endnotes.xml",
        ),
    };
    for name in [
        part,
        "[Content_Types].xml",
        "word/_rels/document.xml.rels",
        "word/document.xml",
    ] {
        if archive
            .file_names()
            .filter(|n| n.as_ref().is_ok_and(|n| n.eq_ignore_ascii_case(name)))
            .count()
            != 1
        {
            return None;
        }
    }
    if archive.has_overlapping_entries().ok()? {
        return None;
    }
    let rels = read_part(archive, "word/_rels/document.xml.rels")?;
    let types = read_part(archive, "[Content_Types].xml")?;
    good_relationship(&rels, relationship, relative)?;
    good_content_type(&types, absolute, mime)?;
    let note_xml = read_part(archive, part)?;
    let has_unique_settings = archive
        .file_names()
        .filter(|n| n.as_ref().is_ok_and(|n| n.eq_ignore_ascii_case(SETTINGS)))
        .count()
        == 1;
    let settings = (has_unique_settings
        && good_relationship(&rels, SETTINGS_REL, "settings.xml").is_some()
        && good_content_type(&types, "/word/settings.xml", SETTINGS_MIME).is_some())
    .then(|| read_part(archive, SETTINGS))
    .flatten();
    map_story_xml(document, &note_xml, settings.as_deref(), story)
}

pub(crate) fn verify_generated_xml(
    document: &str,
    notes: &str,
    settings: Option<&str>,
    expected: usize,
) -> Option<()> {
    let notes = map_note_xml(document, notes, settings)?;
    (notes.values().map(Vec::len).sum::<usize>() == expected).then_some(())
}

pub(crate) fn verify_generated_endnote_xml(
    document: &str,
    notes: &str,
    settings: &str,
    expected: &[(String, String)],
    layout: &[Option<Vec<usize>>],
    footnotes: usize,
) -> bool {
    reference_counts(document) == Some((footnotes, expected.len()))
        && map_story_xml(document, notes, Some(settings), Story::Endnote).is_some_and(|map| {
            map.values()
                .flatten()
                .map(|note| &note.paragraph_breaks)
                .eq(layout.iter())
                && exact_automatic_note_text(map, expected)
        })
}

pub(crate) fn verify_generated_automatic_footnote_xml(
    document: &str,
    notes: &str,
    settings: &str,
    expected: &[(String, String)],
) -> bool {
    map_story_xml(document, notes, Some(settings), Story::Footnote)
        .is_some_and(|map| exact_automatic_note_text(map, expected))
}

fn exact_automatic_note_text(
    map: BTreeMap<usize, Vec<Note>>,
    expected: &[(String, String)],
) -> bool {
    map.values()
        .flatten()
        .map(|note| {
            let label = note
                .automatic_label
                .as_ref()
                .map(|(_, label)| label.as_str());
            (label, note.text.as_str())
        })
        .eq(expected
            .iter()
            .map(|(label, text)| (Some(label.as_str()), text.as_str())))
}

fn map_note_xml(
    document: &str,
    note_xml: &str,
    settings: Option<&str>,
) -> Option<BTreeMap<usize, Vec<Note>>> {
    map_story_xml(document, note_xml, settings, Story::Footnote)
}

fn map_story_xml(
    document: &str,
    note_xml: &str,
    settings: Option<&str>,
    story: Story,
) -> Option<BTreeMap<usize, Vec<Note>>> {
    let StoryNames {
        root: root_name,
        item,
        document_reference: source_ref,
        ..
    } = story.names();
    let story_nodes = parse_xml(note_xml, WORD, MAX_PART)?;
    let root_node = root(&story_nodes, root_name)?;
    let mut bodies = BTreeMap::new();
    let mut all_ids = BTreeSet::new();
    let mut special_types = BTreeSet::new();
    for &ix in &root_node.children {
        let n = &story_nodes[ix];
        if n.name != item || !all_ids.insert(attr(n, "id")?) {
            return None;
        }
        if let Some(kind) = attr(n, "type") {
            if matches!(kind, "separator" | "continuationSeparator")
                && matches!(attr(n, "id"), Some("-1" | "0" | "1"))
                && special_types.insert(kind)
            {
                separator(&story_nodes, n, kind)?;
                continue;
            }
            return None;
        }
        let max_paragraphs = if story == Story::Endnote {
            MAX_ENDNOTE_PARAGRAPHS
        } else {
            1
        };
        let id = note_id(n)?;
        if n.children.is_empty()
            || n.children.len() > max_paragraphs
            || n.children.iter().any(|&ix| story_nodes[ix].name != "p")
            || bodies.insert(id, n).is_some()
            || bodies.len() > MAX_NOTES
        {
            return None;
        }
    }
    let nodes = parse_xml(document, WORD, MAX_DOCUMENT)?;
    let root_node = root(&nodes, "document")?;
    let [body] = root_node.children.as_slice() else {
        return None;
    };
    if nodes[*body].name != "body" {
        return None;
    }
    let refs = || nodes.iter().filter(|n| n.name == source_ref);
    let first = attr(refs().next()?, "customMarkFollows");
    if !matches!(first, None | Some("1")) {
        return None;
    }
    let mixed = story == Story::Endnote;
    let sequence = if mixed || first.is_none() {
        Some(automatic_sequence(&nodes, &nodes[*body], settings?, story)?)
    } else {
        None
    };
    let mut ordinal = 0;
    let mut result = BTreeMap::<usize, Vec<Note>>::new();
    for n in refs() {
        let run = &nodes[n.parent];
        let paragraph = &nodes[run.parent];
        if run.name != "r"
            || paragraph.name != "p"
            || paragraph.parent != *body
            || !n.children.is_empty()
        {
            return None;
        }
        // Word's custom label is in the very same run, after the reference.
        let children = run
            .children
            .iter()
            .map(|&i| &nodes[i])
            .filter(|n| n.name != "rPr")
            .collect::<Vec<_>>();
        let current = attr(n, "customMarkFollows");
        if !mixed && current != first {
            return None;
        }
        let (custom_label, automatic_label) = if current.is_none() {
            let [reference] = children.as_slice() else {
                return None;
            };
            let label = sequence?.label(ordinal)?;
            ordinal += 1;
            if !std::ptr::eq(n, *reference) || !n.empty_element || n.attrs.len() != 1 {
                return None;
            }
            (None, Some((n.end, label)))
        } else {
            let [reference, label] = children.as_slice() else {
                return None;
            };
            if !std::ptr::eq(n, *reference)
                || attr(n, "customMarkFollows") != Some("1")
                || label.name != "t"
                || !label.children.is_empty()
                || if story == Story::Endnote {
                    !n.empty_element
                        || n.attrs.len() != 2
                        || n.foreign_attrs
                        || !custom_endnote_label_ok(&label.text)
                } else {
                    !label_ok(&label.text)
                }
                || !document.get(label.offset..).is_some_and(|tail| {
                    tail.split_once('>').is_some_and(|(tag, rest)| {
                        (tag == "<w:t" || tag.starts_with("<w:t "))
                            && rest
                                .strip_prefix(&label.text)
                                .is_some_and(|s| s.starts_with("</w:t>"))
                    })
                })
            {
                return None;
            }
            (Some(label.text.as_str()), None)
        };
        let id = note_id(n)?;
        let body = bodies.remove(&id)?;
        let (text, paragraph_breaks) = note_body(&story_nodes, body, custom_label, story)?;
        result.entry(paragraph.offset).or_default().push(Note {
            id,
            text,
            automatic_label,
            paragraph_breaks,
            footnote_placement: sequence.and_then(|s| s.footnote_placement),
            // The checked literal starts after the exact opening w:t.
            custom_label_slot: if let Some(label) = custom_label {
                let tag_start = children.get(1)?.offset;
                let start = tag_start.checked_add(document.get(tag_start..)?.find('>')? + 1)?;
                Some((start, label.to_owned()))
            } else {
                None
            },
        });
    }
    (!result.is_empty() && bodies.is_empty()).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::File, io::Write, path::Path};
    use zip::write::SimpleFileOptions;

    const XML: &str = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>فصل یک</w:t></w:r></w:p>
    <w:p><w:r><w:t xml:space="preserve">واژه </w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="7" w:customMarkFollows="1"/><w:t>۳</w:t></w:r><w:r><w:t>.</w:t></w:r></w:p>
    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>فصل دو</w:t></w:r></w:p>
    <w:p><w:r><w:t>عین متن</w:t></w:r><w:r><w:footnoteReference w:id="2" w:customMarkFollows="1"/><w:t>[7]</w:t></w:r></w:p>
    </w:body></w:document>"#;
    const NOTES: &str = r#"<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
    <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
    <w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>یادداشت دوم</w:t></w:r></w:p></w:footnote>
    <w:footnote w:id="7"><w:p><w:pPr><w:bidi/></w:pPr><w:r><w:footnoteRef/></w:r><w:r><w:t>فصل یادداشت: نیم‌فاصله &amp; &lt;3</w:t><w:tab/><w:t>RTL</w:t><w:br/><w:t>سطر دوم</w:t></w:r></w:p></w:footnote>
    </w:footnotes>"#;
    const CORE: &str = "<cp:coreProperties><dc:title>کتاب</dc:title><cp:category>PLTEBookFootnotesV1</cp:category></cp:coreProperties>";

    fn rels(target: &str) -> String {
        format!(
            r#"<Relationships xmlns="{}"><Relationship Id="rIdFootnote" Type="{REL}" Target="{target}"/></Relationships>"#,
            std::str::from_utf8(RELS).unwrap()
        )
    }

    fn types() -> String {
        format!(
            r#"<Types xmlns="{}"><Override PartName="/word/footnotes.xml" ContentType="{MIME}"/></Types>"#,
            std::str::from_utf8(TYPES).unwrap()
        )
    }

    fn package(
        path: &Path,
        doc: &str,
        notes: &str,
        relationships: &str,
        content_types: &str,
        core: &str,
    ) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, value) in [
            ("word/document.xml", doc),
            ("word/footnotes.xml", notes),
            ("word/_rels/document.xml.rels", relationships),
            ("[Content_Types].xml", content_types),
            ("docProps/core.xml", core),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(value.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn reimports_checked_document_end_notes_separately_and_rejects_unproven_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.docx");
        let props = r#"<w:endnotePr><w:pos w:val="docEnd"/><w:numFmt w:val="decimal"/><w:numStart w:val="98"/><w:numRestart w:val="continuous"/></w:endnotePr>"#;
        let foot = r#"<w:footnotePr><w:numFmt w:val="decimal"/><w:numStart w:val="7"/><w:numRestart w:val="continuous"/></w:footnotePr>"#;
        let sect = format!("<w:sectPr>{foot}{props}</w:sectPr>");
        let settings = format!(
            r#"<w:settings xmlns:w="{}">{foot}{props}</w:settings>"#,
            std::str::from_utf8(WORD).unwrap()
        );
        let mark = r#"<w:r><w:endnoteReference w:id="7"/></w:r>"#;
        let inner = XML
            .replace(
                r#"<w:footnoteReference w:id="7" w:customMarkFollows="1"/><w:t>۳</w:t>"#,
                r#"<w:footnoteReference w:id="7"/>"#,
            )
            .replace(
                r#"<w:footnoteReference w:id="2" w:customMarkFollows="1"/><w:t>[7]</w:t>"#,
                r#"<w:footnoteReference w:id="2"/>"#,
            )
            .replace(
                "<w:r><w:rPr><w:vertAlign",
                &format!("{mark}<w:r><w:rPr><w:vertAlign"),
            )
            .replace("</w:body>", &format!("{sect}</w:body>"));
        let story = format!(
            r#"<w:endnotes xmlns:w="{}"><w:endnote w:id="7"><w:p><w:r><w:endnoteRef/></w:r><w:r><w:t>یادداشتِ پایان کتاب</w:t></w:r></w:p></w:endnote></w:endnotes>"#,
            std::str::from_utf8(WORD).unwrap()
        );
        let rels = rels("footnotes.xml").replace("</Relationships>", &format!(
            r#"<Relationship Id="endnotes" Type="{ENDNOTE_REL}" Target="endnotes.xml"/><Relationship Id="settings" Type="{SETTINGS_REL}" Target="settings.xml"/></Relationships>"#,
        ));
        let types = types().replace("</Types>", &format!(
            r#"<Override PartName="/word/endnotes.xml" ContentType="{ENDNOTE_MIME}"/><Override PartName="/word/settings.xml" ContentType="{SETTINGS_MIME}"/></Types>"#,
        ));
        let write = |document: &str, body: &str, config: &str, relations: &str| {
            let mut writer = zip::ZipWriter::new(File::create(&file).unwrap());
            for (name, value) in [
                ("word/document.xml", document),
                (PART, NOTES),
                (ENDNOTE_PART, body),
                ("word/_rels/document.xml.rels", relations),
                ("[Content_Types].xml", &types),
                ("docProps/core.xml", CORE),
                (SETTINGS, config),
            ] {
                writer
                    .start_file(name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(value.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        };
        write(&inner, &story, &settings, &rels);
        let book = crate::ingest_file(&file).unwrap();
        let chapters: Vec<_> = book.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(chapters, ["فصل یک", "فصل دو", "یادداشت‌های پایانی"]);
        let content: Vec<_> = book.translation_units().collect();
        assert_eq!(content[0].original_text, "واژه 987.");
        assert_eq!(content.iter().filter(|x| x.source.docx_footnote).count(), 2);
        let end = content.last().unwrap();
        assert!(end.source.docx_endnote && !end.source.docx_footnote);
        assert_eq!(end.source.block_id.as_deref(), Some("word-endnote-7"));
        assert_eq!(end.original_text, "98. یادداشتِ پایان کتاب");
        for (format, label) in [("lowerRoman", "xcviii"), ("upperRoman", "XCVIII")] {
            let roman = props.replace("decimal", format);
            write(
                &inner.replace(props, &roman),
                &story,
                &settings.replace(props, &roman),
                &rels,
            );
            let reopened = crate::ingest_file(&file).unwrap();
            let paragraphs = reopened.translation_units().collect::<Vec<_>>();
            assert_eq!(paragraphs[0].original_text, format!("واژه {label}7."));
            assert_eq!(
                paragraphs.last().unwrap().original_text,
                format!("{label}. یادداشتِ پایان کتاب")
            );
            assert_eq!(
                paragraphs.iter().filter(|x| x.source.docx_footnote).count(),
                2
            );
        }
        let explicit =
            r#"<w:r><w:endnoteReference w:id="7" w:customMarkFollows="1"/><w:t>۱۲</w:t></w:r>"#;
        let custom = inner.replace(mark, explicit);
        let styled_mark =
            r#"<w:r><w:rPr><w:rStyle w:val="EndnoteCharacters"/></w:rPr><w:t>۱۲</w:t></w:r>"#;
        let raw_mark = r#"<w:r><w:endnoteRef/></w:r>"#;
        let literal_story = story.replace(raw_mark, styled_mark);
        for body in [&story, &literal_story] {
            write(&custom, body, &settings, &rels);
            let restored = crate::ingest_file(&file).unwrap();
            let text = restored
                .translation_units()
                .last()
                .unwrap()
                .original_text
                .clone();
            assert_eq!(text, "۱۲. یادداشتِ پایان کتاب");
        }
        let duplicated = literal_story.replace(
            styled_mark,
            &format!(r#"{styled_mark}<w:r><w:t>۱۲</w:t></w:r>"#),
        );
        let unrelated = literal_story.replace("۱۲", "۱۳");
        for bad in [&duplicated, &unrelated] {
            write(&custom, bad, &settings, &rels);
            assert!(crate::ingest_file(&file).is_err());
        }
        let mixed_scripts = custom.replace("۱۲", "۱2");
        write(&mixed_scripts, &story, &settings, &rels);
        assert!(crate::ingest_file(&file).is_err());
        let continuation =
            r#"<w:p><w:r><w:t>ادامه و نیم‌فاصله</w:t><w:br/><w:t>سطرِ دوم</w:t></w:r></w:p>"#;
        let multi = story.replace("</w:endnote>", &format!("{continuation}</w:endnote>"));
        write(&inner, &multi, &settings, &rels);
        let reopened = crate::ingest_file(&file).unwrap();
        assert_eq!(
            reopened.translation_units().last().unwrap().original_text,
            "98. یادداشتِ پایان کتاب\n\nادامه و نیم‌فاصله\nسطرِ دوم"
        );
        let eight = story.replace(
            "</w:endnote>",
            &format!("{}</w:endnote>", continuation.repeat(7)),
        );
        write(&inner, &eight, &settings, &rels);
        assert!(crate::ingest_file(&file).is_ok());
        let nine = story.replace(
            "</w:endnote>",
            &format!("{}</w:endnote>", continuation.repeat(8)),
        );
        for unsupported in [
            nine,
            multi.replace(continuation, "<w:p/>"),
            multi.replace(
                continuation,
                "<w:p><w:r><w:endnoteRef/><w:t>Again</w:t></w:r></w:p>",
            ),
            multi.replace(
                continuation,
                "<w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>List</w:t></w:r></w:p>",
            ),
        ] {
            write(&inner, &unsupported, &settings, &rels);
            assert!(crate::ingest_file(&file).is_err());
        }
        let roman = props.replace("decimal", "lowerRoman");
        let misplaced = props.replace("decimal", "upperRoman");
        let too_large = roman.replace("98", "4000");
        for (local, global) in [
            (roman.clone(), misplaced),
            (roman.clone(), props.to_owned()),
            (too_large.clone(), too_large),
            (
                roman.replace(r#"<w:numFmt w:val="lowerRoman"/>"#, ""),
                roman,
            ),
        ] {
            write(
                &inner.replace(props, &local),
                &story,
                &settings.replace(props, &global),
                &rels,
            );
            assert!(crate::ingest_file(&file).is_err());
        }
        for (document, endnotes, conf, relationships) in [
            (
                inner.replace("docEnd", "sectEnd"),
                story.clone(),
                settings.clone(),
                rels.clone(),
            ),
            (
                inner.replace(mark, &format!("{mark}{mark}")),
                story.clone(),
                settings.clone(),
                rels.clone(),
            ),
            (
                inner.replace(&sect, &format!("{sect}{sect}")),
                story.clone(),
                settings.clone(),
                rels.clone(),
            ),
            (
                inner.replace("<w:sectPr>", "<w:sectPr><w:suppressEndnotes/>"),
                story.clone(),
                settings.clone(),
                rels.clone(),
            ),
            (
                inner.clone(),
                story.replace(
                    "</w:endnote>",
                    "<w:p><w:hyperlink><w:r><w:t>Unverified link</w:t></w:r></w:hyperlink></w:p></w:endnote>",
                ),
                settings.clone(),
                rels.clone(),
            ),
            (
                inner.clone(),
                story.clone(),
                settings.replace("98", "99"),
                rels.clone(),
            ),
            (
                inner.clone(),
                story.clone(),
                settings.clone(),
                rels.replace(r#"Target="endnotes.xml""#, r#"Target="../endnotes.xml""#),
            ),
        ] {
            write(&document, &endnotes, &conf, &relationships);
            let error = crate::ingest_file(&file).unwrap_err();
            assert!(error
                .to_string()
                .contains("Word endnotes in this generated copy cannot be read safely"));
        }
        // Literal mention and a foreign similarly named element cannot enroll a story.
        for replacement in [
            "<w:r><w:t>endnoteReference</w:t></w:r>",
            r#"<w:r><fake:endnoteReference xmlns:fake="urn:other" w:id="7"/></w:r>"#,
        ] {
            write(&inner.replace(mark, replacement), &story, &settings, &rels);
            let book = crate::ingest_file(&file).unwrap();
            assert_eq!(book.chapters.len(), 2);
            assert!(!book.translation_units().any(|p| p.source.docx_endnote));
        }
    }

    #[test]
    fn native_profile_reread_keeps_persian_labels_linked_body_order_and_soft_breaks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.docx");
        package(&file, XML, NOTES, &rels("footnotes.xml"), &types(), CORE);
        let book = crate::DocumentIngestor::default().ingest(&file).unwrap();
        assert_eq!(
            book.chapters
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            ["فصل یک", "فصل دو"]
        );
        let texts = book
            .translation_units()
            .map(|p| p.original_text.as_str())
            .collect::<Vec<_>>();
        let first = "فصل یادداشت: نیم‌فاصله & <3\tRTL\nسطر دوم";
        assert_eq!(texts, ["واژه ۳.", first, "عین متن[7]", "یادداشت دوم"]);
        let typed = book
            .translation_units()
            .filter(|p| p.source.docx_footnote)
            .map(|p| (p.source.resource.as_deref(), p.source.block_id.as_deref()))
            .collect::<Vec<_>>();
        assert_eq!(
            typed,
            [
                (Some(PART), Some("word-footnote-7")),
                (Some(PART), Some("word-footnote-2"))
            ]
        );
        assert!(crate::load_docx_file(&file).unwrap().text.contains(first));
        package(
            &file,
            XML,
            NOTES,
            &rels("footnotes.xml"),
            &types(),
            &CORE.replace("PLTEBookFootnotesV1", "Other"),
        );
        let legacy = crate::DocumentIngestor::default().ingest(&file).unwrap();
        assert_eq!(
            legacy
                .translation_units()
                .map(|p| p.original_text.as_str())
                .collect::<Vec<_>>(),
            ["واژه ۳.", "عین متن[7]"]
        );
    }

    #[test]
    fn generated_profile_rejects_an_ambiguous_or_incomplete_native_story() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.docx");
        let secure = rels("footnotes.xml");
        let mime = types();
        for (name, doc, notes, relationships, content_type) in [
            (
                "missing reference",
                XML.replace("w:id=\"2\"", "w:id=\"4\""),
                NOTES.to_owned(),
                secure.clone(),
                mime.clone(),
            ),
            (
                "duplicate reference",
                XML.replace("w:id=\"2\"", "w:id=\"7\""),
                NOTES.to_owned(),
                secure.clone(),
                mime.clone(),
            ),
            (
                "duplicate body",
                XML.to_owned(),
                NOTES.replace("w:id=\"2\"", "w:id=\"7\""),
                secure.clone(),
                mime.clone(),
            ),
            (
                "remote target",
                XML.to_owned(),
                NOTES.to_owned(),
                rels("https://example.invalid/footnotes.xml"),
                mime.clone(),
            ),
            (
                "external mode",
                XML.to_owned(),
                NOTES.to_owned(),
                secure.replace("Target=", "TargetMode=\"External\" Target="),
                mime.clone(),
            ),
            (
                "wrong content type",
                XML.to_owned(),
                NOTES.to_owned(),
                secure.clone(),
                mime.replace(MIME, "text/xml"),
            ),
            (
                "wrong namespace",
                XML.to_owned(),
                NOTES.replace(std::str::from_utf8(WORD).unwrap(), "urn:not-word"),
                secure.clone(),
                mime.clone(),
            ),
            (
                "DTD",
                XML.to_owned(),
                format!("<!DOCTYPE footnotes []>{NOTES}"),
                secure.clone(),
                mime.clone(),
            ),
            (
                "oversized note",
                XML.to_owned(),
                NOTES.replace("یادداشت دوم", &"x".repeat(MAX_PART)),
                secure.clone(),
                mime.clone(),
            ),
            (
                "split label",
                XML.replace("<w:t>[7]", "</w:r><w:r><w:t>[7]"),
                NOTES.to_owned(),
                secure.clone(),
                mime.clone(),
            ),
            (
                "unsupported note payload",
                XML.to_owned(),
                NOTES.replace("<w:tab/>", "<w:drawing/>"),
                secure,
                mime,
            ),
        ] {
            package(&file, &doc, &notes, &relationships, &content_type, CORE);
            assert!(
                matches!(
                    crate::DocumentIngestor::default().ingest(&file),
                    Err(crate::DocumentError::InvalidStructure(_))
                ),
                "{name}"
            );
            assert!(crate::load_docx_file(&file).is_err(), "{name}");
        }
    }
    #[test]
    fn complete_roman_regeneration_formats_and_rejects_noncanonical_spellings() {
        for format in [AutomaticFormat::LowerRoman, AutomaticFormat::UpperRoman] {
            for n in 1..=3999 {
                let canonical = format.label_at(n, 0).unwrap();
                assert!(AutomaticFormat::start_from_checked_label(&canonical) == Some((format, n)));
            }
        }
        for invalid in [
            "", "vI", "IIII", "IIX", "VIV", "MMMM", "Ⅳ", "0004", "۴", " 4",
        ] {
            assert!(AutomaticFormat::start_from_checked_label(invalid).is_none());
        }
    }

    #[test]
    fn bounded_roman_endnote_labels_cover_subtraction_and_overflow() {
        let lower = AutomaticSequence {
            start: 4,
            format: AutomaticFormat::LowerRoman,
            section_end: false,
            footnote_placement: None,
        };
        assert_eq!(lower.label(0).as_deref(), Some("iv"));
        assert_eq!(lower.label(5).as_deref(), Some("ix"));
        let upper = AutomaticSequence {
            start: 3999,
            format: AutomaticFormat::UpperRoman,
            section_end: false,
            footnote_placement: None,
        };
        assert_eq!(upper.label(0).as_deref(), Some("MMMCMXCIX"));
        assert_eq!(upper.label(1), None);
        let decimal = AutomaticSequence {
            start: 9999,
            format: AutomaticFormat::Decimal,
            section_end: false,
            footnote_placement: None,
        };
        assert_eq!(decimal.label(0).as_deref(), Some("9999"));
        assert_eq!(decimal.label(1), None);
    }

    #[test]
    fn automatic_note_labels_require_one_consistent_continuous_decimal_scope() {
        let props = r#"<w:footnotePr><w:numFmt w:val="decimal"/><w:numStart w:val="98"/><w:numRestart w:val="continuous"/></w:footnotePr>"#;
        let section = format!("<w:sectPr>{props}</w:sectPr>");
        let settings = format!(
            "<w:settings xmlns:w=\"{}\">{props}</w:settings>",
            std::str::from_utf8(WORD).unwrap()
        );
        let one = r#"<w:footnoteReference w:id="7" w:customMarkFollows="1"/><w:t>۳</w:t>"#;
        let two = r#"<w:footnoteReference w:id="2" w:customMarkFollows="1"/><w:t>[7]</w:t>"#;
        let doc = XML
            .replace(one, r#"<w:footnoteReference w:id="7"/>"#)
            .replace(two, r#"<w:footnoteReference w:id="2"/>"#)
            .replace("</w:body>", &format!("{section}</w:body>"));
        let labels = |map: BTreeMap<usize, Vec<Note>>| {
            map.into_values()
                .flatten()
                .map(|n| n.automatic_label.unwrap().1)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(map_note_xml(&doc, NOTES, Some(&settings)).unwrap()),
            ["98", "99"]
        );
        let resaved_settings = settings.replace(
            r#"<w:numRestart w:val="continuous"/>"#,
            r#"<w:footnote w:id="0"/><w:footnote w:id="1"/>"#,
        );
        let resaved_document = doc.replace(r#"<w:numRestart w:val="continuous"/>"#, "");
        assert_eq!(
            labels(map_note_xml(&resaved_document, NOTES, Some(&resaved_settings)).unwrap()),
            ["98", "99"]
        );

        use crate::models::DocxFootnotePlacement::{BeneathText, SectionEnd};
        let position = |xml: &str, value: &str| {
            xml.replace(
                "<w:footnotePr>",
                &format!(r#"<w:footnotePr><w:pos w:val="{value}"/>"#),
            )
        };
        for (value, expected) in [
            ("pageBottom", None),
            ("beneathText", Some(BeneathText)),
            ("sectEnd", Some(SectionEnd)),
        ] {
            let positioned_doc = position(&resaved_document, value);
            let positioned_settings = position(&resaved_settings, value);
            let actual = map_note_xml(&positioned_doc, NOTES, Some(&positioned_settings)).unwrap();
            assert!(actual
                .values()
                .flatten()
                .all(|n| n.footnote_placement == expected));
            assert_eq!(labels(actual), ["98", "99"]);
        }
        assert!(map_note_xml(
            &position(&resaved_document, "sectEnd"),
            NOTES,
            Some(&position(&resaved_settings, "beneathText")),
        )
        .is_none());
        assert!(map_note_xml(
            &position(&resaved_document, "docEnd"),
            NOTES,
            Some(&position(&resaved_settings, "docEnd")),
        )
        .is_none());
        assert!(map_note_xml(
            &position(&position(&resaved_document, "sectEnd"), "sectEnd"),
            NOTES,
            Some(&position(&resaved_settings, "sectEnd")),
        )
        .is_none());

        let implicit_start = |xml: &str| xml.replace(r#"<w:numStart w:val="98"/>"#, "");
        let default_doc = implicit_start(&resaved_document);
        let default_settings = implicit_start(&resaved_settings);
        assert_eq!(
            labels(map_note_xml(&default_doc, NOTES, Some(&default_settings)).unwrap()),
            ["1", "2"]
        );
        assert!(map_note_xml(&doc, NOTES, Some(&default_settings)).is_none());
        assert!(map_note_xml(
            &default_doc,
            NOTES,
            Some(&default_settings.replace(r#"<w:numFmt w:val="decimal"/>"#, "")),
        )
        .is_none());

        assert!(map_note_xml(&doc, NOTES, None).is_none());
        for independent in [
            settings.replace("continuous", "eachPage"),
            settings.replace("decimal", "decimalZero"),
            settings.replace("\"98\"", "\"99\""),
            settings.replace(props, &format!("{props}{props}")),
        ] {
            assert!(map_note_xml(&doc, NOTES, Some(&independent)).is_none());
        }
        for independent in [
            doc.replace("continuous", "eachSect"),
            doc.replace(&section, &format!("{section}{section}")),
            doc.replace(
                r#"<w:footnoteReference w:id="2"/>"#,
                r#"<w:footnoteReference w:id="2"/><w:t>99</w:t>"#,
            ),
            doc.replace(r#"<w:footnoteReference w:id="2"/>"#, two),
        ] {
            assert!(map_note_xml(&independent, NOTES, Some(&settings)).is_none());
        }
        for malformed_num in ["0", "00", "099", "۹۸", "٩٨", "10000", "9999"] {
            let local = doc.replace("\"98\"", &format!("\"{malformed_num}\""));
            let global = settings.replace("\"98\"", &format!("\"{malformed_num}\""));
            // With two references even a 9999 start overflows our profile.
            assert!(map_note_xml(&local, NOTES, Some(&global)).is_none());
        }
    }
}
