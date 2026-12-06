//! Bounded graph for in-flow Book notes, not a native Word story.
use super::native_notes::{parse_xml, Node, MAX_DOCUMENT, MAX_PART, WORD};
use crate::models::DocxLocalNoteAnchor;
use crate::InlineSpan;
use std::collections::{BTreeMap, BTreeSet};

type Span = (usize, usize);
const MAX_PAIRS: usize = 256;
const ENDNOTE: &str = "BookEndnote_";
const FOOTNOTE: &str = "BookSeparateNote_";
const ORIGIN: &str = "BookNoteOrigin_";

#[derive(Debug, PartialEq, Eq)]
struct Pair {
    citation_xml_offset: usize,
    target_xml_offset: usize,
    citation: Span,
    backlink: Span,
    endnote: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Graph {
    texts: BTreeMap<usize, String>,
    pairs: Vec<Pair>,
}

#[derive(Default)]
struct Visible {
    text: String,
    marks: BTreeMap<usize, usize>,
    links: BTreeMap<usize, Span>,
}

fn attr<'a>(n: &'a Node, k: &str) -> Option<&'a str> {
    n.attrs.get(k).map(String::as_str)
}

fn number(name: &str) -> Option<u32> {
    if name.is_empty()
        || name.len() > 4
        || name.starts_with('0')
        || !name.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    name.parse().ok()
}

fn run(nodes: &[Node], index: usize, v: &mut Visible) -> Option<()> {
    for &leaf in &nodes[index].children {
        let n = &nodes[leaf];
        match n.name.as_str() {
            "rPr" => {}
            "t" if n.children.is_empty() => v.text.push_str(&n.text),
            _ => return None,
        }
    }
    Some(())
}

fn leaf_mark(n: &Node) -> bool {
    n.children.is_empty()
        && !n.foreign_attrs
        && n.attrs.len() == if n.name == "bookmarkStart" { 2 } else { 1 }
        && attr(n, "id").is_some()
        && (n.name != "bookmarkStart" || attr(n, "name").is_some())
}

