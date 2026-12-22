//! The line of text in a small box, like those of the searches.

use lytra_ui_render::{Painter, TextStyle};

use lytra_ui_text::editor::Editor;

/// Draws the line of `editor` at `(x, y)`, at most `room` wide. A text that
/// does not fit shows the part around the cursor. Returns the cursor's x.
pub fn paint(
    p: &mut Painter<'_>,
    editor: &Editor,
    [x, y]: [f32; 2],
    room: f32,
    style: TextStyle,
) -> f32 {
    let mut width = |ch: char| p.measure(ch.encode_utf8(&mut [0; 4]), style);
    // The cursor itself takes some room at the end.
    let room = room - width('0');
    let (shown, cursor) = visible(editor.text(), editor.cursor(), room, &mut width);
    p.text(x, y, &editor.text()[shown], style);
    x + cursor
}

/// The part of `text` to show in `room`, in bytes, and how far from its
/// start the cursor is.
fn visible(
    text: &str,
    cursor: usize,
    room: f32,
    mut width: impl FnMut(char) -> f32,
) -> (std::ops::Range<usize>, f32) {
    let mut before: f32 = text[..cursor].chars().map(&mut width).sum();
    let mut start = 0;
    for ch in text[..cursor].chars() {
        if before <= room {
            break;
        }
        before -= width(ch);
        start += ch.len_utf8();
    }
    let mut end = cursor;
    let mut shown = before;
    for ch in text[cursor..].chars() {
        shown += width(ch);
        if shown > room {
            break;
        }
        end += ch.len_utf8();
    }
    (start..end, before)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters 1 wide, the rest 2.
    fn shown(text: &str, cursor: usize, room: f32) -> (&str, f32) {
        let width = |ch: char| if ch.is_ascii() { 1.0 } else { 2.0 };
        let (range, x) = visible(text, cursor, room, width);
        (&text[range], x)
    }

    #[test]
    fn a_text_that_fits_shows_whole() {
        assert_eq!(shown("abc", 1, 5.0), ("abc", 1.0));
        assert_eq!(shown("", 0, 5.0), ("", 0.0));
    }

    #[test]
    fn a_long_text_shows_the_part_around_the_cursor() {
        assert_eq!(shown("abcdefgh", 8, 5.0), ("defgh", 5.0));
        assert_eq!(shown("abcdefgh", 0, 5.0), ("abcde", 0.0));
        assert_eq!(shown("abcdefgh", 6, 5.0), ("bcdef", 5.0));
    }

    #[test]
    fn wide_characters_count_as_wide() {
        assert_eq!(shown("日本語", 9, 10.0), ("日本語", 6.0));
        assert_eq!(shown("日本語", 9, 5.0), ("本語", 4.0));
    }
}
