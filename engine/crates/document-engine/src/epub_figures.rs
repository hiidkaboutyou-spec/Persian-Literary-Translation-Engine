//! Optional file-local figures, separate from both translation and saved Book IR.
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FigureFormat {
    Png,
    Jpeg,
}

impl FigureFormat {
    pub(crate) fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

pub struct PublicationFigure {
    alt: String,
    bytes: Vec<u8>,
    format: FigureFormat,
    width: u32,
    height: u32,
}

impl PublicationFigure {
    pub fn alt(&self) -> &str {
        &self.alt
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn format(&self) -> FigureFormat {
        self.format
    }
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// Maximum immutable source snapshot used only for the reading figures.
pub const MAX_PREVIEW_EPUB_BYTES: usize = 64 * 1024 * 1024;

/// Stable source caption address from the imported manuscript.
pub struct FigureCaption<'a> {
    pub id: &'a str,
    pub resource: &'a str,
    pub dom_path: &'a [usize],
    pub marked_source: &'a str,
}

#[derive(Default)]
pub struct FigureReadReport {
    pub figures: BTreeMap<String, PublicationFigure>,
    /// Only known typed figure/caption pairs with a declared local image,
    /// not arbitrary access or a count of all source-document illustrations.
    pub omitted_local_images: usize,
}

/// Examine only bounded EPUB members, from the exact already checked snapshot.
pub fn read_preview_figures(
    bytes: &[u8],
    captions: &[FigureCaption<'_>],
) -> BTreeMap<String, PublicationFigure> {
    read_preview_figure_report(bytes, captions).figures
}

/// Report when a specific declared local image with a verified caption was
/// omitted, without loading remote content or guessing from ordinary text.
pub fn read_preview_figure_report(
    bytes: &[u8],
    captions: &[FigureCaption<'_>],
) -> FigureReadReport {
    if bytes.len() > MAX_PREVIEW_EPUB_BYTES {
        return FigureReadReport::default();
    }
    #[cfg(feature = "bookforge-epub")]
    {
        verified::read(bytes, captions).unwrap_or_default()
    }
    #[cfg(not(feature = "bookforge-epub"))]
    {
        let _ = (bytes, captions);
        FigureReadReport::default()
    }
}

#[cfg(feature = "bookforge-epub")]
mod progressive;

#[cfg(feature = "bookforge-epub")]
pub(crate) struct FigureDecodeBudget(u32);

#[cfg(feature = "bookforge-epub")]
impl Default for FigureDecodeBudget {
    fn default() -> Self {
        Self(72_000_000)
    }
}

#[cfg(feature = "bookforge-epub")]
pub(crate) fn validated_publication_image(
    bytes: Vec<u8>,
    alt: String,
    format: FigureFormat,
    budget: &mut FigureDecodeBudget,
) -> Option<PublicationFigure> {
    let (width, height) = match format {
        FigureFormat::Png => verified::verified_png(&bytes)?,
        FigureFormat::Jpeg => verified::verified_jpeg(&bytes, budget)?,
    };
    Some(PublicationFigure {
        alt,
        bytes,
        format,
        width,
        height,
    })
}

#[cfg(feature = "bookforge-epub")]
mod verified {
    use super::*;
    use quick_xml::{events::Event, name::ResolveResult, NsReader, XmlVersion};
    use std::{
        collections::BTreeSet,
        io::{Cursor, Read},
    };
    use zip::ZipArchive;

    const XHTML: &[u8] = b"http://www.w3.org/1999/xhtml";
    const OCF: &[u8] = b"urn:oasis:names:tc:opendocument:xmlns:container";
    const OPF: &[u8] = b"http://www.idpf.org/2007/opf";
    const XML: &[u8] = b"http://www.w3.org/XML/1998/namespace";
    const XML_MAX: usize = 512 * 1024;
    const IMAGE_MAX: usize = 2 * 1024 * 1024;
    const ALL_IMAGES_MAX: usize = 8 * 1024 * 1024;
    const FIGURES_MAX: usize = 24;
    const SECTIONS_MAX: usize = 12;
    const PIXELS_MAX: u32 = 4_000_000;

    type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;
    #[derive(Default)]
    struct Node {
        name: String,
        parent: usize,
        children: Vec<usize>,
        values: BTreeMap<String, String>,
        caption_text: String,
        direct_text: bool,
        hidden_or_styled: bool,
    }

    fn topology(xml: &str, namespace: &[u8]) -> Option<Vec<Node>> {
        let mut reader = NsReader::from_str(xml);
        let mut nodes = vec![Node::default()];
        let (mut depth, mut parent, mut caption) = (0, 0, None::<usize>);
        loop {
            let (tag, start) = match reader.read_event().ok()? {
                Event::Start(t) => (t, true),
                Event::Empty(t) => (t, false),
                Event::End(_) => {
                    if parent == 0 {
                        return None;
                    }
                    if caption == Some(parent) {
                        caption = None;
                    }
                    parent = nodes[parent].parent;
                    depth -= 1;
                    continue;
                }
                Event::Text(t) => {
                    if let Some(cap) = caption {
                        nodes[cap]
                            .caption_text
                            .push_str(&t.xml_content(XmlVersion::Implicit1_0).ok()?);
                    } else if matches!(nodes[parent].name.as_str(), "figure" | "img")
                        && !t.decode().ok()?.trim().is_empty()
                    {
                        nodes[parent].direct_text = true;
                    }
                    continue;
                }
                Event::GeneralRef(r) => {
                    if let Some(cap) = caption {
                        let c = r.resolve_char_ref().ok()?.or_else(|| {
                            Some(match r.decode().ok()?.as_ref() {
                                "amp" => '&',
                                "lt" => '<',
                                "gt" => '>',
                                "quot" => '"',
                                "apos" => '\'',
                                _ => return None,
                            })
                        })?;
                        nodes[cap].caption_text.push(c);
                    } else if matches!(nodes[parent].name.as_str(), "figure" | "img") {
                        nodes[parent].direct_text = true;
                    }
                    continue;
                }
                Event::DocType(_) | Event::CData(_) | Event::PI(_) => return None,
                Event::Eof => {
                    return (parent == 0 && nodes[0].children.len() == 1).then_some(nodes)
                }
                _ => continue,
            };
            if depth >= 64 || nodes.len() >= 16_384 {
                return None;
            }
            let (ns, local) = reader.resolver().resolve_element(tag.name());
            let name = match ns {
                ResolveResult::Bound(ns) if ns.as_ref() == namespace => {
                    std::str::from_utf8(local.as_ref()).ok()?.to_owned()
                }
                ResolveResult::Unknown(_) => return None,
                _ => String::new(),
            };
            if name == "base" {
                return None;
            }
            let mut values = BTreeMap::new();
            for a in tag.attributes() {
                let a = a.ok()?;
                let (ns, key) = reader.resolver().resolve_attribute(a.key);
                match ns {
                    ResolveResult::Bound(ns) if ns.as_ref() == XML && key.as_ref() == b"base" => {
                        return None
                    }
                    ResolveResult::Unbound => {}
                    ResolveResult::Unknown(_) => return None,
                    _ => continue,
                };
                if !matches!(
                    key.as_ref(),
                    b"src"
                        | b"alt"
                        | b"srcset"
                        | b"href"
                        | b"media-type"
                        | b"full-path"
                        | b"id"
                        | b"hidden"
                        | b"aria-hidden"
                        | b"style"
                ) {
                    continue;
                }
                let key = std::str::from_utf8(key.as_ref()).ok()?;
                let value = a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .ok()?
                    .into_owned();
                if values.insert(key.to_owned(), value).is_some() {
                    return None;
                }
            }
            let index = nodes.len();
            nodes[parent].children.push(index);
            if start
                && name == "figcaption"
                && namespace == XHTML
                && caption.replace(index).is_some()
            {
                return None;
            }
            let hidden_or_styled = namespace == XHTML
                && (nodes[parent].hidden_or_styled
                    || values.contains_key("hidden")
                    || values.contains_key("style")
                    || values
                        .get("aria-hidden")
                        .is_some_and(|v| v.eq_ignore_ascii_case("true")));
            nodes.push(Node {
                name,
                parent,
                values,
                hidden_or_styled,
                ..Node::default()
            });
            if start {
                parent = index;
                depth += 1;
            }
        }
    }

    fn part(archive: &mut Archive<'_>, name: &str, limit: usize) -> Option<Vec<u8>> {
        if archive
            .file_names()
            .filter(|n| n.as_ref().is_ok_and(|s| s.eq_ignore_ascii_case(name)))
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

    fn xml_part(archive: &mut Archive<'_>, name: &str, ns: &[u8]) -> Option<Vec<Node>> {
        topology(
            std::str::from_utf8(&part(archive, name, XML_MAX)?).ok()?,
            ns,
        )
    }

    fn component(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 128
            && name != "."
            && name != ".."
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
    }

    fn literal_path(name: &str) -> bool {
        name.len() <= 512 && name.split('/').all(component)
    }

    fn resolve(from: &str, href: &str) -> Option<String> {
        if !literal_path(from) || href.is_empty() || href.len() > 512 {
            return None;
        }
        let mut stack = from.split('/').collect::<Vec<_>>();
        stack.pop();
        for dest in href.split('/') {
            match dest {
                ".." => {
                    stack.pop()?;
                }
                s if component(s) => stack.push(s),
                _ => return None,
            }
        }
        let path = stack.join("/");
        literal_path(&path).then_some(path)
    }

    fn asset_manifest(archive: &mut Archive<'_>) -> Option<BTreeMap<String, Option<FigureFormat>>> {
        let toc = xml_part(archive, "META-INF/container.xml", OCF)?;
        let container = toc.get(1)?;
        if container.name != "container" {
            return None;
        }
        let paths = container
            .children
            .iter()
            .map(|&i| &toc[i])
            .filter(|n| n.name == "rootfiles")
            .collect::<Vec<_>>();
        let [rootfiles] = paths.as_slice() else {
            return None;
        };
        let [i] = rootfiles.children.as_slice() else {
            return None;
        };
        let root = &toc[*i];
        let opf = root.values.get("full-path").filter(|p| literal_path(p))?;
        if root.name != "rootfile"
            || !root.children.is_empty()
            || root.values.get("media-type").map(String::as_str)
                != Some("application/oebps-package+xml")
        {
            return None;
        }
        let doc = xml_part(archive, opf, OPF)?;
        let package = doc.get(1)?;
        if package.name != "package" {
            return None;
        }
        let entries = package
            .children
            .iter()
            .map(|&i| &doc[i])
            .filter(|n| n.name == "manifest")
            .collect::<Vec<_>>();
        let [manifest] = entries.as_slice() else {
            return None;
        };
        let mut seen = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut rasters = BTreeMap::new();
        for n in manifest.children.iter().map(|&i| &doc[i]) {
            if n.name != "item" || !ids.insert(n.values.get("id").filter(|s| !s.is_empty())?) {
                return None;
            }
            let Some(path) = n.values.get("href").and_then(|href| resolve(opf, href)) else {
                continue;
            };
            if !seen.insert(path.to_ascii_lowercase()) {
                return None;
            }
            let media = n.values.get("media-type").map(String::as_str);
            if media.is_some_and(|kind| kind.starts_with("image/")) {
                let format = match media {
                    Some("image/png") => Some(FigureFormat::Png),
                    Some("image/jpeg") => Some(FigureFormat::Jpeg),
                    _ => None,
                };
                rasters.insert(path, format);
            }
        }
        Some(rasters)
    }

    fn pair(nodes: &[Node], caption: &FigureCaption<'_>) -> Option<(String, String)> {
        if nodes.get(1)?.name != "html" {
            return None;
        }
        let i = caption
            .dom_path
            .iter()
            .try_fold(0, |parent, &i| nodes[parent].children.get(i).copied())?;
        let label = &nodes[i];
        let figure = &nodes[label.parent];
        if label.name != "figcaption"
            || figure.name != "figure"
            || figure.direct_text
            || label.hidden_or_styled
        {
            return None;
        }
        if crate::visible_epub_publication_text(caption.marked_source, caption.marked_source)?
            .split_whitespace()
            .ne(label.caption_text.split_whitespace())
        {
            return None;
        }
        let [image, last] = figure.children.as_slice() else {
            return None;
        };
        let img = &nodes[*image];
        if *last != i
            || img.name != "img"
            || !img.children.is_empty()
            || img.direct_text
            || img.hidden_or_styled
            || img.values.contains_key("srcset")
        {
            return None;
        }
        let alt = img.values.get("alt")?;
        if alt.len() > 512 || alt.chars().any(|c| c.is_control()) {
            return None;
        }
        Some((
            resolve(caption.resource, img.values.get("src")?)?,
            alt.clone(),
        ))
    }

    pub(super) fn verified_png(data: &[u8]) -> Option<(u32, u32)> {
        let mut decoder = png::Decoder::new_with_limits(
            Cursor::new(data),
            png::Limits {
                bytes: 24 * 1024 * 1024,
            },
        );
        decoder.set_ignore_text_chunk(true);
        let mut reader = decoder.read_info().ok()?;
        let info = reader.info();
        let (width, height) = (info.width, info.height);
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || width.checked_mul(height)? > PIXELS_MAX
            || info.animation_control.is_some()
        {
            return None;
        }
        let len = reader.output_buffer_size()?;
        if len > 16 * 1024 * 1024 {
            return None;
        }
        let mut canvas = vec![0; len];
        reader.next_frame(&mut canvas).ok()?;
        reader.finish().ok()?;
        Some((width, height))
    }

    // Keep a small interoperable subset: a single 8-bit baseline frame and
    // scan, gray or three-channel, without EXIF/ICC/Adobe transforms.
    // These can make the same bytes display differently in readers and Word.
    fn baseline_jpeg(data: &[u8]) -> Option<(u32, u32, usize)> {
        if data.len() > IMAGE_MAX || !data.starts_with(&[0xff, 0xd8]) {
            return None;
        }
        let mut at = 2;
        let mut dimensions = None;
        let mut jfif = false;
        let mut restart_interval = false;
        loop {
            if *data.get(at)? != 0xff {
                return None;
            }
            at += 1;
            while *data.get(at)? == 0xff {
                at += 1;
            }
            let marker = *data.get(at)?;
            at += 1;
            let length = usize::from(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
            if length < 2 {
                return None;
            }
            let segment = data.get(at + 2..at + length)?;
            at += length;
            match marker {
                0xe0 if !jfif
                    && segment.len() == 14
                    && segment.starts_with(b"JFIF\0")
                    && segment.ends_with(&[0, 0]) =>
                {
                    jfif = true;
                }
                0xc0 if dimensions.is_none() && segment.first() == Some(&8) => {
                    let height = u32::from(u16::from_be_bytes(segment.get(1..3)?.try_into().ok()?));
                    let width = u32::from(u16::from_be_bytes(segment.get(3..5)?.try_into().ok()?));
                    let channels = usize::from(*segment.get(5)?);
                    if !matches!(channels, 1 | 3)
                        || segment.len() != 6 + channels * 3
                        || width == 0
                        || height == 0
                        || width > 4096
                        || height > 4096
                        || width.checked_mul(height)? > PIXELS_MAX
                    {
                        return None;
                    }
                    dimensions = Some((width, height, channels));
                }
                0xc4 | 0xdb => {}
                0xdd if !restart_interval && segment.len() == 2 && segment != [0, 0] => {
                    restart_interval = true;
                }
                0xda => {
                    let dimensions = dimensions?;
                    if usize::from(*segment.first()?) != dimensions.2
                        || segment.len() != 4 + 2 * dimensions.2
                        || !segment.ends_with(&[0, 63, 0])
                    {
                        return None;
                    }
                    let mut data_octet = false;
                    while let Some(&next) = data.get(at) {
                        at += 1;
                        if next != 0xff {
                            data_octet = true;
                            continue;
                        }
                        while *data.get(at)? == 0xff {
                            at += 1;
                        }
                        let end = *data.get(at)?;
                        at += 1;
                        match end {
                            0 => data_octet = true,
                            0xd0..=0xd7 if restart_interval => {}
                            0xd9 if at == data.len() && data_octet => return Some(dimensions),
                            _ => return None,
                        }
                    }
                    return None;
                }
                _ => return None,
            }
        }
    }

    pub(super) fn verified_jpeg(
        data: &[u8],
        budget: &mut FigureDecodeBudget,
    ) -> Option<(u32, u32)> {
        use jpeg_decoder::{Decoder, PixelFormat};

        let (width, height, channels) = if let Some(baseline) = baseline_jpeg(data) {
            baseline
        } else {
            let image = progressive::profile(data)?;
            // Reserve the conservative scan-work upper bound even if entropy
            // decoding subsequently fails. One budget per source snapshot.
            budget.0 = budget.0.checked_sub(image.work)?;
            (image.width, image.height, image.channels)
        };
        let mut decoder = Decoder::new(Cursor::new(data));
        let maximum = (PIXELS_MAX as usize).checked_mul(3)?;
        decoder.set_max_decoding_buffer_size(maximum);
        decoder.read_info().ok()?;
        let info = decoder.info()?;
        let expected_format = if channels == 1 {
            PixelFormat::L8
        } else {
            PixelFormat::RGB24
        };
        if (u32::from(info.width), u32::from(info.height)) != (width, height)
            || info.pixel_format != expected_format
        {
            return None;
        }
        let expected = (width.checked_mul(height)? as usize).checked_mul(channels)?;
        let pixels = decoder.decode().ok()?;
        (pixels.len() == expected).then_some((width, height))
    }

    pub(super) fn read(bytes: &[u8], captions: &[FigureCaption<'_>]) -> Option<FigureReadReport> {
        if captions.is_empty() {
            return Some(FigureReadReport::default());
        }
        let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
        if archive.len() > 10_000 || archive.has_overlapping_entries().ok()? {
            return None;
        }
        let manifest = asset_manifest(&mut archive)?;
        if manifest.is_empty() {
            return Some(FigureReadReport::default());
        }
        let mut report = FigureReadReport::default();
        let mut used = BTreeSet::new();
        let mut sections = BTreeMap::new();
        let mut image_bytes = 0usize;
        let mut decode_budget = FigureDecodeBudget::default();
        for caption in captions.iter().take(256) {
            if !used.insert(caption.id) {
                return None;
            }
            if !literal_path(caption.resource) || caption.dom_path.len() > 64 {
                continue;
            }
            if !sections.contains_key(caption.resource) && sections.len() >= SECTIONS_MAX {
                continue;
            }
            let nodes = sections
                .entry(caption.resource)
                .or_insert_with(|| xml_part(&mut archive, caption.resource, XHTML));
            let Some((member, alt)) = nodes.as_deref().and_then(|nodes| pair(nodes, caption))
            else {
                continue;
            };
            let Some(&format) = manifest.get(&member) else {
                continue;
            };
            let figure = (report.figures.len() < FIGURES_MAX)
                .then_some(format)
                .flatten()
                .and_then(|format| {
                    let bytes = part(
                        &mut archive,
                        &member,
                        IMAGE_MAX.min(ALL_IMAGES_MAX - image_bytes),
                    )?;
                    // Count bytes even if a candidate fails decoding.
                    image_bytes += bytes.len();
                    validated_publication_image(bytes, alt, format, &mut decode_budget)
                });
            if let Some(figure) = figure {
                report.figures.insert(caption.id.to_owned(), figure);
            } else {
                report.omitted_local_images += 1;
            }
        }
        Some(report)
    }
}

#[cfg(all(test, feature = "bookforge-epub"))]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    const IMG: &str = r#"<img src="../img/lake.png" alt="نقشه &amp; نام"/>"#;
    const LABEL: &str = r#"<figcaption><em>نقشه &amp; مسیر</em></figcaption>"#;
    const OCF: &str = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="Book/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    const OPF: &str = r#"<package xmlns="http://www.idpf.org/2007/opf"><manifest><item id="photo" href="img/lake.png" media-type="image/png"/></manifest></package>"#;

    fn package(inner: &str, opf: &str, png: &[u8]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let body = format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><figure>{inner}</figure></body></html>"#
        );
        for (f, data) in [
            ("META-INF/container.xml", OCF.as_bytes()),
            ("Book/content.opf", opf.as_bytes()),
            ("Book/text/chapter.xhtml", body.as_bytes()),
            ("Book/img/lake.png", png),
        ] {
            writer.start_file(f, SimpleFileOptions::default()).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn raster() -> Vec<u8> {
        let mut data = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut data, 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[40, 50, 60, 3, 2, 1]).unwrap();
        }
        data
    }

    #[test]
    fn bounded_figure_requires_an_exact_caption_and_a_valid_declared_local_png() {
        let mut address = FigureCaption {
            id: "p1",
            resource: "Book/text/chapter.xhtml",
            dom_path: &[0, 0, 0, 1],
            marked_source: "<m1>نقشه & مسیر</m1>",
        };
        let png = raster();
        let body = format!("{IMG}{LABEL}");
        let bytes = package(&body, OPF, &png);
        let figures = read_preview_figures(&bytes, std::slice::from_ref(&address));
        assert_eq!(figures.len(), 1);
        assert_eq!(figures["p1"].bytes(), png);
        assert_eq!(figures["p1"].dimensions(), (2, 1));
        assert_eq!(figures["p1"].alt(), "نقشه & نام");
        for (body, opf, raster) in [
            (
                body.replace("../img/lake.png", "https://example.invalid/lake.png"),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("../img/lake.png", "../../../../img/lake.png"),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("../img/lake.png", "../img/lake.png?other"),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("../img/lake.png", "../img/%6cake.png"),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("<img", "<img srcset=\"other.png 2x\""),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("<img", "<img xmlns=\"urn:not-xhtml\""),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("<img", "<img xml:base=\"../\""),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.replace("<img", "<img data-attr=\"ignore\"")
                    .replace("/><figcaption", "/><img src=\"x\" alt=\"y\"/><figcaption"),
                OPF.to_owned(),
                png.clone(),
            ),
            (
                body.clone(),
                OPF.replace("image/png", "image/jpeg"),
                png.clone(),
            ),
            (
                body.clone(),
                OPF.replace(
                    "</manifest>",
                    r#"<item id="duplicate" href="img/LAKE.PNG" media-type="image/png"/></manifest>"#,
                ),
                png.clone(),
            ),
            (body.clone(), OPF.to_owned(), png[..png.len() - 7].to_vec()),
        ] {
            assert!(
                read_preview_figures(
                    &package(&body, &opf, &raster),
                    std::slice::from_ref(&address)
                )
                .is_empty(),
                "{body}"
            );
        }
        let mut book = crate::BookIr::new("book", "عنوان");
        book.blocks
            .push(crate::BookBlock::Paragraph(crate::ParagraphBlock {
                id: "p1".into(),
                runs: vec![crate::InlineRun::persian("زیرنویس")],
                quote: false,
            }));
        let mut orphaned = read_preview_figures(&bytes, std::slice::from_ref(&address));
        let orphan = orphaned.remove("p1").unwrap();
        orphaned.insert("unknown-caption".to_owned(), orphan);
        for print_profile in [
            crate::BookPrintProfile::CompactPaperback,
            crate::BookPrintProfile::LargeReading,
        ] {
            let options = crate::BookHtmlOptions {
                print_profile: Some(print_profile),
                ..Default::default()
            };
            let baseline = crate::render_persian_book_html_with_options(&book, options).unwrap();
            assert_eq!(
                baseline,
                crate::book_html::render_persian_book_html_with_figures(&book, options, &orphaned)
                    .unwrap(),
            );
            let print =
                crate::book_html::render_persian_book_html_with_figures(&book, options, &figures)
                    .unwrap();
            assert!(print.contains("<figure class=\"book-figure\">"));
            assert!(print.contains("<figcaption data-block-id=\"p1\">"));
            assert!(print.contains("break-inside: avoid-page;"));
            assert!(!baseline.contains(".book-figure"));
        }
        for unsupported in [
            format!("ordinary mixed content{body}"),
            body.replace("<img", "<img hidden=\"hidden\""),
            body.replace("<img", "<img aria-hidden=\"true\""),
        ] {
            let bytes = package(&unsupported, OPF, &png);
            assert!(read_preview_figures(&bytes, std::slice::from_ref(&address)).is_empty());
        }
        address.marked_source = "<m1>زیرنویس دیگری</m1>";
        assert!(read_preview_figures(&bytes, std::slice::from_ref(&address)).is_empty());
    }
    #[test]
    fn supported_jpeg_is_bounded_decoded_and_must_match_declared_mime() {
        let baseline = include_bytes!("../tests/fixtures/cycle14-baseline.jpg");
        let gray = include_bytes!("../tests/fixtures/cycle14-grayscale.jpg");
        assert_eq!(
            verified::verified_jpeg(baseline, &mut FigureDecodeBudget::default()),
            Some((320, 180))
        );
        assert_eq!(
            verified::verified_jpeg(gray, &mut FigureDecodeBudget::default()),
            Some((320, 180))
        );
        let mut tail = baseline.to_vec();
        tail.push(0);
        let mut metadata = baseline.to_vec();
        metadata.splice(2..2, [0xff, 0xe1, 0, 8, b'E', b'x', b'i', b'f', 0, 0]);
        let frame = baseline
            .windows(2)
            .position(|pair| pair == [0xff, 0xc0])
            .unwrap();
        let mut nonbaseline = baseline.to_vec();
        nonbaseline[frame + 1] = 0xc2;
        let mut oversized = baseline.to_vec();
        oversized[frame + 7..frame + 9].copy_from_slice(&4097_u16.to_be_bytes());
        for omitted in [
            &baseline[..baseline.len() - 3],
            tail.as_slice(),
            metadata.as_slice(),
            nonbaseline.as_slice(),
            oversized.as_slice(),
        ] {
            assert!(verified::verified_jpeg(omitted, &mut FigureDecodeBudget::default()).is_none());
        }
        let address = FigureCaption {
            id: "p1",
            resource: "Book/text/chapter.xhtml",
            dom_path: &[0, 0, 0, 1],
            marked_source: "<m1>نقشه & مسیر</m1>",
        };
        let body = format!("{IMG}{LABEL}");
        let wrong = package(&body, OPF, baseline);
        assert!(read_preview_figures(&wrong, std::slice::from_ref(&address)).is_empty());
        let opf = OPF.replace("image/png", "image/jpeg");
        assert!(read_preview_figures(
            &package(&body, &opf, &raster()),
            std::slice::from_ref(&address)
        )
        .is_empty());
        let ok = read_preview_figures(&package(&body, &opf, baseline), &[address]);
        assert_eq!(ok["p1"].bytes(), baseline);
        assert_eq!(ok["p1"].format().mime(), "image/jpeg");
    }
    #[test]
    fn bounded_progressive_photographs_keep_exact_bytes_without_color_or_orientation_guesses() {
        let color = include_bytes!("../tests/fixtures/cycle14-progressive.jpg");
        let gray = include_bytes!("../tests/fixtures/cycle14-progressive-gray.jpg");
        for input in [&color[..], &gray[..]] {
            let profile = progressive::profile(input).unwrap();
            let mut budget = FigureDecodeBudget(profile.work);
            assert_eq!(
                verified::verified_jpeg(input, &mut budget),
                Some((320, 180))
            );
            assert!(verified::verified_jpeg(input, &mut budget).is_none());
        }
        let address = FigureCaption {
            id: "p1",
            resource: "Book/text/chapter.xhtml",
            dom_path: &[0, 0, 0, 1],
            marked_source: "<m1>نقشه & مسیر</m1>",
        };
        let report = |data: &[u8]| {
            read_preview_figure_report(
                &package(
                    &format!("{IMG}{LABEL}"),
                    &OPF.replace("image/png", "image/jpeg"),
                    data,
                ),
                std::slice::from_ref(&address),
            )
        };
        let yes = report(color);
        assert_eq!(yes.omitted_local_images, 0);
        assert_eq!(yes.figures["p1"].bytes(), color);
        let mut extra = color.to_vec();
        extra.extend_from_slice(b"trailing text");
        for data in [&color[..color.len() - 3], extra.as_slice()] {
            let omitted = report(data);
            assert_eq!(omitted.omitted_local_images, 1);
            assert!(omitted.figures.is_empty());
        }
    }

    #[test]
    fn only_a_declared_local_image_with_a_verified_caption_is_counted_as_omitted() {
        let address = FigureCaption {
            id: "p1",
            resource: "Book/text/chapter.xhtml",
            dom_path: &[0, 0, 0, 1],
            marked_source: "<m1>نقشه & مسیر</m1>",
        };
        let report = |xhtml, opf: &str| {
            read_preview_figure_report(
                &package(xhtml, opf, &raster()),
                std::slice::from_ref(&address),
            )
        };
        let body = format!("{IMG}{LABEL}");
        let supported = report(&body, OPF);
        assert_eq!(supported.figures.len(), 1);
        assert_eq!(supported.omitted_local_images, 0);
        let refused = report(&body, &OPF.replace("image/png", "image/svg+xml"));
        assert!(refused.figures.is_empty());
        assert_eq!(refused.omitted_local_images, 1);
        for unknown in [
            report(LABEL, OPF),
            report(&body, &OPF.replace("image/png", "text/plain")),
            report(
                &body.replace("../img/lake.png", "https://example.invalid/lake.png"),
                OPF,
            ),
            report(&body.replace("نقشه", "ناهماهنگ"), OPF),
        ] {
            assert_eq!(unknown.omitted_local_images, 0);
        }
    }
}
