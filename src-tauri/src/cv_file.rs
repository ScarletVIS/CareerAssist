use roxmltree::{Document, ParsingOptions};
use std::{
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

const MAX_FILE: usize = 5 * 1024 * 1024;
const MAX_DECOMPRESSED: usize = 2 * 1024 * 1024;
const MAX_TEXT: usize = 128_000;
const MAX_PDF_PAGES: usize = 50;
const DOCX_DOCUMENT: &str = "word/document.xml";
const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WORD_STRICT_NS: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";

const EMPTY_TEXT: &str = "В файле нет текста. Вставьте текст CV вручную. / The file has no text. Paste the CV text instead.";
const SCANNED_PDF: &str = "В PDF нет текстового слоя. Распознайте скан и вставьте текст. / The PDF has no text layer. Run OCR on the scan and paste the text.";
const INVALID_PDF: &str = "Не удалось прочитать PDF. Проверьте файл или вставьте текст CV. / Could not read the PDF. Check the file or paste the CV text.";
const INVALID_DOCX: &str = "Не удалось прочитать DOCX. Проверьте файл или вставьте текст CV. / Could not read the DOCX. Check the file or paste the CV text.";
const TEXT_TOO_LONG: &str = "В файле слишком много текста. Вставьте нужный фрагмент CV. / The file has too much text. Paste the relevant part of the CV.";

#[tauri::command]
pub(crate) async fn read_cv_file(name: String, bytes: Vec<u8>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || read(&name, &bytes).map_err(str::to_owned))
        .await
        .map_err(|_| "Не удалось прочитать файл CV. / Could not read the CV file.")?
}

fn read(name: &str, bytes: &[u8]) -> Result<String, &'static str> {
    if bytes.is_empty() {
        return Err(EMPTY_TEXT);
    }
    if bytes.len() > MAX_FILE {
        return Err("Выберите файл до 5 МБ. / Select a file up to 5 MiB.");
    }
    let extension = Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let content = match extension.as_deref() {
        Some("txt" | "md" | "markdown") => read_plain(bytes)?,
        Some("docx") => read_docx(bytes)?,
        Some("pdf") => read_pdf(bytes)?,
        _ => {
            return Err(
                "Выберите PDF, DOCX, TXT или Markdown. / Select a PDF, DOCX, TXT, or Markdown file.",
            );
        }
    };
    let content = content
        .replace("\r\n", "\n")
        .replace(['\r', '\u{000c}'], "\n");
    let mut content = content;
    content.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
    let text = content.trim();
    if !text.chars().any(char::is_alphanumeric) {
        return Err(if extension.as_deref() == Some("pdf") {
            SCANNED_PDF
        } else {
            EMPTY_TEXT
        });
    }
    if text.chars().count() > MAX_TEXT {
        return Err(TEXT_TOO_LONG);
    }
    Ok(text.to_owned())
}

fn read_plain(bytes: &[u8]) -> Result<String, &'static str> {
    const INVALID_TEXT: &str = "Сохраните текст в UTF-8 или вставьте его вручную. / Save the file as UTF-8 or paste the text.";
    let (bytes, from_bytes) = if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        (bytes, u16::from_le_bytes as fn([u8; 2]) -> u16)
    } else if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        (bytes, u16::from_be_bytes as fn([u8; 2]) -> u16)
    } else {
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        return std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| INVALID_TEXT);
    };
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err(INVALID_TEXT);
    }
    let decoded = pairs.iter().copied().map(from_bytes).collect::<Vec<_>>();
    String::from_utf16(&decoded).map_err(|_| INVALID_TEXT)
}

fn read_pdf(bytes: &[u8]) -> Result<String, &'static str> {
    let document = lopdf::Document::load_mem_with_options(
        bytes,
        lopdf::LoadOptions::with_max_decompressed_size(MAX_DECOMPRESSED),
    )
    .map_err(|_| INVALID_PDF)?;
    let pages: Vec<_> = document.get_pages().into_keys().collect();
    if pages.len() > MAX_PDF_PAGES {
        return Err(
            "Выберите PDF до 50 страниц или вставьте нужный текст. / Select a PDF of up to 50 pages or paste the relevant text.",
        );
    }
    let mut text = String::new();
    for page in pages {
        let page_text = document
            .extract_text_with_limit(&[page], MAX_DECOMPRESSED)
            .map_err(|_| INVALID_PDF)?;
        if text.len() + page_text.len() > MAX_TEXT * 4 {
            return Err(TEXT_TOO_LONG);
        }
        text.push_str(&page_text);
        text.push('\n');
    }
    Ok(text)
}

