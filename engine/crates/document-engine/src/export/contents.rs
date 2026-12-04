use std::fmt::Write as _;

use crate::{docx::GENERATED_CONTENTS_TAG, BookBlock, BookIr, DocumentError};

use super::{directional_run_xml, navigation::DocxNavigation, paragraph_xml};

pub(super) fn document_xml(
    book: &BookIr,
    navigation: &DocxNavigation<'_>,
) -> Result<String, DocumentError> {
    if !matches!(
        book.blocks.first(),
        Some(BookBlock::ChapterHeading(heading)) if heading.level.clamp(1, 9) == 1
    ) {
        // The layout relies on the opening chapter's existing page break; do
        // not arbitrarily split a book with an introduction before chapter 1.
        return Err(DocumentError::InvalidStructure(
            "Word contents require a book that opens with a chapter heading".into(),
        ));
    }
    let mut xml = format!(
        r#"<w:sdt><w:sdtPr><w:tag w:val="{GENERATED_CONTENTS_TAG}"/><w:docPartObj><w:docPartGallery w:val="Table of Contents"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>"#
    );
    xml.push_str(&paragraph_xml("فهرست مطالب", "TOCHeading"));
    // A real Word field can be updated by the editor. Its cached result is an
    // immediately usable link list, with no guesses about physical page numbers.
    let mut first = true;
    for block in &book.blocks {
        let BookBlock::ChapterHeading(heading) = block else {
            continue;
        };
        let level = heading.level.clamp(1, 9);
        let bookmark = navigation
            .bookmark(&heading.id)
            .expect("validated Book IR heading has a native bookmark");
        write!(
            xml,
            r#"<w:p><w:pPr><w:pStyle w:val="TOC{level}"/><w:bidi/></w:pPr>"#
        )
        .expect("writing to a String cannot fail");
        if first {
            xml.push_str(
                r#"<w:r><w:fldChar w:fldCharType="begin" w:dirty="true"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \o "1-9" \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
            );
            first = false;
        }
        write!(
            xml,
            r#"<w:hyperlink w:anchor="{}" w:history="1">"#,
            bookmark.name
        )
        .expect("writing to a String cannot fail");
        let mut previous_cr = false;
        for run in &heading.runs {
            xml.push_str(&directional_run_xml(run, false, &mut previous_cr));
        }
        xml.push_str("</w:hyperlink></w:p>");
    }
    xml.push_str(
        r#"<w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:sdtContent></w:sdt>"#,
    );
    Ok(xml)
}

pub(super) fn styles_xml() -> String {
    let mut xml = String::from(
        r#"<w:style w:type="paragraph" w:styleId="TOCHeading"><w:name w:val="TOC Heading"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:pageBreakBefore/><w:bidi/><w:ind w:firstLine="0"/><w:jc w:val="start"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val="36"/><w:szCs w:val="36"/></w:rPr></w:style>"#,
    );
    for level in 1..=9 {
        let indent = (level - 1) * 180;
        write!(
            xml,
            r#"<w:style w:type="paragraph" w:styleId="TOC{level}"><w:name w:val="toc {level}"/><w:basedOn w:val="Normal"/><w:pPr><w:keepLines/><w:bidi/><w:spacing w:after="120"/><w:ind w:right="{indent}" w:firstLine="0"/><w:jc w:val="start"/></w:pPr></w:style>"#
        )
        .expect("writing to a String cannot fail");
    }
    xml
}
