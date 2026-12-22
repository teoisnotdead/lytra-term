//! The command line in the input box at the bottom of the window: a single
//! line of text with a cursor and word moves. Pure state, no drawing (see
//! `input_box.rs`); the history is shared by all tabs (see `history.rs`).

use std::ops::Range;

#[derive(Debug, Default)]
pub struct Editor {
    text: String,
    /// Byte offset of the cursor in `text`, always on a char boundary.
    cursor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
    Backspace,
    BackspaceWord,
    Delete,
    DeleteWord,
    /// Escape: clear the line.
    Clear,
}

impl Edit {
    /// Only moves the cursor, leaves the text as is.
    pub fn is_move(self) -> bool {
        matches!(
            self,
            Self::Left | Self::Right | Self::WordLeft | Self::WordRight | Self::Home | Self::End
        )
    }
}

impl Editor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Text before the cursor (to place the cursor when drawing).
    pub fn before_cursor(&self) -> &str {
        &self.text[..self.cursor]
    }

    pub fn after_cursor(&self) -> &str {
        &self.text[self.cursor..]
    }

    pub fn at_end(&self) -> bool {
        self.cursor == self.text.len()
    }

    /// Inserts typed or pasted text at the cursor. Line breaks become
    /// spaces: the box holds one line.
    pub fn insert(&mut self, text: &str) {
        let clean = clean(text);
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    /// Replaces the whole line, cursor at the end.
    pub fn set_text(&mut self, text: &str) {
        self.text = clean(text);
        self.cursor = self.text.len();
    }

    /// Replaces `range` (byte offsets on char boundaries) and puts the
    /// cursor after the new text.
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let clean = clean(text);
        let start = range.start;
        self.text.replace_range(range, &clean);
        self.cursor = start + clean.len();
    }

    pub fn apply(&mut self, edit: Edit) {
        match edit {
            Edit::Left => self.cursor = self.prev_boundary(self.cursor),
            Edit::Right => self.cursor = self.next_boundary(self.cursor),
            Edit::WordLeft => self.cursor = self.word_start(),
            Edit::WordRight => self.cursor = self.word_end(),
            Edit::Home => self.cursor = 0,
            Edit::End => self.cursor = self.text.len(),
            Edit::Backspace => self.delete_to(self.prev_boundary(self.cursor)),
            Edit::BackspaceWord => self.delete_to(self.word_start()),
            Edit::Delete => self.delete_to(self.next_boundary(self.cursor)),
            Edit::DeleteWord => self.delete_to(self.word_end()),
            Edit::Clear => {
                self.text.clear();
                self.cursor = 0;
            }
        }
    }

    /// Takes the line to run it.
    pub fn submit(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    /// Removes the text between the cursor and `to` (either side).
    fn delete_to(&mut self, to: usize) {
        let (start, end) = if to < self.cursor { (to, self.cursor) } else { (self.cursor, to) };
        self.text.replace_range(start..end, "");
        self.cursor = start;
    }

    fn prev_boundary(&self, at: usize) -> usize {
        self.text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, at: usize) -> usize {
        self.text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
    }

    /// Start of the word before the cursor (skipping spaces first).
    fn word_start(&self) -> usize {
        let before = self.text[..self.cursor].trim_end_matches(char::is_whitespace);
        before.rfind(char::is_whitespace).map_or(0, |i| i + 1)
    }

    /// End of the word after the cursor (skipping spaces first).
    fn word_end(&self) -> usize {
        let after = &self.text[self.cursor..];
        let skipped = after.len() - after.trim_start_matches(char::is_whitespace).len();
        let rest = &after[skipped..];
        self.cursor + skipped + rest.find(char::is_whitespace).unwrap_or(rest.len())
    }
}

/// One line of printable text: line breaks become spaces, other control
/// characters go.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| if c == '\n' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(text: &str) -> Editor {
        let mut e = Editor::default();
        e.insert(text);
        e
    }

    #[test]
    fn typing_and_moving() {
        let mut e = editor("ñandú");
        e.apply(Edit::Left);
        e.apply(Edit::Left);
        e.insert("X");
        assert_eq!(e.text(), "ñanXdú");
        assert_eq!(e.before_cursor(), "ñanX");
        e.apply(Edit::End);
        e.apply(Edit::Backspace);
        assert_eq!(e.text(), "ñanXd");
        e.apply(Edit::Home);
        e.apply(Edit::Delete);
        assert_eq!(e.text(), "anXd");
    }

    #[test]
    fn word_moves_and_deletes() {
        let mut e = editor("cargo run  --release");
        e.apply(Edit::BackspaceWord);
        assert_eq!(e.text(), "cargo run  ");
        e.apply(Edit::WordLeft);
        assert_eq!(e.before_cursor(), "cargo ");
        e.apply(Edit::WordRight);
        assert_eq!(e.before_cursor(), "cargo run");
        e.apply(Edit::Home);
        e.apply(Edit::DeleteWord);
        assert_eq!(e.text(), " run  ");
    }

    #[test]
    fn pasted_newlines_become_spaces() {
        assert_eq!(editor("a\r\nb\tc").text(), "a bc");
    }

    #[test]
    fn replacing_a_word_moves_the_cursor_after_it() {
        let mut e = editor("cat Car --x");
        e.replace(4..7, "Cargo.toml");
        assert_eq!(e.text(), "cat Cargo.toml --x");
        assert_eq!(e.before_cursor(), "cat Cargo.toml");
        e.set_text("ls");
        assert!(e.at_end());
        assert_eq!(e.submit(), "ls");
        assert_eq!(e.text(), "");
    }
}
