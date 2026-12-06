use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::escape_xml;
use crate::{BookBlock, BookIr, DocumentError, InlineRun, ProtectedKind, RunProtection};

pub(super) struct Bookmark {
    pub id: u32,
    pub name: String,
}

pub(super) struct DocxNavigation<'a> {
    bookmarks: BTreeMap<&'a str, Bookmark>,
    links: BTreeMap<&'a str, String>,
}

impl<'a> DocxNavigation<'a> {
    pub fn from_book(book: &'a BookIr) -> Result<Self, DocumentError> {
        let mut navigation = Self {
            bookmarks: BTreeMap::new(),
            links: BTreeMap::new(),
        };
        let mut names = BTreeSet::new();
        for block in &book.blocks {
            let runs = match block {
                BookBlock::ChapterHeading(heading) => {
                    let name = bookmark_name(&heading.id);
                    if !names.insert(name.clone()) {
                        return Err(DocumentError::InvalidStructure(
                            "two book headings map to the same Word bookmark".into(),
                        ));
                    }
                    let id = u32::try_from(navigation.bookmarks.len() + 1).map_err(|_| {
                        DocumentError::InvalidStructure("too many Word bookmarks".into())
                    })?;
                    navigation
                        .bookmarks
                        .insert(&heading.id, Bookmark { id, name });
                    &heading.runs
                }
                BookBlock::Paragraph(paragraph) => &paragraph.runs,
                BookBlock::SceneBreak(_) => continue,
            };
            for run in runs {
                if let Some(target) = link_target(run) {
                    let next = navigation.links.len() + 1;
                    navigation
                        .links
                        .entry(target)
                        .or_insert_with(|| format!("rIdBookLink{next}"));
                }
            }
        }
        Ok(navigation)
    }

    pub fn heading_count(&self) -> usize {
        self.bookmarks.len()
    }

    pub fn bookmark(&self, block_id: &str) -> Option<&Bookmark> {
        self.bookmarks.get(block_id)
    }

    pub fn relationship_id(&self, run: &InlineRun) -> Option<&str> {
        link_target(run).and_then(|target| self.links.get(target).map(String::as_str))
    }

    pub fn has_links(&self) -> bool {
        !self.links.is_empty()
    }

    pub fn relationships(&self) -> String {
        let mut xml = String::new();
        for (target, id) in &self.links {
            let _ = writeln!(
                xml,
                "  <Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                escape_xml(target)
            );
        }
        xml
    }
}

fn bookmark_name(id: &str) -> String {
    // Word names are short ASCII identifiers; use stable block identity, not
    // mutable heading text. Full duplicates are detected before package creation.
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let hash = id.bytes().fold(OFFSET, |state, byte| {
        (state ^ u64::from(byte)).wrapping_mul(PRIME)
    });
    format!("Book_{hash:016x}")
}

fn link_target(run: &InlineRun) -> Option<&str> {
    if run.protection != RunProtection::Protected(ProtectedKind::Url) {
        return None;
    }
    checked_word_url(&run.text)
}

/// The same literal HTTPS subset serves Word export and package re-import.
pub(crate) fn checked_word_url(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    // Deliberately accept only a small, unambiguous HTTPS subset. Unknown or
    // local-looking schemes, credentials/ports, IPs, malformed escapes and
    // non-ASCII URLs stay selectable text rather than earning a relationship.
    if text.len() > 2048
        || host.len() > 253
        || !text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b))
    {
        return None;
    }
    let mut labels = host.rsplit('.');
    let suffix = labels.next()?;
    if suffix.len() < 2
        || !suffix.bytes().all(|b| b.is_ascii_alphabetic())
        || ["local", "localhost", "internal", "lan", "home"]
            .iter()
            .any(|name| suffix.eq_ignore_ascii_case(name))
        || labels.clone().next().is_none()
        || !labels.all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    let b = text.as_bytes();
    if b.iter()
        .enumerate()
        .any(|(i, value)| *value == b'%' && !b.get(i + 1..i + 3).is_some_and(acceptable_escape))
    {
        return None;
    }
    Some(text)
}

fn acceptable_escape(pair: &[u8]) -> bool {
    pair.iter().all(u8::is_ascii_hexdigit)
        && std::str::from_utf8(pair)
            .ok()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .is_some_and(|byte| !byte.is_ascii_control() && byte != b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_bounded_https_targets_become_relationships() {
        let target =
            |url| link_target(&InlineRun::protected_ltr(url, ProtectedKind::Url)).is_some();
        assert!(target("https://example.org/b%20a?x=1&mode=read#ref"));
        for other in [
            "http://example.org",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://example.local/",
            "https://example.lan/",
            "https://under_score.example.org",
            "https://example.org:443/a",
            "https://name@example.org/a",
            "https://example.org/a%G9",
            "https://example.org/a%0d",
            "https://example.org/a%7F",
            "https://example.org/a%5C",
            "https://example.org/a%",
            "https://example.org/b c",
            "file:///example.invalid/local",
            "https://example.org\\external",
        ] {
            assert!(!target(other));
        }
        assert!(link_target(&InlineRun::persian("https://example.org")).is_none());
    }
}
