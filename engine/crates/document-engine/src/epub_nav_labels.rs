//! Update only checked EPUB 3 TOC labels for manually edited chapters.
//! Original hrefs, hierarchy, custom labels, formatting and other navs are
//! never changed. A heading fragment must survive in the source and rebuilt archive.
use bookforge_core::ir::{BlockKind, Book};
use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, ResolveResult},
    NsReader, XmlVersion,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use zip::ZipArchive;

const XHTML: &[u8] = b"http://www.w3.org/1999/xhtml";
const EPUB: &[u8] = b"http://www.idpf.org/2007/ops";

struct Label {
    previous: String,
    new: String,
    heading_path: Vec<usize>,
}

pub(super) struct NavLabelPatch {
    docs: BTreeSet<String>,
    labels: BTreeMap<String, Label>,
    fragments: BTreeMap<String, String>,
}

impl NavLabelPatch {
    pub(super) fn from_book(
        book: &Book,
        translations: &BTreeMap<String, String>,
        revised_headings: &[String],
    ) -> Self {
        let docs = book
            .manifest
            .iter()
            .filter(|item| {
                item.media_type == "application/xhtml+xml"
                    && item.properties.iter().any(|prop| prop == "nav")
            })
            .filter_map(|item| local_path(&book.id.0, &item.href))
            .collect::<BTreeSet<_>>();
        let mut labels = BTreeMap::new();
        if !docs.is_empty() && !revised_headings.is_empty() {
            let headings: BTreeSet<_> = revised_headings.iter().map(String::as_str).collect();
            let blocks: BTreeMap<_, _> = book
                .blocks
                .iter()
                .map(|block| (block.id.0.as_str(), block))
                .collect();
            let mut seen = BTreeSet::new();
            for section in book
                .sections
                .iter()
                .filter(|section| section.spine_index < book.spine.len())
            {
                // A repeated spine resource does not identify a unique chapter.
                if !seen.insert(&section.href) {
                    labels.remove(&section.href);
                    continue;
                }
                // BookForge also extracts HTML head/title as a Paragraph.
                // Match the first actual heading, not that metadata text.
                let Some(block) = section
                    .block_ids
                    .iter()
                    .filter_map(|id| blocks.get(id.0.as_str()))
                    .find(|block| matches!(block.kind, BlockKind::Heading(_)))
                else {
                    continue;
                };
                let id = block.id.0.as_str();
                let Some(new) = translations.get(id).filter(|_| headings.contains(id)) else {
                    continue;
                };
                let source = block
                    .text_runs
                    .iter()
                    .map(|run| run.text.as_str())
                    .collect::<String>();
                let Some(previous) = crate::visible_epub_publication_text(&source, &source) else {
                    continue;
                };
                let Some(new) = crate::visible_epub_publication_text(&source, new) else {
                    continue;
                };
                let previous = normalized(&previous);
                let new = new.trim();
                if !previous.is_empty() && !new.is_empty() && previous != new {
                    labels.insert(
                        section.href.clone(),
                        Label {
                            previous,
                            new: new.into(),
                            heading_path: block.dom_path.0.clone(),
                        },
                    );
                }
            }
        }
        Self {
            docs,
            labels,
            fragments: BTreeMap::new(),
        }
    }