// External URLs do not become graph edges. A literal HTTPS run agreed by
// its exact package relationship can contribute only its visible text.
fn story_paragraph(
    nodes: &[Node],
    index: usize,
    urls: &BTreeMap<String, String>,
) -> Option<Visible> {
    let n = &nodes[index];
    let mut v = Visible::default();
    for &child in &n.children {
        let tag = &nodes[child];
        match tag.name.as_str() {
            "pPr" => {}
            "r" => run(nodes, child, &mut v)?,
            "bookmarkStart" | "bookmarkEnd" if leaf_mark(tag) => {
                v.marks.insert(child, v.text.len());
            }
            "hyperlink"
                if !tag.foreign_attrs
                    && attr(tag, "anchor").is_some()
                    && tag
                        .attrs
                        .keys()
                        .all(|k| matches!(k.as_str(), "anchor" | "history")) =>
            {
                let left = v.text.len();
                for &leaf in &tag.children {
                    let child = &nodes[leaf];
                    match child.name.as_str() {
                        "r" => run(nodes, leaf, &mut v)?,
                        "bookmarkStart" if leaf_mark(child) => {
                            v.marks.insert(leaf, v.text.len());
                        }
                        _ => return None,
                    }
                }
                let right = v.text.len();
                if left == right {
                    return None;
                }
                v.links.insert(child, (left, right));
            }
            "hyperlink"
                if tag.hyperlink_relationship_id.is_some()
                    && !tag.other_foreign_attrs
                    && tag.attrs.keys().all(|k| k == "history") =>
            {
                let exact = urls.get(tag.hyperlink_relationship_id.as_deref()?)?;
                let start = v.text.len();
                for &leaf in &tag.children {
                    if nodes[leaf].name != "r" {
                        return None;
                    }
                    run(nodes, leaf, &mut v)?;
                }
                if v.text.get(start..) != Some(exact.as_str()) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(v)
}

fn one<T: Copy>(values: Option<&Vec<T>>) -> Option<T> {
    let [single] = values?.as_slice() else {
        return None;
    };
    Some(*single)
}

fn trusted_label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 160 && s.trim()==s && !s.chars().any(|c| c.is_control() || matches!(c,'\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

fn external_targets(xml: &str) -> Option<BTreeMap<String, String>> {
    const RELS: &[u8] = b"http://schemas.openxmlformats.org/package/2006/relationships";
    const HYPERLINK: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
    let parts = parse_xml(xml, RELS, MAX_PART)?;
    let parent = parts.get(1)?;
    if parent.name != "Relationships" {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut urls = BTreeMap::new();
    for &i in &parent.children {
        let n = &parts[i];
        let id = attr(n, "Id")?;
        if n.name != "Relationship" || !n.children.is_empty() || !seen.insert(id) {
            return None;
        }
        let target = attr(n, "Target")?;
        if attr(n, "Type")? == HYPERLINK
            && attr(n, "TargetMode") == Some("External")
            && n.attrs.len() == 4
            && !n.foreign_attrs
            && !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && crate::export::checked_word_url(target).is_some()
        {
            urls.insert(id.to_owned(), target.to_owned());
        }
    }
    Some(urls)
}

#[cfg(test)]
fn read(xml: &str) -> Option<Graph> {
    read_with_external(xml, &BTreeMap::new())
}

fn read_with_external(xml: &str, urls: &BTreeMap<String, String>) -> Option<Graph> {
    let nodes = parse_xml(xml, WORD, MAX_DOCUMENT)?;
    let root = nodes.get(1)?;
    if root.name != "document" {
        return None;
    }
    let body = one(Some(
        &root
            .children
            .iter()
            .copied()
            .filter(|i| nodes[*i].name == "body")
            .collect(),
    ))?;
    let mut starts = BTreeMap::<&str, Vec<usize>>::new();
    let mut ends = BTreeMap::<&str, Vec<usize>>::new();
    let mut names = BTreeMap::<&str, Vec<usize>>::new();
    let mut inbound = BTreeMap::<&str, Vec<usize>>::new();
    for (i, n) in nodes.iter().enumerate() {
        match n.name.as_str() {
            "bookmarkStart" => {
                if let Some(id) = attr(n, "id") {
                    starts.entry(id).or_default().push(i);
                }
                if let Some(name) = attr(n, "name") {
                    names.entry(name).or_default().push(i);
                }
            }
            "bookmarkEnd" => {
                if let Some(id) = attr(n, "id") {
                    ends.entry(id).or_default().push(i);
                }
            }
            "hyperlink" => {
                if let Some(name) = attr(n, "anchor") {
                    inbound.entry(name).or_default().push(i);
                }
            }
            _ => {}
        }
    }
    let local_count = names
        .keys()
        .filter(|key| key.starts_with(ENDNOTE) || key.starts_with(FOOTNOTE))
        .count();
    if local_count == 0 {
        return Some(Graph::default());
    }
    if local_count > MAX_PAIRS {
        return None;
    }
    let mut paragraphs = BTreeMap::<usize, Visible>::new();
    // Only parse direct main-story paragraphs with potentially relevant anchors.
    let mut mark_places = BTreeMap::new();
    let mut link_places = BTreeMap::new();
    for &i in &nodes[body].children {
        if nodes[i].name != "p" {
            continue;
        }
        let n = &nodes[i];
        if !n
            .children
            .iter()
            .any(|j| matches!(nodes[*j].name.as_str(), "bookmarkStart" | "hyperlink"))
        {
            continue;
        }
        let Some(v) = story_paragraph(&nodes, i, urls) else {
            continue;
        };
        for id in v.marks.keys() {
            mark_places.insert(*id, i);
        }
        for id in v.links.keys() {
            link_places.insert(*id, i);
        }
        paragraphs.insert(i, v);
    }
    let mark = |name: &str| {
        let s = one(names.get(name))?;
        let id = attr(&nodes[s], "id")?;
        if one(starts.get(id))? != s {
            return None;
        }
        let e = one(ends.get(id))?;
        let p = *mark_places.get(&s)?;
        if *mark_places.get(&e)? != p || s >= e {
            return None;
        }
        let refp = paragraphs.get(&p)?;
        let a = *refp.marks.get(&s)?;
        let b = *refp.marks.get(&e)?;
        (a < b).then_some((p, (a, b)))
    };
    let link = |name: &str| {
        let i = one(inbound.get(name))?;
        let p = *link_places.get(&i)?;
        let v = paragraphs.get(&p)?;
        let &s = v.links.get(&i)?;
        Some((p, s, v.text.get(s.0..s.1)?))
    };
    let mut out = Graph::default();
    let mut bodies = BTreeSet::new();
    let mut taken = BTreeSet::<(usize, Span)>::new();
    for &name in names.keys() {
        let (ord, endnote) = if let Some(s) = name.strip_prefix(ENDNOTE) {
            (s, true)
        } else if let Some(s) = name.strip_prefix(FOOTNOTE) {
            (s, false)
        } else {
            continue;
        };
        let origin = format!("{ORIGIN}{}", number(ord)?.checked_add(1)?);
        let (dest, whole) = mark(name)?;
        let (source, cite) = mark(&origin)?;
        let (actual_source, actual_cite, label) = link(name)?;
        let (actual_dest, back, back_label) = link(&origin)?;
        let target_text = &paragraphs[&dest].text;
        if source != actual_source
            || dest != actual_dest
            || source >= dest
            || cite != actual_cite
            || whole != (0, target_text.len())
            || back.1 > whole.1
            || number(label).is_none()
            || !trusted_label(back_label)
            || !taken.insert((source, cite))
            || !taken.insert((dest, back))
            || !bodies.insert(dest)
        {
            return None;
        }
        out.pairs.push(Pair {
            citation_xml_offset: nodes[source].offset,
            target_xml_offset: nodes[dest].offset,
            citation: cite,
            backlink: back,
            endnote,
        });
    }
    if out.pairs.iter().any(|pair| {
        bodies
            .iter()
            .any(|&i| nodes[i].offset == pair.citation_xml_offset)
    }) {
        return None;
    }
    out.pairs
        .sort_by_key(|x| (x.citation_xml_offset, x.citation));
    let needed = out
        .pairs
        .iter()
        .flat_map(|p| [p.citation_xml_offset, p.target_xml_offset])
        .collect::<BTreeSet<_>>();
    out.texts = paragraphs
        .into_iter()
        .filter_map(|(i, v)| {
            needed
                .contains(&nodes[i].offset)
                .then_some((nodes[i].offset, v.text))
        })
        .collect();
    Some(out)
}

#[test]
fn actual_office_resaves_and_controls() {
    // Produced by exact frontier and real LibreOffice Writer. This research
    // test is not part of product dispatch or a permanent fixture dependency.
    let Some(root) = std::env::var_os("PLTE_WORD_GRAPH_FIXTURES") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    for route in ["original", "direct", "through"] {
        for variant in ["plain", "contents"] {
            use std::io::Read;
            let file =
                std::fs::File::open(root.join(route).join(format!("{variant}.docx"))).unwrap();
            let mut z = zip::ZipArchive::new(file).unwrap();
            let mut xml = String::new();
            z.by_name("word/document.xml")
                .unwrap()
                .read_to_string(&mut xml)
                .unwrap();
            let graph =
                read(&xml).unwrap_or_else(|| panic!("{route}/{variant}: strict graph declined"));
            assert_eq!(graph.pairs.len(), 1, "{route}/{variant}");
            let k = &graph.pairs[0];
            let citation_text = &graph.texts[&k.citation_xml_offset];
            let target_text = &graph.texts[&k.target_xml_offset];
            assert_eq!(&citation_text[k.citation.0..k.citation.1], "1");
            assert_eq!(&target_text[k.backlink.0..k.backlink.1], "بازگشت");
            assert!(k.endnote);
            assert!(citation_text.contains("کنارِ بندر"));
            assert!(target_text.contains("یادداشت پایان کتاب"));
            for (from, to) in [
                (
                    "w:anchor=\"BookEndnote_3\"",
                    "r:id=\"rIdOther\" w:anchor=\"BookEndnote_3\"",
                ),
                (
                    "w:anchor=\"BookNoteOrigin_4\"",
                    "w:anchor=\"BookNoteOrigin_99\"",
                ),
                (
                    "w:name=\"BookNoteOrigin_4\"",
                    "w:name=\"BookNoteOrigin_99\"",
                ),
                (
                    "w:anchor=\"BookEndnote_3\"",
                    "w:anchor=\"BookEndnote_3\" w:docLocation=\"other\"",
                ),
                (
                    "w:anchor=\"BookEndnote_3\"",
                    "w:anchor=\"BookEndnote_3\" id=\"bad\"",
                ),
            ] {
                assert!(xml.contains(from));
                assert_eq!(
                    read(&xml.replacen(from, to, 1)),
                    None,
                    "{route}/{variant}/{to}"
                );
            }
            eprintln!("{route}/{variant}: exact reciprocal spans; five refused controls");
        }
    }
}

/// A provider-facing marker is not a link until checked against exact
/// source authority. It is not safe to rediscover a note by displayed text.
#[derive(Clone, Copy)]
struct Anchor<'a> {
    id: u16,
    immutable_label: Option<&'a str>,
}

fn token(tail: &str) -> Option<(u8, u16, usize)> {
    let (kind, body) = if let Some(t) = tail.strip_prefix("</m") {
        (b'c', t)
    } else {
        (b'o', tail.strip_prefix("<m")?)
    };
    let end = body.find('>')?;
    let id = u16::try_from(number(&body[..end])?).ok()?;
    Some((kind, id, tail.len() - body.len() + end + 1))
}

fn publication_marker_candidate(tail: &str) -> bool {
    ["<m", "</m", "<r", "</r"].iter().any(|prefix| {
        tail.strip_prefix(prefix)
            .and_then(|s| s.as_bytes().first())
            .is_some_and(u8::is_ascii_digit)
    })
}

fn encode(text: &str, anchors: &[(Span, Anchor<'_>)]) -> Option<String> {
    if text
        .match_indices('<')
        .any(|(i, _)| publication_marker_candidate(&text[i..]))
    {
        return None;
    }
    let mut ids = BTreeSet::new();
    let mut cursor = 0;
    let mut result = String::new();
    for &((start, end), a) in anchors {
        if a.id == 0 || a.id > 9999 || !ids.insert(a.id) || start < cursor || start >= end {
            return None;
        }
        let label = text.get(start..end)?;
        if !trusted_label(label)
            || label.contains(['<', '>'])
            || a.immutable_label.is_some_and(|s| label != s)
        {
            return None;
        }
        result.push_str(text.get(cursor..start)?);
        use std::fmt::Write as _;
        write!(&mut result, "<m{}>{label}</m{}>", a.id, a.id).ok()?;
        cursor = end;
    }
    result.push_str(text.get(cursor..)?);
    Some(result)
}

fn project(text: &str, anchors: &[Anchor<'_>]) -> Option<(String, BTreeMap<u16, Span>)> {
    let mut expected = BTreeMap::new();
    for a in anchors {
        if expected.insert(a.id, a.immutable_label).is_some() {
            return None;
        }
    }
    let mut visible = String::with_capacity(text.len());
    let mut spans = BTreeMap::new();
    let mut cursor = 0;
    let mut opening = None;
    for (i, _) in text.match_indices('<') {
        let tail = &text[i..];
        if !publication_marker_candidate(tail) {
            continue;
        }
        let (kind, id, len) = token(tail)?;
        visible.push_str(text.get(cursor..i)?);
        cursor = i + len;
        if kind == b'o' {
            if opening.replace((id, visible.len())).is_some()
                || !expected.contains_key(&id)
                || spans.contains_key(&id)
            {
                return None;
            }
        } else {
            let (opened, start) = opening.take()?;
            if opened != id {
                return None;
            }
            let label = &visible[start..];
            if !trusted_label(label)
                || label.contains(['<', '>'])
                || expected[&id].is_some_and(|n| n != label)
            {
                return None;
            }
            spans.insert(id, (start, visible.len()));
        }
    }
    if opening.is_some() || spans.len() != expected.len() {
        return None;
    }
    visible.push_str(text.get(cursor..)?);
    Some((visible, spans))
}

pub(super) struct MarkedParagraph {
    pub visible: String,
    pub marked: String,
    pub anchors: Vec<DocxLocalNoteAnchor>,
}

pub(super) fn verified_paragraphs(
    xml: &str,
    relationships: &str,
) -> Option<BTreeMap<usize, MarkedParagraph>> {
    let graph = read_with_external(xml, &external_targets(relationships)?)?;
    let mut paragraphs = BTreeMap::<usize, Vec<(Span, DocxLocalNoteAnchor)>>::new();
    for (i, pair) in graph.pairs.iter().enumerate() {
        let id = u16::try_from(i + 1).ok()?;
        let label = graph
            .texts
            .get(&pair.citation_xml_offset)?
            .get(pair.citation.0..pair.citation.1)?;
        paragraphs
            .entry(pair.citation_xml_offset)
            .or_default()
            .push((
                pair.citation,
                DocxLocalNoteAnchor {
                    id,
                    citation_label: Some(label.to_owned()),
                    endnote: pair.endnote,
                },
            ));
        paragraphs.entry(pair.target_xml_offset).or_default().push((
            pair.backlink,
            DocxLocalNoteAnchor {
                id,
                citation_label: None,
                endnote: pair.endnote,
            },
        ));
    }
    paragraphs
        .into_iter()
        .map(|(offset, mut a)| {
            a.sort_by_key(|(span, _)| *span);
            let visible = graph.texts.get(&offset)?.clone();
            let refs = a
                .iter()
                .map(|(span, k)| {
                    (
                        *span,
                        Anchor {
                            id: k.id,
                            immutable_label: k.citation_label.as_deref(),
                        },
                    )
                })
                .collect::<Vec<_>>();
            let marked = encode(&visible, &refs)?;
            Some((
                offset,
                MarkedParagraph {
                    visible,
                    marked,
                    anchors: a.into_iter().map(|(_, a)| a).collect(),
                },
            ))
        })
        .collect()
}

pub(crate) fn supports_written_profile(xml: &str, relationships: &str) -> bool {
    let Some(mut links) = verified_paragraphs(xml, relationships).filter(|p| !p.is_empty()) else {
        return false;
    };
    for paragraph in super::collect_elements(xml, "w:p") {
        let offset = paragraph.as_ptr() as usize - xml.as_ptr() as usize;
        if let Some(expected) = links.remove(&offset) {
            if super::extract_docx_text_with_profile(paragraph, false) != expected.visible {
                return false;
            }
        }
    }
    links.is_empty()
}

pub fn project_docx_local_note_markers(
    text: &str,
    anchors: &[DocxLocalNoteAnchor],
) -> Option<(String, BTreeMap<u16, InlineSpan>)> {
    let refs = anchors
        .iter()
        .map(|a| Anchor {
            id: a.id,
            immutable_label: a.citation_label.as_deref(),
        })
        .collect::<Vec<_>>();
    let (visible, spans) = project(text, &refs)?;
    Some((
        visible,
        spans
            .into_iter()
            .map(|(id, (start, end))| (id, InlineSpan { start, end }))
            .collect(),
    ))
}

#[test]
fn edit_keeps_exact_address_when_text_contains_same_labels() {
    let p = "شماره 1 کنارِ بندر 1 و جای دیگر.";
    let pos = p.rfind('1').unwrap();
    let cite = Anchor {
        id: 2,
        immutable_label: Some("1"),
    };
    let marked = encode(p, &[((pos, pos + 1), cite)]).unwrap();
    assert_eq!(marked, "شماره 1 کنارِ بندر <m2>1</m2> و جای دیگر.");
    let changed = "۱ در مقدمه بود. کنارِ بندرِ روشن، <m2>1</m2> را دیدم و دوباره 1 آمد.";
    let (v, spans) = project(changed, &[cite]).unwrap();
    let (a, b) = spans[&2];
    assert_eq!(&v[a..b], "1");
    assert_ne!(a, v.rfind('1').unwrap());
    assert_eq!(
        v,
        "۱ در مقدمه بود. کنارِ بندرِ روشن، 1 را دیدم و دوباره 1 آمد."
    );
    for bad in [
        "شماره 1 کنار بندر",
        "شماره <m2>۲</m2>",
        "شماره <m2>2</m2>",
        "شماره <m2>1</m2><m2>1</m2>",
        "شماره <m2><m3>1</m3></m2>",
        "شماره <m2>1</m2><r3/>",
        "شماره <m02>1</m02>",
        "شماره <m2>1</m3>",
    ] {
        assert!(project(bad, &[cite]).is_none(), "{bad}")
    }
    let back = Anchor {
        id: 3,
        immutable_label: None,
    };
    let p = "یادداشتِ ویرایش‌شده. <m3>بازگشت به بخش اول</m3> یا بازگشت.";
    let (v, spans) = project(p, &[back]).unwrap();
    assert_eq!(&v[spans[&3].0..spans[&3].1], "بازگشت به بخش اول");
    assert!(project("پایان. <m3> </m3>", &[back]).is_none());
    assert!(project("پایان. <m3>بازگشت\u{202e}</m3>", &[back]).is_none());
    assert!(encode("متن <m2> عادی", &[]).is_none());
    assert_eq!(encode("متن < 5 و > 1", &[]).unwrap(), "متن < 5 و > 1");
}

#[test]
fn external_literal_text_never_enters_anchor_identity() {
    const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdUrl" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/proof?x=1&amp;y=2" TargetMode="External"/></Relationships>"#;
    const XML: &str = r#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:hyperlink r:id="rIdUrl"><w:r><w:t>https://example.invalid/proof?x=1&amp;y=2</w:t></w:r></w:hyperlink></w:p>"#;
    let urls = external_targets(RELS).unwrap();
    let nodes = parse_xml(XML, WORD, MAX_DOCUMENT).unwrap();
    let visible = story_paragraph(&nodes, 1, &urls).unwrap();
    assert_eq!(visible.text, "https://example.invalid/proof?x=1&y=2");
    assert!(visible.links.is_empty() && visible.marks.is_empty());
    assert!(story_paragraph(
        &nodes,
        1,
        &external_targets(&RELS.replace("proof?", "other?")).unwrap()
    )
    .is_none());
    assert!(story_paragraph(
        &nodes,
        1,
        &external_targets(&RELS.replace("https:", "http:")).unwrap()
    )
    .is_none());
    let blended = XML.replace(
        r#"r:id="rIdUrl""#,
        r#"r:id="rIdUrl" w:anchor="BookEndnote_3""#,
    );
    assert!(story_paragraph(&parse_xml(&blended, WORD, MAX_DOCUMENT).unwrap(), 1, &urls).is_none());
    let rogue = XML.replace(r#"r:id="rIdUrl""#, r#"r:id="rIdUrl" r:something="bad""#);
    assert!(story_paragraph(&parse_xml(&rogue, WORD, MAX_DOCUMENT).unwrap(), 1, &urls).is_none());
    let duplicated = RELS.replace(
        "</Relationships>",
        r#"<Relationship Id="rIdUrl" Type="other" Target="another.xml"/></Relationships>"#,
    );
    assert!(external_targets(&duplicated).is_none());
}
