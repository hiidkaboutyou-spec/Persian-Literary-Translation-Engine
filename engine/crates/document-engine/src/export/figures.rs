use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::{
    epub_figures::{FigureFormat, PublicationFigure},
    BookBlock, BookIr,
};

use super::escape_xml;

const WML: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PICTURE: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

const PNG_EXTENSION: &str = r#"<Default Extension="png" ContentType="image/png"/>"#;
const JPEG_EXTENSION: &str = r#"<Default Extension="jpg" ContentType="image/jpeg"/>"#;
pub(super) const STYLES: &str = r#"<w:style w:type="paragraph" w:styleId="PLTEBookFigureImageV1"><w:name w:val="PLTE Book Figure Image"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:jc w:val="center"/><w:spacing w:before="120" w:after="60"/><w:ind w:firstLine="0"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="PLTEBookFigureCaptionV1"><w:name w:val="PLTE Book Figure Caption"/><w:basedOn w:val="Normal"/><w:pPr><w:bidi/><w:jc w:val="center"/><w:spacing w:after="140"/><w:ind w:firstLine="0"/></w:pPr></w:style>"#;

#[derive(Default)]
pub(super) struct WordFigures<'a> {
    figures: BTreeMap<&'a str, (usize, &'a PublicationFigure)>,
}

impl<'a> WordFigures<'a> {
    pub fn from_book(book: &'a BookIr, images: &'a BTreeMap<String, PublicationFigure>) -> Self {
        let figures = book
            .blocks
            .iter()
            .filter_map(|block| {
                let BookBlock::Paragraph(p) = block else {
                    return None;
                };
                if p.quote
                    || book
                        .note_references
                        .iter()
                        .any(|r| !r.endnote && r.target_block_id == p.id)
                {
                    return None;
                }
                images.get(p.id.as_str()).map(|im| (p.id.as_str(), im))
            })
            .enumerate()
            .map(|(i, (id, im))| (id, (i + 1, im)))
            .collect();
        Self { figures }
    }
    pub fn is_empty(&self) -> bool {
        self.figures.is_empty()
    }

    pub fn extensions(&self) -> String {
        [
            (FigureFormat::Png, PNG_EXTENSION),
            (FigureFormat::Jpeg, JPEG_EXTENSION),
        ]
        .iter()
        .filter(|(format, _)| self.figures.values().any(|(_, im)| im.format() == *format))
        .map(|(_, extension)| *extension)
        .collect::<Vec<_>>()
        .join("\n  ")
    }

    pub fn parts(&self) -> impl Iterator<Item = (String, &[u8])> + '_ {
        self.figures.values().map(|(id, im)| {
            (
                format!("word/media/book-figure-{id}.{}", im.format().extension()),
                im.bytes(),
            )
        })
    }

    pub fn relationships(&self) -> String {
        let mut xml = String::new();
        for (i, image) in self.figures.values() {
            let extension = image.format().extension();
            let _ = write!(
                xml,
                r#"<Relationship Id="rIdBookFigure{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/book-figure-{i}.{extension}"/>"#
            );
        }
        xml
    }

    pub fn drawing(&self, id: &str) -> Option<String> {
        let (i, image) = self.figures.get(id)?;
        let alt = escape_xml(image.alt());
        let (x, y) = physical_size(image.dimensions());
        Some(format!(
            r#"<w:p><w:pPr><w:pStyle w:val="PLTEBookFigureImageV1"/></w:pPr><w:r><w:drawing xmlns:wp="{WML}" xmlns:a="{DRAWING}" xmlns:pic="{PICTURE}"><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{x}" cy="{y}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="{i}" name="Book figure {i}" descr="{alt}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri="{PICTURE}"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="Book figure {i}" descr="{alt}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdBookFigure{i}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{x}" cy="{y}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
        ))
    }
}

fn physical_size((w, h): (u32, u32)) -> (u64, u64) {
    // EMUs at 96dpi; limit to the usable page width and leave room for the
    // editable caption. Preserve aspect ratio and never upscale.
    let (mut width, mut height) = (u64::from(w) * 9525, u64::from(h) * 9525);
    const MAX_WIDTH: u64 = 5_486_400;
    const MAX_HEIGHT: u64 = 6_400_800;
    if width > MAX_WIDTH {
        height = height * MAX_WIDTH / width;
        width = MAX_WIDTH;
    }
    if height > MAX_HEIGHT {
        width = width * MAX_HEIGHT / height;
        height = MAX_HEIGHT;
    }
    (width.max(1), height.max(1))
}