fn read_docx(bytes: &[u8]) -> Result<String, &'static str> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID_DOCX)?;
    let mut notes = archive
        .file_names_raw()
        .filter_map(|name| std::str::from_utf8(name).ok())
        .filter(|name| {
            ["word/header", "word/footer"].into_iter().any(|prefix| {
                name.strip_prefix(prefix)
                    .and_then(|name| name.strip_suffix(".xml"))
                    .is_some_and(|index| {
                        !index.is_empty() && index.bytes().all(|digit| digit.is_ascii_digit())
                    })
            })
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    notes.sort_unstable();

    let mut text = String::new();
    let mut remaining = MAX_DECOMPRESSED;
    for path in std::iter::once(DOCX_DOCUMENT).chain(notes.iter().map(String::as_str)) {
        let file = archive.by_name(path).map_err(|_| INVALID_DOCX)?;
        if file.size() > remaining as u64 {
            return Err(TEXT_TOO_LONG);
        }
        let mut xml = String::new();
        file.take((remaining + 1) as u64)
            .read_to_string(&mut xml)
            .map_err(|_| INVALID_DOCX)?;
        remaining = remaining.checked_sub(xml.len()).ok_or(TEXT_TOO_LONG)?;
        let options = ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        };
        let document = Document::parse_with_options(&xml, options).map_err(|_| INVALID_DOCX)?;
        if !matches!(
            document.root_element().tag_name().namespace(),
            Some(WORD_NS | WORD_STRICT_NS)
        ) {
            return Err(INVALID_DOCX);
        }
        for node in document.descendants().filter(|node| node.is_element()) {
            let tag = node.tag_name();
            if matches!(tag.namespace(), Some(WORD_NS | WORD_STRICT_NS)) {
                match tag.name() {
                    "t" => text.push_str(node.text().unwrap_or_default()),
                    "tab" => text.push('\t'),
                    "p" | "br" | "cr" => text.push('\n'),
                    _ => (),
                }
            }
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Object, Stream, dictionary};
    use std::io::Write;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    #[test]
    fn accepts_unicode_text_and_normalizes_line_endings() {
        assert_eq!(
            read("resume.TXT", "\u{feff}Иван\r\nRust \r\n".as_bytes()).unwrap(),
            "Иван\nRust"
        );
        let utf16le = [0xff, 0xfe, 0x18, 0x04, 0x32, 0x04, 0x30, 0x04, 0x3d, 0x04];
        assert_eq!(read("resume.md", &utf16le).unwrap(), "Иван");
        assert_eq!(read("resume.txt", b" \n\t").unwrap_err(), EMPTY_TEXT);
    }

    #[test]
    fn extracts_deflated_docx_paragraphs_and_header() {
        let mut docx = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        docx.start_file(DOCX_DOCUMENT, options).unwrap();
        write!(docx, r#"<w:document xmlns:w="{WORD_NS}"><w:body><w:p><w:r><w:t>Анна &amp; команда</w:t></w:r><w:r><w:tab/><w:t>Rust</w:t></w:r></w:p><w:p><w:r><w:t>Результат 20%</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
        docx.start_file("word/header1.xml", options).unwrap();
        write!(docx, r#"<w:hdr xmlns:w="{WORD_NS}"><w:p><w:r><w:t>anna@example.test</w:t></w:r></w:p></w:hdr>"#).unwrap();
        assert_eq!(
            read("resume.docx", &docx.finish().unwrap().into_inner()).unwrap(),
            "Анна & команда\tRust\nРезультат 20%\nanna@example.test"
        );
    }

    #[test]
    fn reads_pdf_text_and_explains_an_empty_text_layer() {
        for sample in ["Built a Rust service", ""] {
            let mut pdf = lopdf::Document::with_version("1.5");
            let pages = pdf.new_object_id();
            let font = pdf.add_object(dictionary! {
                "Type" => "Font",
                "Subtype" => "Type1",
                "BaseFont" => "Courier",
            });
            let content = pdf.add_object(Stream::new(
                dictionary! {},
                format!("BT /F1 12 Tf 12 30 Td ({sample}) Tj ET").into_bytes(),
            ));
            let page = pdf.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages,
                "Contents" => content,
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 100.into()],
            });
            pdf.objects.insert(
                pages,
                Object::Dictionary(dictionary! {
                    "Type" => "Pages",
                    "Kids" => vec![page.into()],
                    "Count" => 1,
                }),
            );
            let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
            pdf.trailer.set("Root", catalog);
            let mut bytes = Vec::new();
            pdf.save_to(&mut bytes).unwrap();
            if sample.is_empty() {
                assert_eq!(read("resume.pdf", &bytes).unwrap_err(), SCANNED_PDF);
            } else {
                assert_eq!(read("resume.pdf", &bytes).unwrap(), sample);
            }
        }
    }

    #[test]
    fn rejects_docs_that_cannot_safely_produce_a_text_preview() {
        assert_eq!(read("resume.docx", b"invalid").unwrap_err(), INVALID_DOCX);
        assert_eq!(read("resume.pdf", b"invalid").unwrap_err(), INVALID_PDF);
        assert_eq!(
            read("resume.txt", &vec![b'X'; MAX_TEXT + 1]).unwrap_err(),
            TEXT_TOO_LONG
        );
        assert!(read("resume.pdf", &vec![0; MAX_FILE + 1]).is_err());
    }
}
