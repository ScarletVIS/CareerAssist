use super::*;

fn block(style: Style, text: &str) -> Block {
    Block {
        style,
        text: text.to_owned(),
    }
}

#[tokio::test]
async fn exported_resume_can_be_read_back_as_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("résumé.pdf");
    let blocks = [
        block(Style::Title, "Алёна Соколова"),
        block(Style::Subtitle, "Backend Engineer · Москва"),
        block(Style::Section, "Примеры из опыта"),
        block(Style::Project, "Поиск заказов"),
        block(
            Style::Body,
            "Ускорила поиск с 800 до 90 мс. Rust, SQL & C++.",
        ),
    ];
    write_pdf(&path, &blocks).unwrap();
    let data = std::fs::read(&path).unwrap();
    let extracted = crate::cv_file::read_cv_file("resume.pdf".into(), data)
        .await
        .unwrap();
    assert_eq!(
        extracted.split_whitespace().collect::<Vec<_>>(),
        blocks
            .iter()
            .flat_map(|b| b.text.split_whitespace())
            .collect::<Vec<_>>()
    );
}

#[test]
fn long_words_wrap_without_clipping_or_losing_characters() {
    let fonts = [Font::new(false), Font::new(true)];
    let text = "ЯзыкRust".repeat(1000);
    let pages = layout::paginate(&[block(Style::Body, &text)], &fonts);
    assert!(pages.len() > 1);
    let mut actual = String::new();
    for page in pages {
        assert!(!page.is_empty());
        for line in page {
            assert!(line.y >= 52.);
            assert!(fonts[0].width(&line.text, line.size) <= layout::WIDTH + 0.01);
            actual.push_str(&line.text);
        }
    }
    assert_eq!(actual, text);
}

#[test]
fn headings_stay_with_the_first_short_paragraph() {
    let fonts = [Font::new(false), Font::new(true)];
    let mut blocks: Vec<_> = (0..34).map(|_| block(Style::Body, "Текст")).collect();
    blocks.push(block(Style::Section, "Опыт"));
    blocks.push(block(Style::Project, "Название проекта"));
    blocks.push(block(Style::Body, &"W".repeat(170)));
    let pages = layout::paginate(&blocks, &fonts);
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[1][0].style, Style::Section);
    assert_eq!(pages[1][1].style, Style::Project);
    assert_eq!(pages[1].len(), 6);
}

#[test]
fn empty_and_oversized_exports_are_rejected_before_file_selection() {
    assert!(validate(&[]).is_err());
    assert!(validate(&[block(Style::Body, " \n ")]).is_err());
    assert!(validate(&[block(Style::Body, &"ё".repeat(64_001))]).is_err());
}