    /// The optional fragment enhancement never disables existing root-label
    /// handling. Only an unambiguous heading in both archive copies qualifies.
    pub(super) fn qualify_fragments(&mut self, source: &Path, rebuilt: &Path) {
        if self.is_empty() {
            return;
        }
        let open = |path| ZipArchive::new(File::open(path).ok()?).ok();
        let (Some(mut source), Some(mut rebuilt)) = (open(source), open(rebuilt)) else {
            return;
        };
        let mut targets = BTreeSet::new();
        for doc in &self.docs {
            if let Some(xml) = archive_xhtml(&mut rebuilt, doc) {
                fragment_targets(doc, &xml, &mut targets);
            }
        }
        for (path, label) in self
            .labels
            .iter()
            .filter(|(path, _)| targets.contains(*path))
        {
            let from = archive_xhtml(&mut source, path)
                .and_then(|xml| plain_heading_fragment(&xml, &label.heading_path, &label.previous));
            let Some(fragment) = from else { continue };
            let to = archive_xhtml(&mut rebuilt, path)
                .and_then(|xml| plain_heading_fragment(&xml, &label.heading_path, &label.new));
            if to.as_ref() == Some(&fragment) {
                self.fragments.insert(path.clone(), fragment);
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.docs.is_empty() || self.labels.is_empty()
    }

    pub(super) fn contains(&self, path: &str) -> bool {
        !self.labels.is_empty() && self.docs.contains(path)
    }

    pub(super) fn rewrite(
        &self,
        path: &str,
        xml: &str,
    ) -> Result<Option<String>, crate::DocumentError> {
        patch_toc(xml, path, &self.labels, &self.fragments)
    }
}

const MAX_HEADING_XHTML_BYTES: u64 = 4 * 1024 * 1024;

fn archive_xhtml(archive: &mut ZipArchive<File>, path: &str) -> Option<String> {
    let entry = archive.by_name(path).ok()?;
    if entry.size() > MAX_HEADING_XHTML_BYTES {
        return None;
    }
    let mut xml = String::new();
    entry
        .take(MAX_HEADING_XHTML_BYTES + 1)
        .read_to_string(&mut xml)
        .ok()?;
    (xml.len() as u64 <= MAX_HEADING_XHTML_BYTES).then_some(xml)
}

// A cheap candidate pass avoids opening chapter assets in books whose TOC
// only uses document-root links. The actual rewriter still checks EPUB TOC
// ancestry, plain label text, exact fragment identity and unchanged href.
fn fragment_targets(path: &str, xml: &str, targets: &mut BTreeSet<String>) {
    let mut reader = NsReader::from_str(xml);
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(ref event) => {
                let (ns, name) = reader.resolver().resolve_element(event.name());
                if !matches!(ns, ResolveResult::Bound(Namespace(XHTML))) || name.as_ref() != b"a" {
                    continue;
                }
                let Ok(Some(href)) = event.try_get_attribute("href") else {
                    continue;
                };
                let Ok(href) = href.normalized_value(XmlVersion::Implicit1_0) else {
                    continue;
                };
                if let Some((doc, frag)) = href.split_once('#') {
                    if bare_fragment(frag) {
                        if let Some(doc) = local_path(path, doc) {
                            targets.insert(doc);
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
}

fn bare_fragment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Follow the exact BookForge element path (including empty sibling elements).
/// The plain-text and identical-ID checks also rule out path drift from note
/// normalization or reconstruction. Do not select by displayed label alone.
fn plain_heading_fragment(xml: &str, path: &[usize], text: &str) -> Option<String> {
    let mut reader = NsReader::from_str(xml);
    let mut stack: Vec<(usize, usize)> = Vec::new(); // (index, next child index)
    let mut ids = BTreeMap::<String, usize>::new();
    let mut active: Option<(String, String)> = None;
    let mut found = None;
    loop {
        let event = reader.read_event().ok()?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                if active.is_some() {
                    return None; // A rich heading stays out of the fragment enhancement.
                }
                let index = stack.last_mut().map_or(0, |(_, next)| {
                    let old = *next;
                    *next += 1;
                    old
                });
                let (ns, name) = reader.resolver().resolve_element(e.name());
                let xhtml = matches!(ns, ResolveResult::Bound(Namespace(XHTML)));
                if xhtml && name.as_ref() == b"base" {
                    return None;
                }
                let mut id = None;
                for attr in e.attributes() {
                    let attr = attr.ok()?;
                    match attr.key.as_ref() {
                        b"xml:base" => return None,
                        b"id" | b"xml:id" => {
                            let value = attr.normalized_value(XmlVersion::Implicit1_0).ok()?;
                            if bare_fragment(&value) {
                                *ids.entry(value.to_string()).or_default() += 1;
                                if attr.key.as_ref() == b"id" {
                                    id = Some(value.into_owned());
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if matches!(event, Event::Start(_)) {
                    stack.push((index, 0));
                    if xhtml
                        && matches!(name.as_ref(), b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6")
                        && stack.iter().map(|(i, _)| i).eq(path)
                    {
                        if found.is_some() {
                            return None;
                        }
                        active = Some((id?, String::new()));
                    }
                }
            }
            Event::Text(t) => {
                if let Some((_, content)) = &mut active {
                    content.push_str(&t.html_content().ok()?);
                }
            }
            Event::GeneralRef(reference) => {
                if let Some((_, content)) = &mut active {
                    let entity = format!("&{};", reference.decode().ok()?);
                    content.push_str(&quick_xml::escape::unescape(&entity).ok()?);
                }
            }
            Event::End(_) => {
                stack.pop()?;
                if let Some((id, content)) = active.take() {
                    if normalized(&content) != normalized(text) {
                        return None;
                    }
                    found = Some(id);
                }
            }
            Event::Eof => break,
            Event::DocType(_) => return None,
            _ if active.is_some() => return None,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return None;
    }
    let id = found?;
    (ids.get(&id) == Some(&1)).then_some(id)
}

fn target_document(path: &str, href: &str, fragments: &BTreeMap<String, String>) -> Option<String> {
    let Some((resource, fragment)) = href.split_once('#') else {
        return local_path(path, href);
    };
    if !bare_fragment(fragment) {
        return None;
    }
    let target = local_path(path, resource)?;
    (fragments.get(&target).is_some_and(|id| id == fragment)).then_some(target)
}

fn normalized(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A conservative relative path within the EPUB archive. Fragments, query
/// parameters, percent escapes, schemes and base changes are not guessed.
fn local_path(from_file: &str, href: &str) -> Option<String> {
    if href.is_empty()
        || href.starts_with('/')
        || href.ends_with('/')
        || href.chars().any(|ch| {
            ch.is_control() || ch.is_whitespace() || matches!(ch, ':' | '?' | '#' | '%' | '\\')
        })
    {
        return None;
    }
    let mut parts = from_file
        .rsplit_once('/')
        .map_or_else(Vec::new, |(parent, _)| parent.split('/').collect());
    for part in href.split('/') {
        match part {
            "" => return None,
            "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

struct Candidate<'a> {
    depth: usize,
    label: &'a Label,
    text: Option<Range<usize>>,
    simple: bool,
}

fn xml_error(error: impl std::fmt::Display) -> crate::DocumentError {
    crate::DocumentError::ParsingFailure(format!("invalid EPUB navigation XML: {error}"))
}

fn epub_toc(
    reader: &NsReader<&[u8]>,
    element: &BytesStart<'_>,
) -> Result<bool, crate::DocumentError> {
    for attribute in element.attributes() {
        let a = attribute.map_err(xml_error)?;
        let (ns, name) = reader.resolver().resolve_attribute(a.key);
        if matches!(ns, ResolveResult::Bound(Namespace(EPUB))) && name.as_ref() == b"type" {
            return Ok(a
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(xml_error)?
                .split_ascii_whitespace()
                .any(|word| word == "toc"));
        }
    }
    Ok(false)
}

fn patch_toc(
    xml: &str,
    path: &str,
    labels: &BTreeMap<String, Label>,
    fragments: &BTreeMap<String, String>,
) -> Result<Option<String>, crate::DocumentError> {
    let mut reader = NsReader::from_str(xml);
    let mut depth = 0usize;
    let mut nav = Vec::new();
    let mut anchor: Option<Candidate<'_>> = None;
    let mut edits = Vec::new();

    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(xml_error)?;
        let end = reader.buffer_position() as usize;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let (ns, name) = reader.resolver().resolve_element(e.name());
                let xhtml = matches!(ns, ResolveResult::Bound(Namespace(XHTML)));
                // Either can change the interpretation of a relative href.
                if (xhtml && name.as_ref() == b"base")
                    || e.attributes()
                        .any(|a| a.is_ok_and(|a| a.key.as_ref() == b"xml:base"))
                {
                    return Ok(None);
                }
                if let Some(active) = &mut anchor {
                    active.simple = false;
                }
                if matches!(event, Event::Empty(_)) {
                    continue;
                }
                depth += 1;
                if xhtml && name.as_ref() == b"nav" {
                    nav.push((depth, epub_toc(&reader, e)?));
                } else if xhtml
                    && name.as_ref() == b"a"
                    && anchor.is_none()
                    && nav.last().is_some_and(|(_, toc)| *toc)
                {
                    let href = e.try_get_attribute("href").map_err(xml_error)?;
                    if let Some(href) = href {
                        let decoded = href
                            .normalized_value(XmlVersion::Implicit1_0)
                            .map_err(xml_error)?;
                        if let Some(label) = target_document(path, decoded.as_ref(), fragments)
                            .and_then(|target| labels.get(&target))
                        {
                            anchor = Some(Candidate {
                                depth,
                                label,
                                text: None,
                                simple: true,
                            });
                        }
                    }
                }
            }
            Event::Text(_) => {
                if let Some(active) = &mut anchor {
                    if depth == active.depth && active.text.is_none() {
                        active.text = Some(start..end);
                    } else {
                        active.simple = false;
                    }
                }
            }
            Event::End(_) => {
                if anchor.as_ref().is_some_and(|a| a.depth == depth) {
                    if let Some(a) = anchor.take().filter(|a| a.simple) {
                        if let Some(range) = a.text {
                            let Some(old) = xml.get(range.clone()) else {
                                return Err(xml_error("non-UTF-8 label boundary"));
                            };
                            if normalized(old) == a.label.previous {
                                let lead = old.len() - old.trim_start().len();
                                let trail = old.trim_end().len();
                                edits.push((range.start + lead..range.start + trail, &a.label.new));
                            }
                        }
                    }
                }
                if nav.last().is_some_and(|(level, _)| *level == depth) {
                    nav.pop();
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            // Comments, CDATA and GeneralRef disqualify an anchor. Never
            // flatten markup or rewrite characteristics beyond its label.
            _ => {
                if let Some(active) = &mut anchor {
                    active.simple = false;
                }
            }
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let mut output = String::new();
    let mut index = 0;
    for (range, title) in edits {
        output.push_str(&xml[index..range.start]);
        output.push_str(&quick_xml::escape::escape(title));
        index = range.end;
    }
    output.push_str(&xml[index..]);
    Ok(Some(output))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_fragment_requires_exact_heading_path_unique_id_plain_text_and_stable_name() {
        let doc = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><section><br/><h1 id="chapter-one">Chapter one</h1><h2 id="sub">Chapter one</h2></section></body></html>"#;
        let path = &[0, 0, 0, 1];
        assert_eq!(
            plain_heading_fragment(doc, path, "Chapter one").as_deref(),
            Some("chapter-one")
        );
        assert_eq!(
            plain_heading_fragment(doc, &[0, 0, 0, 0], "Chapter one"),
            None
        );
        assert_eq!(plain_heading_fragment(doc, path, "Already changed"), None);
        let duplicate = doc.replace(r#"id="sub""#, r#"id="chapter-one""#);
        assert_eq!(
            plain_heading_fragment(&duplicate, path, "Chapter one"),
            None
        );
        let marked = doc.replace(">Chapter one</h1>", "><em>Chapter one</em></h1>");
        assert_eq!(plain_heading_fragment(&marked, path, "Chapter one"), None);
        let escaped = doc.replace(">Chapter one</h1>", ">فصل &amp; روشن</h1>");
        assert_eq!(
            plain_heading_fragment(&escaped, path, "فصل & روشن").as_deref(),
            Some("chapter-one")
        );
        let fragments =
            BTreeMap::from([("EPUB/chapter.xhtml".to_string(), "chapter-one".to_string())]);
        assert_eq!(
            target_document("EPUB/nav.xhtml", "chapter.xhtml#chapter-one", &fragments).as_deref(),
            Some("EPUB/chapter.xhtml")
        );
        for mismatch in [
            "chapter.xhtml#sub",
            "chapter.xhtml#chapter%2Done",
            "chapter.xhtml#chapter-one#sub",
            "chapter.xhtml?x#chapter-one",
            "#chapter-one",
        ] {
            assert!(target_document("EPUB/nav.xhtml", mismatch, &fragments).is_none());
        }
    }

    #[test]
    fn only_a_plain_matching_toc_label_for_a_local_document_root_is_rewritten() {
        let input = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:e="http://www.idpf.org/2007/ops">
<nav e:type="toc"><ol>
<li><a href="../Text/chapter.xhtml"> Chapter one </a></li>
<li><a href="../Text/chapter.xhtml">Custom short name</a></li>
<li><a href="../Text/chapter.xhtml#sub">Chapter one</a></li>
<li><a href="../Text/chapter.xhtml"><em>Chapter one</em></a></li>
<li><a href="https://example.test/Chapter.xhtml">Chapter one</a></li>
</ol></nav>
<nav e:type="landmarks"><a href="../Text/chapter.xhtml">Chapter one</a></nav>
</html>"#;
        let labels = BTreeMap::from([(
            "EPUB/Text/chapter.xhtml".to_string(),
            Label {
                previous: "Chapter one".into(),
                new: "فصل & روشن".into(),
                heading_path: Vec::new(),
            },
        )]);
        let actual = patch_toc(
            input,
            "EPUB/Navigation/nav.xhtml",
            &labels,
            &BTreeMap::new(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            actual,
            input.replacen(" Chapter one ", " فصل &amp; روشن ", 1)
        );
        assert!(patch_toc(
            &input.replace(
                "<nav e:type=\"toc\">",
                "<nav e:type=\"toc\" xml:base=\"elsewhere/\">"
            ),
            "EPUB/Navigation/nav.xhtml",
            &labels,
            &BTreeMap::new(),
        )
        .unwrap()
        .is_none());
        assert_eq!(local_path("EPUB/nav.xhtml", "../../chapter.xhtml"), None);
        assert_eq!(
            local_path("EPUB/nav.xhtml", "Text%20here/chapter.xhtml"),
            None
        );
    }
}
