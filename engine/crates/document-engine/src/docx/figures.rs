//! Recover the bounded local image story emitted with the generated caption
//! styles. Arbitrary floating/wrapped drawings and external parts are ignored.
use crate::epub_figures::PublicationFigure;
use std::collections::BTreeMap;

pub(crate) const CAPTION_STYLE: &str = "PLTEBookFigureCaptionV1";
const LEGACY_OFFICE_CAPTION_STYLE: &str = "PLTEBookFigureCaption";
pub(crate) fn is_caption_style(val: &str) -> bool {
    val.eq_ignore_ascii_case(CAPTION_STYLE) || val.eq_ignore_ascii_case(LEGACY_OFFICE_CAPTION_STYLE)
}

pub(crate) fn read(
    bytes: &[u8],
    captions: &[(usize, &str)],
) -> BTreeMap<String, PublicationFigure> {
    #[cfg(feature = "bookforge-epub")]
    {
        verified::read(bytes, captions).unwrap_or_default()
    }
    #[cfg(not(feature = "bookforge-epub"))]
    {
        let _ = (bytes, captions);
        BTreeMap::new()
    }
}

#[cfg(feature = "bookforge-epub")]
mod verified {
    use super::*;
    use quick_xml::{
        events::{BytesStart, Event},
        name::ResolveResult,
        NsReader, XmlVersion,
    };
    use std::collections::BTreeSet;
    use std::io::{Cursor, Read};

    const IMAGE_STYLE: &str = "PLTEBookFigureImageV1";
    const LEGACY_OFFICE_IMAGE_STYLE: &str = "PLTEBookFigureImage";
    use zip::ZipArchive;

    const W: &[u8] = b"http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const REL: &[u8] = b"http://schemas.openxmlformats.org/package/2006/relationships";
    const R: &[u8] = b"http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const WP: &[u8] = b"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    const A: &[u8] = b"http://schemas.openxmlformats.org/drawingml/2006/main";
    const IMAGE_REL: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    const DOCUMENT_MAX: usize = 8 * 1024 * 1024;
    const IMAGE_MAX: usize = 2 * 1024 * 1024;
    const TOTAL_IMAGE_MAX: usize = 8 * 1024 * 1024;
    type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

