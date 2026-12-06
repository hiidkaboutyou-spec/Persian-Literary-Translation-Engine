//! Package dispatch marker for exact locally linked Book notes.
use super::native_notes::{exact_relationship, good_content_type, read_part};
use quick_xml::{events::Event, name::ResolveResult, NsReader};
use std::io::{Read, Seek};
use zip::ZipArchive;

const CUSTOM: &[u8] = b"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const TYPES: &[u8] = b"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const PART: &str = "docProps/custom.xml";
const REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
const MIME: &str = "application/vnd.openxmlformats-officedocument.custom-properties+xml";
const PROPNAME: &str = "PLTELocalNoteGraph";
const FMTID: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";
const PROFILE: &str = "plte-local-note-graph-v1";

pub(crate) const PART_TYPE: &str = r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/>"#;
pub(crate) const ROOT_REL: &str = r#"<Relationship Id="rIdPLTELocalNoteGraph" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/>"#;
pub(crate) const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="PLTELocalNoteGraph"><vt:lpwstr>plte-local-note-graph-v1</vt:lpwstr></property></Properties>"#;

fn marked(xml: &str) -> Option<()> {
    if xml.len() > 16 * 1024 {
        return None;
    }
    let mut parse = NsReader::from_str(xml);
    let mut depth = 0;
    let mut found = false;
    let mut root = false;
    let mut selected = false;
    let mut value = String::new();
    let mut typed = false;
    let mut seen_names = std::collections::BTreeSet::new();
    let mut seen_pids = std::collections::BTreeSet::new();
    loop {
        match parse.read_event().ok()? {
            Event::Start(tag) => {
                let (ns, name) = parse.resolver().resolve_element(tag.name());
                let (expected_namespace, expected_local) = match depth {
                    0 if !root => (CUSTOM, b"Properties".as_slice()),
                    1 => (CUSTOM, b"property".as_slice()),
                    2 if selected && !typed => (TYPES, b"lpwstr".as_slice()),
                    2 if !selected => {
                        // This deliberately narrow writer doesn't own
                        // unrelated property schemas. Mixed properties may
                        // be supported only after separately verified.
                        return None;
                    }
                    _ => return None,
                };
                if !matches!(ns, ResolveResult::Bound(n) if n.as_ref()==expected_namespace)
                    || name.as_ref() != expected_local
                {
                    return None;
                }
                match depth {
                    0 => root = true,
                    1 => {
                        let mut name = None;
                        let mut id = None;
                        let mut fmt = None;
                        for a in tag.attributes() {
                            let a = a.ok()?;
                            match a.key.as_ref() {
                                b"name" if name.is_none() => name = Some(a.value.into_owned()),
                                b"pid" if id.is_none() => {
                                    let raw = std::str::from_utf8(a.value.as_ref()).ok()?;
                                    let v = raw.parse::<u32>().ok()?;
                                    if v < 2 || v.to_string() != raw {
                                        return None;
                                    }
                                    id = Some(v);
                                }
                                b"fmtid" if fmt.is_none() => fmt = Some(a.value.into_owned()),
                                _ => return None,
                            }
                        }
                        let n = name?;
                        selected = n == PROPNAME.as_bytes();
                        if !selected
                            || found
                            || !seen_names.insert(n)
                            || !seen_pids.insert(id?)
                            || fmt.as_deref() != Some(FMTID.as_bytes())
                        {
                            return None;
                        }
                    }
                    2 => {
                        if tag.attributes().next().is_some() {
                            return None;
                        }
                        typed = true;
                    }
                    _ => unreachable!(),
                }
                depth += 1;
            }
            Event::End(_) => {
                if depth == 0 {
                    return None;
                }
                if depth == 2 {
                    if !selected || !typed || value != PROFILE {
                        return None;
                    }
                    found = true;
                    selected = false;
                }
                depth -= 1;
            }
            Event::Text(t) => {
                if depth == 3 && selected {
                    value.push_str(&t.decode().ok()?);
                    if value.len() > PROFILE.len() {
                        return None;
                    }
                } else if !t.decode().ok()?.trim().is_empty() {
                    return None;
                }
            }
            Event::Decl(_) if !root => {}
            Event::Eof => return (depth == 0 && root && found).then_some(()),
            _ => return None,
        }
    }
}

pub(super) fn package_has_profile<R: Read + Seek>(z: &mut ZipArchive<R>) -> Option<()> {
    let xml = read_part(z, PART)?;
    let rels = read_part(z, "_rels/.rels")?;
    let types = read_part(z, "[Content_Types].xml")?;
    exact_relationship(&rels, REL, PART, true)?;
    good_content_type(&types, &format!("/{PART}"), MIME)?;
    marked(&xml)
}

#[test]
fn actual_office_separate_profile() {
    assert!(marked(XML).is_some());
    let Some(root) = std::env::var_os("PLTE_WORD_GRAPH_PROFILE_FIXTURES") else {
        return;
    };
    let root = std::path::PathBuf::from(root);
    for route in ["input", "direct", "through"] {
        for variant in ["plain", "contents"] {
            let file =
                std::fs::File::open(root.join(route).join(format!("{variant}.docx"))).unwrap();
            let mut z = ZipArchive::new(file).unwrap();
            assert!(
                package_has_profile(&mut z).is_some(),
                "{route}/{variant}: strict package profile declined"
            );
            let xml = read_part(&mut z, PART).unwrap();
            for (from, to) in [
                (PROFILE, "unknown-v2"),
                (PROPNAME, "OtherGraph"),
                (FMTID, "{00000000-0000-0000-0000-000000000000}"),
                (
                    std::str::from_utf8(TYPES).unwrap(),
                    "urn:plte:not-the-variant-namespace",
                ),
            ] {
                assert!(xml.contains(from), "{route}/{variant}/{from}");
                assert!(
                    marked(&xml.replace(from, to)).is_none(),
                    "{route}/{variant}/{to}"
                );
            }
            eprintln!("{route}/{variant}: profile retained; four refused property controls");
        }
    }
}
