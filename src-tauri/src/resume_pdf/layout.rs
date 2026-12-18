use super::{Block, Font, Style};

pub(super) const MARGIN: f32 = 48.;
pub(super) const WIDTH: f32 = 595. - 2. * MARGIN;
const TOP: f32 = 790.;
const BOTTOM: f32 = 52.;

pub(super) struct Line {
    pub style: Style,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub bold: bool,
    pub size: f32,
}

// Wrap at word boundaries. Split an unbroken URL or identifier only when
// it cannot fit on an empty line, always at a Unicode character boundary.
fn wrap(text: &str, font: &Font, size: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut width = 0.;
    let space = font.width(" ", size);
    for word in text.split_whitespace() {
        let advance = font.width(word, size);
        if !line.is_empty() {
            if width + space + advance > WIDTH {
                lines.push(std::mem::take(&mut line));
                width = 0.;
            } else {
                line.push(' ');
                width += space;
            }
        }
        if advance <= WIDTH {
            line.push_str(word);
            width += advance;
        } else {
            for ch in word.chars() {
                let advance = font.width(ch.encode_utf8(&mut [0; 4]), size);
                if width + advance > WIDTH {
                    lines.push(std::mem::take(&mut line));
                    width = 0.;
                }
                line.push(ch);
                width += advance;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub(super) fn paginate(blocks: &[Block], fonts: &[Font; 2]) -> Vec<Vec<Line>> {
    // Each group stays together when it fits on a page. Measure the actual
    // lines, so a section, a wrapped project title and its first paragraph
    // cannot be separated by a page break.
    let mut groups = Vec::new();
    let mut group = Vec::new();
    for block in blocks {
        let style = block.style;
        let bold = style != Style::Body;
        let (size, leading, gap) = match style {
            Style::Title => (24., 32., 0.),
            Style::Subtitle => (13., 19., 2.),
            Style::Section => (14., 20., 16.),
            Style::Project => (12., 17., 9.),
            Style::Body => (10.75, 15.5, 4.),
        };
        let lines = wrap(&block.text, &fonts[usize::from(bold)], size);
        let count = lines.len();
        for (i, text) in lines.into_iter().enumerate() {
            let before = if i == 0 { gap } else { 0. };
            group.push((
                Line {
                    style,
                    text,
                    x: MARGIN,
                    y: 0.,
                    bold,
                    size,
                },
                before,
                leading,
            ));
            let end = i + 1 == count;
            let heading = matches!(style, Style::Section | Style::Project | Style::Title);
            let can_split = count > 4 && i > 0 && count - i > 2;
            if (end && !heading) || can_split {
                groups.push(std::mem::take(&mut group));
            }
        }
    }
    if !group.is_empty() {
        groups.push(group);
    }

    let mut pages = Vec::new();
    let mut page = Vec::new();
    let mut y = TOP;
    for group in groups {
        let height = group
            .iter()
            .map(|(_, gap, leading)| gap + leading)
            .sum::<f32>();
        if !page.is_empty() && y - height < BOTTOM {
            pages.push(std::mem::take(&mut page));
            y = TOP;
        }
        for (mut line, gap, leading) in group {
            // A hand-edited résumé might contain a whole page of headings.
            if y - gap - leading < BOTTOM {
                pages.push(std::mem::take(&mut page));
                y = TOP;
            }
            if !page.is_empty() {
                y -= gap;
            }
            line.y = y - line.size;
            page.push(line);
            y -= leading;
        }
    }
    if !page.is_empty() {
        pages.push(page);
    }
    pages
}