    fn part(archive: &mut Archive<'_>, name: &str, limit: usize) -> Option<Vec<u8>> {
        if archive
            .file_names()
            .filter(|v| v.as_ref().is_ok_and(|s| s.eq_ignore_ascii_case(name)))
            .count()
            != 1
        {
            return None;
        }
        let entry = archive.by_name(name).ok()?;
        if entry.is_dir() || entry.size() > limit as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        entry.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() <= limit).then_some(bytes)
    }

    fn attrs(
        r: &NsReader<&[u8]>,
        tag: &BytesStart<'_>,
        ns: Option<&[u8]>,
    ) -> Option<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for a in tag.attributes() {
            let a = a.ok()?;
            let (resolved, key) = r.resolver().resolve_attribute(a.key);
            match resolved {
                ResolveResult::Bound(n) if ns == Some(n.as_ref()) => {}
                ResolveResult::Unbound if ns.is_none() => {}
                _ => continue,
            }
            if out
                .insert(
                    std::str::from_utf8(key.as_ref()).ok()?.to_owned(),
                    a.normalized_value(XmlVersion::Implicit1_0)
                        .ok()?
                        .into_owned(),
                )
                .is_some()
            {
                return None;
            }
        }
        Some(out)
    }

    fn part_name(value: &str) -> Option<String> {
        let name = value.strip_prefix("media/")?;
        let (n, extension) = name.rsplit_once('.')?;
        if !matches!(extension, "png" | "jpg" | "jpeg") {
            return None;
        }
        if n.len() > 64
            || n.is_empty()
            || !n
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return None;
        }
        Some(format!("word/media/{name}"))
    }

    fn relationships(xml: &str) -> Option<BTreeMap<String, String>> {
        let mut r = NsReader::from_str(xml);
        let mut found = false;
        let mut depth = 0;
        let mut known_ids = BTreeSet::new();
        let mut images = BTreeMap::new();
        loop {
            let (tag, start) = match r.read_event().ok()? {
                Event::Start(s) => (s, true),
                Event::Empty(s) => (s, false),
                Event::End(_) => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                    continue;
                }
                Event::Eof => return (depth == 0 && found).then_some(images),
                Event::DocType(_) | Event::CData(_) | Event::PI(_) => return None,
                _ => continue,
            };
            let (ns, n) = r.resolver().resolve_element(tag.name());
            if !matches!(ns, ResolveResult::Bound(n) if n.as_ref()==REL) {
                return None;
            }
            match (depth, n.as_ref()) {
                (0, b"Relationships") if !found && start => {
                    found = true;
                    depth = 1;
                }
                (1, b"Relationship") if !start => {
                    let v = attrs(&r, &tag, None)?;
                    let id = v.get("Id")?;
                    if !known_ids.insert(id.clone()) {
                        return None;
                    }
                    if v.get("Type").map(String::as_str) == Some(IMAGE_REL)
                        && matches!(
                            v.get("TargetMode").map(String::as_str),
                            None | Some("Internal")
                        )
                    {
                        if let Some(p) = v.get("Target").and_then(|s| part_name(s)) {
                            images.insert(id.clone(), p);
                        }
                    }
                }
                _ => return None,
            }
        }
    }

    fn declares_jpeg(xml: &str, member: &str) -> Option<()> {
        const TYPES: &[u8] = b"http://schemas.openxmlformats.org/package/2006/content-types";
        let expected_name = format!("/{member}");
        let ext = member.rsplit_once('.')?.1;
        let mut r = NsReader::from_str(xml);
        let mut found = false;
        let mut depth = 0;
        let mut default = None;
        let mut exact = None;
        loop {
            let (tag, start) = match r.read_event().ok()? {
                Event::Start(s) => (s, true),
                Event::Empty(s) => (s, false),
                Event::End(_) => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                    continue;
                }
                Event::Eof => {
                    return (found && depth == 0 && exact.or(default) == Some(true)).then_some(());
                }
                Event::DocType(_) | Event::CData(_) | Event::PI(_) => return None,
                _ => continue,
            };
            let (ns, name) = r.resolver().resolve_element(tag.name());
            if !matches!(ns, ResolveResult::Bound(n) if n.as_ref() == TYPES) {
                return None;
            }
            match (depth, name.as_ref()) {
                (0, b"Types") if !found && start => {
                    found = true;
                    depth = 1;
                }
                (1, b"Default") if !start => {
                    let v = attrs(&r, &tag, None)?;
                    if v.get("Extension")?.eq_ignore_ascii_case(ext)
                        && default
                            .replace(v.get("ContentType")?.as_str() == "image/jpeg")
                            .is_some()
                    {
                        return None;
                    }
                }
                (1, b"Override") if !start => {
                    let v = attrs(&r, &tag, None)?;
                    let name = v.get("PartName")?;
                    if name.eq_ignore_ascii_case(&expected_name)
                        && exact
                            .replace(
                                name == &expected_name
                                    && v.get("ContentType")?.as_str() == "image/jpeg",
                            )
                            .is_some()
                    {
                        return None;
                    }
                }
                _ => return None,
            }
        }
    }

    #[derive(Default)]
    struct Drawing {
        count: usize,
        slots: usize,
        embed: Option<String>,
        alt: Option<String>,
        extent: Option<(u64, u64)>,
        duplicate: bool,
    }

    #[derive(Default)]
    struct Paragraph {
        style: Option<String>,
        drawing: Drawing,
    }

    // Only the flat generated main story is within this profile. Native TOC
    // controls are removed before matching the same physical paragraph index.
    fn paragraphs(xml: &str) -> Option<Vec<Paragraph>> {
        let mut r = NsReader::from_str(xml);
        let mut stack = Vec::<(&'static str, String)>::new();
        let mut result = Vec::new();
        let mut p = None::<Paragraph>;
        loop {
            let (tag, start) = match r.read_event().ok()? {
                Event::Start(t) => (t, true),
                Event::Empty(t) => (t, false),
                Event::End(_) => {
                    let (ns, name) = stack.pop()?;
                    if ns == "w" && name == "p" && p.is_some() {
                        result.push(p.take()?);
                    }
                    continue;
                }
                Event::Eof => return (stack.is_empty()).then_some(result),
                Event::DocType(_) | Event::CData(_) | Event::PI(_) => return None,
                _ => continue,
            };
            if stack.len() >= 48 || result.len() >= 30_000 {
                return None;
            }
            let (resolved, key) = r.resolver().resolve_element(tag.name());
            let ns = match resolved {
                ResolveResult::Bound(n) if n.as_ref() == W => "w",
                ResolveResult::Bound(n) if n.as_ref() == WP => "wp",
                ResolveResult::Bound(n) if n.as_ref() == A => "a",
                ResolveResult::Unknown(_) => return None,
                _ => "",
            };
            let name = std::str::from_utf8(key.as_ref()).ok()?;
            let is =
                |i: usize, n: &str, key: &str| stack.get(i).is_some_and(|s| s.0 == n && s.1 == key);
            if ns == "w" && name == "p" {
                if p.is_some()
                    || !start
                    || stack.len() != 2
                    || !is(0, "w", "document")
                    || !is(1, "w", "body")
                {
                    return None;
                }
                p = Some(Paragraph::default());
            }
            if let Some(p) = p.as_mut() {
                let d = &mut p.drawing;
                if ns == "w" && name == "pStyle" && stack.len() == 4 && is(3, "w", "pPr") {
                    let value = attrs(&r, &tag, Some(W))?.remove("val")?;
                    if p.style.replace(value).is_some() {
                        return None;
                    }
                }
                if ns == "w" && name == "drawing" && stack.len() == 4 && is(3, "w", "r") {
                    d.slots += 1;
                }
                if ns == "wp"
                    && name == "inline"
                    && stack.len() == 5
                    && is(3, "w", "r")
                    && is(4, "w", "drawing")
                {
                    d.count += 1;
                }
                if stack.len() >= 6
                    && is(3, "w", "r")
                    && is(4, "w", "drawing")
                    && is(5, "wp", "inline")
                {
                    if ns == "wp" && name == "docPr" && stack.len() == 6 {
                        let map = attrs(&r, &tag, None)?;
                        if map
                            .get("name")
                            .and_then(|n| n.strip_prefix("Book figure "))
                            .and_then(|n| n.parse::<u32>().ok())
                            .is_none_or(|n| n == 0)
                        {
                            d.duplicate = true;
                        }
                        let alt = map.get("descr").cloned().unwrap_or_default();
                        if d.alt.replace(alt).is_some() {
                            d.duplicate = true;
                        }
                    }
                    if ns == "wp" && name == "extent" && stack.len() == 6 {
                        let map = attrs(&r, &tag, None)?;
                        let size = (map.get("cx")?.parse().ok()?, map.get("cy")?.parse().ok()?);
                        if d.extent.replace(size).is_some() {
                            d.duplicate = true;
                        }
                    }
                    // Cropping is semantically distinct from the original
                    // full raster; do not silently republish uncropped.
                    if ns == "a"
                        && name == "srcRect"
                        && attrs(&r, &tag, None)?
                            .values()
                            .any(|v| !matches!(v.as_str(), "0" | "0%"))
                    {
                        d.duplicate = true;
                    }
                    if ns == "a" && name == "xfrm" {
                        let map = attrs(&r, &tag, None)?;
                        if map.get("rot").is_some_and(|v| v != "0")
                            || ["flipH", "flipV"].iter().any(|key| {
                                map.get(*key)
                                    .is_some_and(|v| !matches!(v.as_str(), "0" | "false"))
                            })
                        {
                            d.duplicate = true;
                        }
                    }
                    if ns == "a" && name == "blip" {
                        let mut map = attrs(&r, &tag, Some(R))?;
                        if map.contains_key("link") {
                            d.duplicate = true;
                        }
                        if d.embed.replace(map.remove("embed")?).is_some() {
                            d.duplicate = true;
                        }
                    }
                }
            }
            if start {
                stack.push((ns, name.to_owned()));
            }
        }
    }

    pub(super) fn read(
        bytes: &[u8],
        captions: &[(usize, &str)],
    ) -> Option<BTreeMap<String, PublicationFigure>> {
        if bytes.len() > crate::epub_figures::MAX_PREVIEW_EPUB_BYTES || captions.is_empty() {
            return None;
        }
        let mut z = ZipArchive::new(Cursor::new(bytes)).ok()?;
        if z.len() > 10_000 || z.has_overlapping_entries().ok()? {
            return None;
        }
        let doc = part(&mut z, "word/document.xml", DOCUMENT_MAX)?;
        let xml = super::super::without_generated_contents(std::str::from_utf8(&doc).ok()?);
        let pars = paragraphs(&xml)?;
        let rel = part(&mut z, "word/_rels/document.xml.rels", 512 * 1024)?;
        let refs = relationships(std::str::from_utf8(&rel).ok()?)?;
        let mut result = BTreeMap::new();
        let mut bytes_used = 0usize;
        let mut decode_budget = crate::epub_figures::FigureDecodeBudget::default();
        let mut content_types = None;
        for &(index, id) in captions.iter().take(24) {
            let Some(cap) = index.checked_sub(1).and_then(|i| pars.get(i)) else {
                continue;
            };
            let Some(source) = index.checked_sub(2).and_then(|i| pars.get(i)) else {
                continue;
            };
            if !matches!(
                (cap.style.as_deref(), source.style.as_deref()),
                (Some(CAPTION_STYLE), Some(IMAGE_STYLE))
                    | (
                        Some(LEGACY_OFFICE_CAPTION_STYLE),
                        Some(LEGACY_OFFICE_IMAGE_STYLE)
                    )
            ) {
                continue;
            }
            let Drawing {
                count: 1,
                slots: 1,
                embed: Some(as_ref),
                alt: Some(alt),
                extent: Some((cx, cy)),
                duplicate: false,
            } = &source.drawing
            else {
                continue;
            };
            if *cx == 0
                || *cy == 0
                || *cx > 20_000_000
                || *cy > 20_000_000
                || alt.len() > 512
                || alt.chars().any(|c| c.is_control())
            {
                continue;
            }
            let Some(name) = refs.get(as_ref) else {
                continue;
            };
            let jpeg = name.ends_with(".jpg") || name.ends_with(".jpeg");
            let format = if jpeg {
                let types = content_types.get_or_insert_with(|| {
                    part(&mut z, "[Content_Types].xml", 512 * 1024)
                        .and_then(|b| String::from_utf8(b).ok())
                });
                if types
                    .as_deref()
                    .and_then(|xml| declares_jpeg(xml, name))
                    .is_none()
                {
                    continue;
                }
                crate::epub_figures::FigureFormat::Jpeg
            } else {
                crate::epub_figures::FigureFormat::Png
            };
            let Some(bytes) = part(&mut z, name, IMAGE_MAX.min(TOTAL_IMAGE_MAX - bytes_used))
            else {
                continue;
            };
            bytes_used += bytes.len();
            let Some(figure) = crate::epub_figures::validated_publication_image(
                bytes,
                alt.clone(),
                format,
                &mut decode_budget,
            ) else {
                continue;
            };
            let (w, h) = figure.dimensions();
            let expected = *cy * u64::from(w);
            let actual = *cx * u64::from(h);
            if actual.abs_diff(expected) * 1000 > expected * 5 {
                continue;
            }
            if result.insert(id.to_owned(), figure).is_some() {
                return None;
            }
        }
        Some(result)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_word_figure_relationship_must_be_a_unique_internal_png_member() {
            let relationship = |id: &str, target: &str, mode: &str| {
                format!(r#"<Relationship Id="{id}" Type="{IMAGE_REL}" Target="{target}" {mode}/>"#)
            };
            let story = |body: &str| {
                format!(
                    r#"<Relationships xmlns="{}">{body}</Relationships>"#,
                    std::str::from_utf8(REL).unwrap()
                )
            };
            let ok = relationship("rId2", "media/image1.png", "");
            assert_eq!(
                relationships(&story(&ok))
                    .unwrap()
                    .get("rId2")
                    .map(String::as_str),
                Some("word/media/image1.png")
            );
            for bad in [
                relationship("rId2", "media/image1.png", r#"TargetMode="External""#),
                relationship("rId2", "../media/image1.png", ""),
                relationship("rId2", "https://example.invalid/image1.png", ""),
                relationship("rId2", "media/%69mage1.png", ""),
                relationship("rId2", "media/image1.png#other", ""),
            ] {
                assert!(relationships(&story(&bad)).unwrap().is_empty());
            }
            assert!(relationships(&story(&format!("{ok}{ok}"))).is_none());
        }
        #[test]
        fn jpeg_registration_is_explicit_unambiguous_and_does_not_follow_external_parts() {
            let member = "word/media/image1.jpg";
            let root = |xml: &str| {
                format!(
                    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{xml}</Types>"#
                )
            };
            let default = r#"<Default Extension="jpg" ContentType="image/jpeg"/>"#;
            let good_override =
                r#"<Override PartName="/word/media/image1.jpg" ContentType="image/jpeg"/>"#;
            assert!(declares_jpeg(&root(default), member).is_some());
            assert!(declares_jpeg(&root(good_override), member).is_some());
            assert!(declares_jpeg(
                &root(r#"<Default Extension="jpeg" ContentType="image/jpeg"/>"#),
                "word/media/image1.jpeg"
            )
            .is_some());
            for wrong in [
                root(""),
                root(&default.replace("image/jpeg", "image/png")),
                root(&format!("{default}{default}")),
                root(&format!(
                    "{default}{}",
                    good_override.replace("image/jpeg", "image/png")
                )),
                root(&format!("{good_override}{good_override}")),
                root(&good_override.replace("image1.jpg", "IMAGE1.jpg")),
            ] {
                assert!(declares_jpeg(&wrong, member).is_none());
            }
            assert!(part_name("media/image1.jpg").is_some());
            assert!(part_name("media/image1.jpeg").is_some());
            for unsafe_name in [
                "../media/image1.jpg",
                "media/image1.jpg?x",
                "media/nested/file.jpeg",
            ] {
                assert!(part_name(unsafe_name).is_none());
            }
        }
    }
}
