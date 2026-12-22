//! Text being composed with an input method (IME): Chinese, Japanese or
//! Korean, but also Windows' voice typing, emoji panel and the like.
//!
//! The system tells what is composed so far; it is drawn, underlined, at the
//! cursor of whatever has the keyboard (see [`Caret`]), and becomes text only
//! once it is committed.

use std::ops::Range;

use lytra_ui_core::{Rect, Rgb};
use lytra_ui_render::{Painter, TextStyle};
use lytra_ui_theme::Theme;
use unicode_width::UnicodeWidthChar;

use lytra_ui_text::buffer;

/// Text not yet committed. Never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preedit {
    text: String,
    /// The part being converted, or an empty range where the cursor is;
    /// `None` when the input method hides its cursor.
    cursor: Option<Range<usize>>,
}

impl Preedit {
    /// `None` when there is nothing being composed. `cursor` is in bytes.
    pub fn new(text: String, cursor: Option<(usize, usize)>) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let cursor = cursor
            .map(|(a, b)| a.min(b)..a.max(b))
            .filter(|c| text.is_char_boundary(c.start) && text.is_char_boundary(c.end));
        Some(Self { text, cursor })
    }
}

/// The cursor of something that takes text: where a composition is drawn and
/// next to which the input method opens its window.
#[derive(Debug, Clone, Copy)]
pub struct Caret<'a> {
    /// Left edge of the cursor.
    pub x: f32,
    /// The line of text, from the top.
    pub y: f32,
    pub h: f32,
    /// Where text may go on this line.
    pub left: f32,
    pub right: f32,
    pub style: TextStyle,
    pub background: Rgb,
    /// Width of a column, where text is drawn in columns.
    pub column: Option<f32>,
    /// The text after the cursor, which moves right to make room. `None`
    /// covers what is there, as in a terminal, where it is the program's.
    pub after: Option<&'a str>,
}

impl Caret<'_> {
    /// Where the input method's window goes when nothing is composed yet.
    pub fn area(&self) -> Rect {
        Rect::new(self.x.round(), self.y, 1.0, self.h)
    }

    /// Draws `preedit` at the cursor. Returns the area the input method's
    /// window should keep clear of.
    pub fn paint(&self, p: &mut Painter<'_>, theme: &Theme, preedit: &Preedit, scale: f32) -> Rect {
        let s = |v: f32| (v * scale).round();
        let widths: Vec<f32> = preedit
            .text
            .chars()
            .map(|ch| match self.column {
                Some(column) => ch.width().unwrap_or(0) as f32 * column,
                None => p.measure(ch.encode_utf8(&mut [0; 4]), self.style),
            })
            .collect();
        let (skip, start) = place(&widths, self.x, self.left, self.right);
        let end = start + widths[skip..].iter().sum::<f32>();

        let covered = if self.after.is_some() { self.right.max(end) } else { end };
        p.rect(start, self.y, covered - start, self.h, self.background);

        let text_y = self.y + ((self.h - p.line_height(self.style)) / 2.0).round();
        let thin = s(1.0).max(1.0);
        let line_y = self.y + self.h - thin;
        let converting = preedit.cursor.clone().filter(|c| !c.is_empty());
        let mut x = start;
        let mut anchor = start;
        let mut bar = None;
        for ((at, ch), width) in preedit.text.char_indices().zip(&widths).skip(skip) {
            p.text(x, text_y, ch.encode_utf8(&mut [0; 4]), self.style);
            // The part being converted has a thicker line.
            let thick = converting.as_ref().is_some_and(|c| c.contains(&at));
            let line_h = if thick { 2.0 * thin } else { thin };
            p.rect(x, line_y + thin - line_h, *width, line_h, self.style.color);
            match &preedit.cursor {
                Some(c) if c.is_empty() && c.start == at => bar = Some(x),
                Some(c) if !c.is_empty() && c.start == at => anchor = x,
                _ => {}
            }
            x += width;
        }
        if preedit.cursor.as_ref().is_some_and(|c| c.is_empty() && c.start == preedit.text.len()) {
            bar = Some(end);
        }
        if let Some(after) = self.after.filter(|_| end < self.right) {
            let room = self.right - end;
            match self.column {
                Some(column) => {
                    let shown = buffer::visible_columns(after, 0, (room / column) as usize);
                    p.text_in_columns(end, text_y, shown, self.style, column);
                }
                None => {
                    p.text_clipped(end, text_y, after, self.style, room);
                }
            }
        }
        if let Some(x) = bar {
            p.rect(x.round(), self.y, s(2.0).max(2.0), self.h, theme.accent);
        }
        Rect::new(anchor.round(), self.y, (end - anchor).max(1.0).round(), self.h)
    }
}

/// Where a composition goes: how many of its first characters are left out
/// and where the rest starts. It moves left when it does not fit after the
/// cursor, and only then loses its start.
fn place(widths: &[f32], x: f32, left: f32, right: f32) -> (usize, f32) {
    let mut total: f32 = widths.iter().sum();
    let mut skip = 0;
    while total > right - left && skip + 1 < widths.len() {
        total -= widths[skip];
        skip += 1;
    }
    (skip, x.min(right - total).max(left))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_composed_is_no_preedit() {
        assert_eq!(Preedit::new(String::new(), Some((0, 0))), None);
    }

    #[test]
    fn a_cursor_inside_a_character_is_left_out() {
        let cursor = |range| Preedit::new("にほ".into(), Some(range)).and_then(|p| p.cursor);
        assert_eq!(cursor((3, 6)), Some(3..6));
        assert_eq!(cursor((6, 3)), Some(3..6));
        assert_eq!(cursor((1, 3)), None);
        assert_eq!(cursor((0, 40)), None);
    }

    #[test]
    fn a_composition_starts_at_the_cursor_when_it_fits() {
        assert_eq!(place(&[10.0; 3], 50.0, 0.0, 100.0), (0, 50.0));
    }

    #[test]
    fn a_composition_near_the_edge_moves_left() {
        assert_eq!(place(&[10.0; 3], 90.0, 0.0, 100.0), (0, 70.0));
    }

    #[test]
    fn a_composition_longer_than_the_line_shows_its_end() {
        assert_eq!(place(&[10.0; 8], 90.0, 20.0, 70.0), (3, 20.0));
        assert_eq!(place(&[10.0], 90.0, 20.0, 20.0), (0, 20.0), "no room at all");
    }
}
