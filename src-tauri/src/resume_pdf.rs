//! Local, searchable A4 résumés. Only the visible document is passed to this
//! command. The file picker owns the destination, including overwrite consent.
mod font;
mod layout;

use font::Font;
use lopdf::{
    Document, Object, Stream,
    content::{Content, Operation},
    dictionary,
};
use serde::Deserialize;
use std::path::Path;
use tauri::WebviewWindow;
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Style {
    Title,
    Subtitle,
    Section,
    Project,
    Body,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Block {
    style: Style,
    text: String,
}

fn validate(blocks: &[Block]) -> Result<(), &'static str> {
    if !blocks.iter().any(|b| !b.text.trim().is_empty()) {
        return Err("Введите текст резюме. / Enter your résumé text.");
    }
    if blocks.iter().map(|b| b.text.chars().count()).sum::<usize>() > 64_000 {
        return Err(
            "Сократите резюме до 64 000 знаков. / Shorten the résumé to 64,000 characters.",
        );
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn export_resume_pdf(
    window: WebviewWindow,
    blocks: Vec<Block>,
    language: String,
) -> Result<bool, String> {
    validate(&blocks)?;
    let Some(path) = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("PDF", &["pdf"])
        .set_file_name(if language == "ru" {
            "Резюме.pdf"
        } else {
            "Resume.pdf"
        })
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path
        .into_path()
        .map_err(|_| "Выберите локальный файл. / Choose a local file.")?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
    {
        return Err("Укажите расширение .pdf. / Use the .pdf extension.".into());
    }
    tokio::task::spawn_blocking(move || write_pdf(&path, &blocks).is_ok())
        .await
        .ok()
        .filter(|saved| *saved)
        .ok_or_else(|| "Не удалось сохранить PDF. Проверьте права на запись и место на диске. / Could not save the PDF. Check write permissions and available disk space.".into())
}

fn write_pdf(path: &Path, blocks: &[Block]) -> crate::store::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing directory")?)?;
    let mut doc = render(blocks)?;
    doc.compress();
    doc.save_to(file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn render(blocks: &[Block]) -> lopdf::Result<Document> {
    let mut doc = Document::with_version("1.5");
    let root = doc.new_object_id();
    let mut fonts = [Font::new(false), Font::new(true)];
    let pages = layout::paginate(blocks, &fonts);
    let mut kids = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let mut commands = Vec::new();
        rule(
            &mut commands,
            layout::MARGIN,
            807.,
            layout::WIDTH,
            0.7,
            PALE,
        );
        rule(&mut commands, layout::MARGIN, 806., 47., 3., TEAL);
        for line in page {
            let font = &mut fonts[usize::from(line.bold)];
            let color = match line.style {
                Style::Section | Style::Subtitle => TEAL,
                _ => INK,
            };
            if line.style == Style::Section {
                let start = font.width(&line.text, line.size) + 13.;
                if layout::WIDTH - start > 30. {
                    rule(
                        &mut commands,
                        layout::MARGIN + start,
                        line.y + 4.,
                        layout::WIDTH - start,
                        0.7,
                        PALE,
                    );
                }
            }
            draw(&mut commands, font, line, color);
        }
        if pages.len() > 1 {
            let number = format!("{} / {}", index + 1, pages.len());
            let footer = layout::Line {
                style: Style::Body,
                bold: false,
                size: 9.,
                y: 28.,
                x: layout::MARGIN + layout::WIDTH - fonts[0].width(&number, 9.),
                text: number,
            };
            draw(&mut commands, &mut fonts[0], &footer, TEAL);
        }
        let data = Content {
            operations: commands,
        }
        .encode()?;
        let stream = doc.add_object(Stream::new(dictionary! {}, data));
        kids.push(Object::Reference(doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => root, "Contents" => stream,
        })));
    }
    let [regular, bold] = fonts.map(|font| font.embed(&mut doc));
    let tree = dictionary! {
        "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "Regular" => regular, "Bold" => bold } },
    };
    doc.objects.insert(root, tree.into());
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
    doc.trailer.set("Root", catalog);
    Ok(doc)
}

const INK: [f32; 3] = [0.10, 0.17, 0.23];
const TEAL: [f32; 3] = [0.02, 0.39, 0.37];
const PALE: [f32; 3] = [0.76, 0.84, 0.84];

fn rule(ops: &mut Vec<Operation>, x: f32, y: f32, width: f32, height: f32, color: [f32; 3]) {
    ops.push(Operation::new("rg", color.map(Object::from).into()));
    ops.push(Operation::new(
        "re",
        vec![x.into(), y.into(), width.into(), height.into()],
    ));
    ops.push(Operation::new("f", vec![]));
}

fn draw(ops: &mut Vec<Operation>, font: &mut Font, line: &layout::Line, color: [f32; 3]) {
    let face = if line.bold { "Bold" } else { "Regular" };
    ops.extend([
        Operation::new("rg", color.map(Object::from).into()),
        Operation::new("BT", vec![]),
        Operation::new("Tf", vec![face.into(), line.size.into()]),
        Operation::new("Td", vec![line.x.into(), line.y.into()]),
        Operation::new("Tj", vec![font.encode(&line.text)]),
        Operation::new("ET", vec![]),
    ]);
}

#[cfg(test)]
mod tests;
