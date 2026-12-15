use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Minimal WordprocessingML résumé. Upload only the selected document body.
pub(crate) fn resume_docx(text: &str) -> Result<Vec<u8>, String> {
    let mut body = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    for line in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        body.push_str(r#"<w:p><w:r><w:t xml:space="preserve">"#);
        for ch in line.chars() {
            match ch {
                '&' => body.push_str("&amp;"),
                '<' => body.push_str("&lt;"),
                '>' => body.push_str("&gt;"),
                '\t' => body.push_str(r#"</w:t><w:tab/><w:t xml:space="preserve">"#),
                c if c < ' ' || matches!(c, '\u{fffe}'|'\u{ffff}') => return Err("Резюме содержит недопустимый символ для DOCX. / Invalid text character in résumé for DOCX.".into()),
                c => body.push(c),
            }
        }
        body.push_str("</w:t></w:r></w:p>");
    }
    body.push_str("<w:sectPr/></w:body></w:document>");
    let mut docx = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (part, xml) in [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        ("word/document.xml", &body),
    ] {
        docx.start_file(part, options).map_err(|e| e.to_string())?;
        docx.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(docx.finish().map_err(|e| e.to_string())?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn docx_contains_the_selected_resume_with_literal_text() {
        let doc = resume_docx("Разработка & R&D\n <Rust> ").unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(doc)).unwrap();
        let mut xml = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        let tree = roxmltree::Document::parse(&xml).unwrap();
        let lines: Vec<_> = tree
            .descendants()
            .filter(|n| {
                n.has_tag_name((
                    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                    "t",
                ))
            })
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(lines, ["Разработка & R&D", " <Rust> "]);
    }
}
