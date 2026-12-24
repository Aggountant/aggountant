//! Fixed card geometry and a cell diff. Text is never emitted as a terminal
//! command; clipping happens in terminal cells, not UTF-8 bytes.
use std::io::{self, Write};

use crossterm::{
    cursor::{Hide, MoveTo, Show},
    queue,
    style::{Attribute, Color, Print, SetAttribute, SetForegroundColor},
    terminal::{Clear, ClearType},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{Field, Language, FIELDS};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Style {
    #[default]
    Normal,
    Dim,
    Bold,
    Reveal,
}

#[derive(Clone, PartialEq, Eq)]
struct Cell {
    // Empty only for the trailing cell of a wide glyph.
    text: String,
    style: Style,
}

pub(super) struct Frame {
    width: usize,
    rows: Vec<Vec<Cell>>,
    pub cursor: Option<(usize, usize)>,
}

impl Frame {
    pub fn new(cols: u16, rows: u16) -> Self {
        let width = usize::from(cols.saturating_sub(1)).min(72);
        Self {
            width,
            rows: vec![
                vec![
                    Cell {
                        text: " ".into(),
                        style: Style::Normal
                    };
                    width
                ];
                usize::from(rows).min(24)
            ],
            cursor: None,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.rows.len()
    }

    pub fn put(&mut self, x: usize, y: usize, text: &str, width: usize, style: Style) {
        let Some(row) = self.rows.get_mut(y) else {
            return;
        };
        let end = (x + width).min(row.len());
        let mut at = x;
        let mut last = None::<usize>;
        for c in text.chars().filter(|c| !c.is_control()) {
            let w = c.width().unwrap_or(0);
            if w == 0 {
                if let Some(i) = last {
                    row[i].text.push(c);
                }
                continue;
            }
            if at + w > end {
                break;
            }
            row[at].text.clear();
            row[at].text.push(c);
            row[at].style = style;
            for continuation in &mut row[at + 1..at + w] {
                continuation.text.clear();
                continuation.style = style;
            }
            last = Some(at);
            at += w;
        }
    }

    #[allow(clippy::too_many_arguments)] // one fixed rectangle plus its text and style
    pub fn wrap(
        &mut self,
        x: usize,
        y: usize,
        text: &str,
        width: usize,
        rows: usize,
        style: Style,
    ) {
        if width == 0 {
            return;
        }
        let mut line = String::new();
        let mut row = 0;
        for word in text.split_whitespace() {
            let gap = usize::from(!line.is_empty());
            if gap > 0 && line.width() + gap + word.width() > width {
                self.put(x, y + row, &line, width, style);
                line.clear();
                row += 1;
                if row == rows {
                    return;
                }
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for c in word.chars() {
                if line.width() + c.width().unwrap_or(0) > width {
                    self.put(x, y + row, &line, width, style);
                    line.clear();
                    row += 1;
                    if row == rows {
                        return;
                    }
                }
                line.push(c);
            }
        }
        self.put(x, y + row, &line, width, style);
    }

    pub fn too_small(l: Language) -> Self {
        let mut f = Self::new(40, 1);
        f.put(
            0,
            0,
            l.text(
                "Suurenna: 40 × 20 · Ctrl-C lopettaa",
                "Resize: 40 × 20 · Ctrl-C quits",
            ),
            f.width(),
            Style::Bold,
        );
        f
    }
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    size: (u16, u16),
}

impl Layout {
    pub fn new(size: (u16, u16)) -> Option<Self> {
        (size.0 >= 40 && size.1 >= 20).then_some(Self { size })
    }

    pub fn width(self) -> usize {
        usize::from(self.size.0 - 1).min(72)
    }

    pub fn frame(self, title: Option<&str>, right: Option<&str>) -> Frame {
        let mut f = Frame::new(self.size.0, self.size.1);
        let w = f.width();
        let last = FIELDS.len() + 5;
        for y in 0..=last {
            let border = match y {
                0 => Some(('╭', '╮')),
                y if y == FIELDS.len() + 1 => Some(('├', '┤')),
                y if y == last => Some(('╰', '╯')),
                _ => None,
            };
            if let Some((a, b)) = border {
                f.put(0, y, &format!("{a}{}{b}", "─".repeat(w - 2)), w, Style::Dim);
            } else {
                f.put(0, y, "│", 1, Style::Dim);
                f.put(w - 1, y, "│", 1, Style::Dim);
            }
        }
        if let Some(title) = title {
            f.put(2, 0, &format!(" {title} "), w - 19, Style::Bold);
        }
        if let Some(right) = right {
            // Right-aligned; the title leaves room for the longest, "rekisterissä".
            let right = format!(" {right} ");
            let width = right.width().min(14);
            f.put(w - 2 - width, 0, &right, width, Style::Dim);
        }
        f
    }

    pub fn keys(self, f: &mut Frame, l: Language, field: Field, has_input: bool) {
        let y = FIELDS.len() + 6;
        let enter = if field == Field::Save {
            l.text("tallenna", "save")
        } else {
            l.text("seuraava", "next")
        };
        for (x, y, width, text, enabled) in [
            (1, y, 11, l.text("↑↓ kenttä", "↑↓ field"), true),
            (
                12,
                y,
                11,
                l.text("←→ vaihda", "←→ change"),
                !field.choices().is_empty(),
            ),
            (23, y, 16, &format!("Enter {enter}"), true),
            (
                1,
                y + 1,
                13,
                l.text("Ctrl-O 20 s", "Ctrl-O 20 s"),
                field.secret() && has_input,
            ),
            (
                14,
                y + 1,
                12,
                l.text("Ctrl-U pois", "Ctrl-U wipe"),
                field != Field::Save && field.choices().is_empty(),
            ),
            (26, y + 1, 13, l.text("Ctrl-C lopeta", "Ctrl-C quit"), true),
        ] {
            f.put(
                x,
                y,
                text,
                width,
                if enabled { Style::Normal } else { Style::Dim },
            );
        }
    }
}

pub(super) fn viewport(text: &str, pos: usize, width: usize) -> (&str, usize) {
    let mut start = 0;
    let mut col = text
        .chars()
        .take(pos)
        .filter_map(UnicodeWidthChar::width)
        .sum::<usize>();
    if col == width && text.width() <= width {
        return (text, width.saturating_sub(1));
    }
    for (i, c) in text.char_indices() {
        if col < width || col == 0 {
            break;
        }
        start = i + c.len_utf8();
        col = col.saturating_sub(c.width().unwrap_or(0));
    }
    (&text[start..], col)
}

pub(super) struct Painter {
    size: (u16, u16),
    previous: Option<Frame>,
}

impl Painter {
    pub fn new(size: (u16, u16)) -> Self {
        Self {
            size,
            previous: None,
        }
    }
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn resize(&mut self, out: &mut impl Write, size: (u16, u16)) -> io::Result<()> {
        if self.size != size {
            self.size = size;
            self.previous = None;
            queue!(out, MoveTo(0, 0), Clear(ClearType::FromCursorDown))?;
        }
        Ok(())
    }

    pub fn draw(&mut self, out: &mut impl Write, frame: Frame) -> io::Result<()> {
        let mut changed = false;
        // Scan only the new and previously occupied cells. Unchanged spans
        // are not printed (particularly the frame on focus and reveal).
        for y in 0..frame
            .height()
            .max(self.previous.as_ref().map_or(0, Frame::height))
            .min(usize::from(self.size.1))
        {
            let old = self.previous.as_ref().and_then(|f| f.rows.get(y));
            let new = frame.rows.get(y);
            let blank = Cell {
                text: " ".into(),
                style: Style::Normal,
            };
            let width = old
                .map_or(0, Vec::len)
                .max(new.map_or(0, Vec::len))
                .min(usize::from(self.size.0.saturating_sub(1)));
            let mut x = 0;
            while x < width {
                let before = |x| old.and_then(|r| r.get(x)).unwrap_or(&blank);
                let after = |x| new.and_then(|r| r.get(x)).unwrap_or(&blank);
                let cell = after(x);
                if cell == before(x) || cell.text.is_empty() {
                    x += 1;
                    continue;
                }
                changed = true;
                queue!(
                    out,
                    MoveTo(x as u16, y as u16),
                    SetAttribute(Attribute::Reset)
                )?;
                match cell.style {
                    Style::Normal => {}
                    Style::Dim => queue!(out, SetAttribute(Attribute::Dim))?,
                    Style::Bold => queue!(out, SetAttribute(Attribute::Bold))?,
                    Style::Reveal => queue!(
                        out,
                        SetAttribute(Attribute::Bold),
                        SetForegroundColor(Color::DarkYellow)
                    )?,
                }
                let style = cell.style;
                while x < width
                    && after(x).style == style
                    && (after(x) != before(x) || after(x).text.is_empty())
                {
                    queue!(out, Print(&after(x).text))?;
                    x += 1;
                }
            }
        }
        let last_cursor = self.previous.as_ref().and_then(|f| f.cursor);
        if changed || last_cursor != frame.cursor {
            match frame
                .cursor
                .filter(|(x, y)| *x < usize::from(self.size.0) && *y < usize::from(self.size.1))
            {
                Some((x, y)) => queue!(
                    out,
                    SetAttribute(Attribute::Reset),
                    MoveTo(x as u16, y as u16),
                    Show
                )?,
                None => queue!(out, SetAttribute(Attribute::Reset), Hide)?,
            }
        }
        out.flush()?;
        self.previous = Some(frame);
        Ok(())
    }
}
