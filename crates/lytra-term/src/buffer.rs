//! The text of a file being edited: lines, a cursor, a selection and undo.
//!
//! Every change goes through one primitive, [`Buffer::replace`], which also
//! records what undoes it. Pure state, no drawing (see `files.rs`).

use std::cmp::Ordering;
use unicode_width::UnicodeWidthChar;

/// Width of a tab, in columns.
pub const TAB_WIDTH: usize = 4;
/// Typing longer than this starts a new undo step.
const MAX_TYPING_UNDO: usize = 64;

/// A place in the text: a line and a byte offset in it, on a char boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

impl PartialOrd for Pos {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Pos {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.line, self.col).cmp(&(other.line, other.col))
    }
}

/// How the file stores its text, kept so saving does not change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Format {
    crlf: bool,
    final_newline: bool,
    bom: bool,
    /// Indents with tabs rather than spaces.
    tabs: bool,
}

/// One change, with what undoes it.
#[derive(Debug, Clone)]
struct Change {
    start: Pos,
    removed: String,
    inserted: String,
    cursor_before: Pos,
    cursor_after: Pos,
    /// Plain typing, which later typing may join.
    typing: bool,
    id: u64,
}

/// Where the cursor goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    /// First non-blank character, or the start of the line when already there.
    Home,
    End,
    DocStart,
    DocEnd,
    /// Up or down by this many lines.
    PageUp(usize),
    PageDown(usize),
}

#[derive(Debug)]
pub struct Buffer {
    lines: Vec<String>,
    cursor: Pos,
    /// The other end of the selection, when there is one.
    anchor: Option<Pos>,
    /// Column (in screen columns) that up and down try to keep.
    goal: Option<usize>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    next_id: u64,
    /// Id of the last change when the file was saved (0: none).
    saved_id: u64,
    format: Format,
}

impl Buffer {
    pub fn from_text(text: &str) -> Self {
        let bom = text.starts_with('\u{feff}');
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let crlf = text.contains("\r\n");
        let final_newline = text.ends_with('\n');
        let mut lines: Vec<String> =
            text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned()).collect();
        if final_newline && lines.len() > 1 {
            lines.pop();
        }
        let tabs = lines.iter().filter(|l| l.starts_with('\t')).count()
            > lines.iter().filter(|l| l.starts_with("  ")).count();
        Self {
            lines,
            cursor: Pos::default(),
            anchor: None,
            goal: None,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved_id: 0,
            format: Format { crlf, final_newline, bom, tabs },
        }
    }

    /// The text as the file stores it: same line endings, final newline and
    /// byte order mark as when it was read.
    pub fn to_text(&self) -> String {
        let eol = if self.format.crlf { "\r\n" } else { "\n" };
        let mut text = String::new();
        if self.format.bom {
            text.push('\u{feff}');
        }
        text.push_str(&self.lines.join(eol));
        if self.format.final_newline {
            text.push_str(eol);
        }
        text
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn cursor(&self) -> Pos {
        self.cursor
    }

    /// The selected range, start first, when something is selected.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.anchor.filter(|a| *a != self.cursor)?;
        Some(if anchor < self.cursor { (anchor, self.cursor) } else { (self.cursor, anchor) })
    }

    pub fn is_dirty(&self) -> bool {
        self.current_id() != self.saved_id
    }

    pub fn mark_saved(&mut self) {
        self.saved_id = self.current_id();
    }

    fn current_id(&self) -> u64 {
        self.undo.last().map_or(0, |c| c.id)
    }

    // --- Reading -----------------------------------------------------------

    /// The text between `start` and `end`.
    fn text_between(&self, start: Pos, end: Pos) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.col..end.col].to_owned();
        }
        let mut text = self.lines[start.line][start.col..].to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            text.push('\n');
            text.push_str(line);
        }
        text.push('\n');
        text.push_str(&self.lines[end.line][..end.col]);
        text
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection().map(|(start, end)| self.text_between(start, end))
    }

    /// Screen column of `pos`, counting tabs as up to [`TAB_WIDTH`] columns.
    pub fn column(&self, pos: Pos) -> usize {
        let line = &self.lines[pos.line];
        display_width(&line[..pos.col.min(line.len())])
    }

    /// The position in `line` closest to screen column `column`.
    pub fn pos_at_column(&self, line: usize, column: usize) -> Pos {
        let line = line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut width = 0;
        for (i, ch) in text.char_indices() {
            let next = advance(width, ch);
            // Past the middle of the character: after it.
            if column < next && column * 2 < width + next {
                return Pos::new(line, i);
            }
            if column < next {
                return Pos::new(line, i + ch.len_utf8());
            }
            width = next;
        }
        Pos::new(line, text.len())
    }

    // --- Changing ----------------------------------------------------------

    /// Replaces the text between `start` and `end` with `text`; returns where
    /// the new text ends. The primitive every change goes through.
    fn splice(&mut self, start: Pos, end: Pos, text: &str) -> Pos {
        let suffix = self.lines[end.line][end.col..].to_owned();
        let mut new_lines = text.split('\n');
        let first = new_lines.next().unwrap_or_default();
        let head = &mut self.lines[start.line];
        head.truncate(start.col);
        head.push_str(first);
        let rest: Vec<String> = new_lines.map(str::to_owned).collect();
        let end_pos = if rest.is_empty() {
            Pos::new(start.line, head.len())
        } else {
            Pos::new(start.line + rest.len(), rest.last().map_or(0, String::len))
        };
        let removed_lines = end.line - start.line;
        self.lines.splice(start.line + 1..=start.line + removed_lines, rest);
        self.lines[end_pos.line].push_str(&suffix);
        end_pos
    }

    fn replace(&mut self, start: Pos, end: Pos, text: &str, typing: bool) {
        let removed = self.text_between(start, end);
        let cursor_before = self.cursor;
        let cursor_after = self.splice(start, end, text);
        self.cursor = cursor_after;
        self.anchor = None;
        self.goal = None;
        self.redo.clear();
        // Typing goes on where the last typing ended: one undo step.
        if typing
            && let Some(last) = self.undo.last_mut()
            && last.typing
            && last.removed.is_empty()
            && removed.is_empty()
            && last.cursor_after == start
            && last.inserted.len() < MAX_TYPING_UNDO
            && last.id != self.saved_id
        {
            last.inserted.push_str(text);
            last.cursor_after = cursor_after;
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(Change {
            start,
            removed,
            inserted: text.to_owned(),
            cursor_before,
            cursor_after,
            typing,
            id,
        });
    }

    /// Types or pastes `text`, replacing the selection.
    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        let typing = !text.contains('\n') && text.chars().count() == 1;
        self.replace(start, end, &text, typing);
    }

    /// Enter: a new line indented like the current one.
    pub fn newline(&mut self) {
        let line = &self.lines[self.cursor.line];
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let indent = &indent[..indent.len().min(self.cursor.col)];
        self.insert(&format!("\n{indent}"));
    }

    /// Tab: indents with what the file uses.
    pub fn tab(&mut self) {
        if self.format.tabs {
            self.insert("\t");
        } else {
            let spaces = TAB_WIDTH - self.column(self.cursor) % TAB_WIDTH;
            self.insert(&" ".repeat(spaces));
        }
    }

    pub fn backspace(&mut self, word: bool) {
        if !self.delete_selection() {
            let motion = if word { Motion::WordLeft } else { Motion::Left };
            let start = self.moved(self.cursor, motion);
            self.replace(start, self.cursor, "", false);
        }
    }

    pub fn delete(&mut self, word: bool) {
        if !self.delete_selection() {
            let motion = if word { Motion::WordRight } else { Motion::Right };
            let end = self.moved(self.cursor, motion);
            self.replace(self.cursor, end, "", false);
        }
    }

    /// Deletes the selection, if any. Returns whether there was one.
    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else { return false };
        self.replace(start, end, "", false);
        true
    }

    /// Removes the selection and returns it.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected_text()?;
        self.delete_selection();
        Some(text)
    }

    pub fn undo(&mut self) {
        let Some(change) = self.undo.pop() else { return };
        let end = end_of(change.start, &change.inserted);
        self.splice(change.start, end, &change.removed);
        self.cursor = change.cursor_before;
        self.anchor = None;
        self.goal = None;
        self.redo.push(change);
    }

    pub fn redo(&mut self) {
        let Some(change) = self.redo.pop() else { return };
        let end = end_of(change.start, &change.removed);
        self.splice(change.start, end, &change.inserted);
        self.cursor = change.cursor_after;
        self.anchor = None;
        self.goal = None;
        self.undo.push(change);
    }

    // --- Moving ------------------------------------------------------------

    /// Moves the cursor; with `select`, the selection grows or shrinks.
    /// Without it, Left and Right first collapse a selection to its side.
    pub fn move_cursor(&mut self, motion: Motion, select: bool) {
        if !select && let Some((start, end)) = self.selection() {
            match motion {
                Motion::Left => return self.set_cursor(start, false),
                Motion::Right => return self.set_cursor(end, false),
                _ => {}
            }
        }
        let vertical =
            matches!(motion, Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_));
        let goal = self.goal.unwrap_or_else(|| self.column(self.cursor));
        let target = match motion {
            Motion::Up => self.pos_at_column(self.cursor.line.saturating_sub(1), goal),
            Motion::Down => self.pos_at_column(self.cursor.line + 1, goal),
            Motion::PageUp(n) => self.pos_at_column(self.cursor.line.saturating_sub(n), goal),
            Motion::PageDown(n) => self.pos_at_column(self.cursor.line + n, goal),
            _ => self.moved(self.cursor, motion),
        };
        // Up on the first line goes to its start, down on the last to its end.
        let target = match motion {
            Motion::Up | Motion::PageUp(_) if self.cursor.line == 0 => Pos::default(),
            Motion::Down | Motion::PageDown(_) if self.cursor.line + 1 == self.lines.len() => {
                Pos::new(self.cursor.line, self.lines[self.cursor.line].len())
            }
            _ => target,
        };
        self.set_cursor(target, select);
        if vertical {
            self.goal = Some(goal);
        }
    }

    /// Puts the cursor at `pos` (a click); with `select`, from the selection's
    /// start (a drag, or Shift+click).
    pub fn set_cursor(&mut self, pos: Pos, select: bool) {
        let line = pos.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut col = pos.col.min(text.len());
        while !text.is_char_boundary(col) {
            col -= 1;
        }
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = Pos::new(line, col);
        self.goal = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Pos::default());
        let last = self.lines.len() - 1;
        self.cursor = Pos::new(last, self.lines[last].len());
    }

    /// Selects the word at `pos` (a double click).
    pub fn select_word(&mut self, pos: Pos) {
        self.set_cursor(pos, false);
        let pos = self.cursor;
        let text = &self.lines[pos.line];
        let class_at = |i: usize| text[i..].chars().next().map(class);
        let Some(here) =
            class_at(pos.col).or_else(|| text[..pos.col].chars().next_back().map(class))
        else {
            return;
        };
        let start = text[..pos.col]
            .char_indices()
            .rev()
            .take_while(|(_, c)| class(*c) == here)
            .last()
            .map_or(pos.col, |(i, _)| i);
        let end = text[pos.col..]
            .char_indices()
            .find(|(_, c)| class(*c) != here)
            .map_or(text.len(), |(i, _)| pos.col + i);
        self.anchor = Some(Pos::new(pos.line, start));
        self.cursor = Pos::new(pos.line, end);
    }

    /// Where `from` ends up after a horizontal or whole-document `motion`.
    fn moved(&self, from: Pos, motion: Motion) -> Pos {
        let text = &self.lines[from.line];
        let last_line = self.lines.len() - 1;
        match motion {
            Motion::Left if from.col == 0 && from.line > 0 => {
                Pos::new(from.line - 1, self.lines[from.line - 1].len())
            }
            Motion::Left => {
                let len = text[..from.col].chars().next_back().map_or(0, char::len_utf8);
                Pos::new(from.line, from.col - len)
            }
            Motion::Right if from.col == text.len() && from.line < last_line => {
                Pos::new(from.line + 1, 0)
            }
            Motion::Right => {
                let len = text[from.col..].chars().next().map_or(0, char::len_utf8);
                Pos::new(from.line, from.col + len)
            }
            Motion::WordLeft if from.col == 0 => self.moved(from, Motion::Left),
            Motion::WordLeft => {
                // Skip spaces, then the run of one kind of character.
                let before = &text[..from.col];
                let trimmed = before.trim_end_matches(char::is_whitespace);
                let kind = trimmed.chars().next_back().map(class);
                let start = trimmed
                    .char_indices()
                    .rev()
                    .take_while(|(_, c)| Some(class(*c)) == kind)
                    .last()
                    .map_or(trimmed.len(), |(i, _)| i);
                Pos::new(from.line, start)
            }
            Motion::WordRight if from.col == text.len() => self.moved(from, Motion::Right),
            Motion::WordRight => {
                let after = &text[from.col..];
                let kind = after.chars().next().map(class);
                let run = after.find(|c| Some(class(c)) != kind).unwrap_or(after.len());
                let rest = &after[run..];
                let spaces = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
                Pos::new(from.line, from.col + run + spaces)
            }
            Motion::Home => {
                let indent = text.len() - text.trim_start().len();
                Pos::new(from.line, if from.col == indent { 0 } else { indent })
            }
            Motion::End => Pos::new(from.line, text.len()),
            Motion::DocStart => Pos::default(),
            Motion::DocEnd => Pos::new(last_line, self.lines[last_line].len()),
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_) => from,
        }
    }
}

/// Kinds of characters a word move stops between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Other
    }
}

/// Where text inserted at `start` ends.
fn end_of(start: Pos, text: &str) -> Pos {
    match text.rfind('\n') {
        Some(i) => Pos::new(start.line + text.matches('\n').count(), text.len() - i - 1),
        None => Pos::new(start.line, start.col + text.len()),
    }
}

/// Screen column after `ch` when it starts at `width`.
fn advance(width: usize, ch: char) -> usize {
    if ch == '\t' {
        return width + TAB_WIDTH - width % TAB_WIDTH;
    }
    // 2 for CJK and emoji, 0 for accents that go on the letter before.
    width + ch.width().unwrap_or(1)
}

/// Screen columns `text` takes, tabs expanded.
pub fn display_width(text: &str) -> usize {
    text.chars().fold(0, advance)
}

/// The characters of `line` shown in a view `cols` wide that starts at
/// column `from`, with their column in it. The last one is "…" when the line
/// goes on.
pub fn visible_columns(line: &str, from: usize, cols: usize) -> Vec<(usize, char)> {
    let goes_on = display_width(line) > from + cols;
    let end = from + if goes_on { cols.saturating_sub(1) } else { cols };
    let mut shown = Vec::new();
    let mut column = 0;
    for ch in line.chars() {
        let next = advance(column, ch);
        if next > end {
            break;
        }
        if column >= from && ch != '\t' {
            let mark = next == column;
            shown.push(((column - from).saturating_sub(usize::from(mark)), ch));
        }
        column = next;
    }
    if goes_on && cols > 0 {
        shown.push((cols - 1, '…'));
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_columns_match_the_cursor_columns() {
        assert_eq!(visible_columns("a\tb", 0, 9), [(0, 'a'), (TAB_WIDTH, 'b')]);
        assert_eq!(visible_columns("abcdef", 2, 3), [(0, 'c'), (1, 'd'), (2, '…')]);
        assert_eq!(visible_columns("abcde", 2, 3), [(0, 'c'), (1, 'd'), (2, 'e')]);
        let b = Buffer::from_text("日b");
        let after = b.column(Pos::new(0, "日".len()));
        assert_eq!(visible_columns("日b", 0, 9), [(0, '日'), (after, 'b')]);
        assert!(visible_columns("abc", 0, 0).iter().all(|(_, ch)| *ch != '…'));
    }

    fn text(b: &Buffer) -> String {
        b.lines().join("\n")
    }

    #[test]
    fn saving_keeps_the_file_format() {
        for original in ["a\r\nb\r\n", "a\nb", "\u{feff}x\n", "", "solo"] {
            assert_eq!(Buffer::from_text(original).to_text(), original);
        }
    }

    #[test]
    fn typing_newlines_and_undo() {
        let mut b = Buffer::from_text("    fn main() {}\n");
        b.move_cursor(Motion::End, false);
        b.move_cursor(Motion::Left, false);
        b.newline();
        assert_eq!(text(&b), "    fn main() {\n    }");
        assert_eq!(b.cursor(), Pos::new(1, 4));
        for ch in "let".chars() {
            b.insert(&ch.to_string());
        }
        assert_eq!(text(&b), "    fn main() {\n    let}");
        assert!(b.is_dirty());
        b.undo();
        assert_eq!(text(&b), "    fn main() {\n    }", "the typing is one step");
        b.undo();
        assert_eq!(text(&b), "    fn main() {}");
        assert!(!b.is_dirty(), "back as it was read");
        b.redo();
        b.redo();
        assert_eq!(text(&b), "    fn main() {\n    let}");
    }

    #[test]
    fn saved_state_is_tracked_through_undo() {
        let mut b = Buffer::from_text("a");
        b.insert("b");
        b.mark_saved();
        assert!(!b.is_dirty());
        b.insert("c");
        assert!(b.is_dirty());
        b.undo();
        assert!(!b.is_dirty(), "undone to what was saved");
        b.undo();
        assert!(b.is_dirty(), "before what was saved");
    }

    #[test]
    fn selection_replace_cut_and_multiline_delete() {
        let mut b = Buffer::from_text("one two\nthree");
        b.move_cursor(Motion::WordRight, true);
        assert_eq!(b.selected_text().as_deref(), Some("one "));
        b.insert("1 ");
        assert_eq!(text(&b), "1 two\nthree");
        b.move_cursor(Motion::DocEnd, true);
        assert_eq!(b.cut().as_deref(), Some("two\nthree"));
        assert_eq!(text(&b), "1 ");
        b.insert("a\nb\nc");
        b.set_cursor(Pos::new(0, 1), false);
        b.set_cursor(Pos::new(2, 0), true);
        b.backspace(false);
        assert_eq!(text(&b), "1c");
    }

    #[test]
    fn backspace_and_delete_join_lines() {
        let mut b = Buffer::from_text("ab\ncd");
        b.set_cursor(Pos::new(1, 0), false);
        b.backspace(false);
        assert_eq!(text(&b), "abcd");
        assert_eq!(b.cursor(), Pos::new(0, 2));
        b.insert("\n");
        b.move_cursor(Motion::Up, false);
        b.move_cursor(Motion::End, false);
        b.delete(false);
        assert_eq!(text(&b), "abcd");
    }

    #[test]
    fn word_moves_and_home() {
        let mut b = Buffer::from_text("  let x = foo_bar(1);");
        b.move_cursor(Motion::End, false);
        b.move_cursor(Motion::WordLeft, false);
        assert_eq!(b.cursor().col, "  let x = foo_bar(1".len());
        // "1", "(", then "foo_bar": each run of one kind is a stop.
        b.move_cursor(Motion::WordLeft, false);
        b.move_cursor(Motion::WordLeft, false);
        b.move_cursor(Motion::WordLeft, false);
        assert_eq!(b.cursor().col, "  let x = ".len());
        b.backspace(true);
        assert_eq!(text(&b), "  let x foo_bar(1);");
        b.move_cursor(Motion::Home, false);
        assert_eq!(b.cursor().col, 2, "first non-blank");
        b.move_cursor(Motion::Home, false);
        assert_eq!(b.cursor().col, 0, "then the line start");
        b.move_cursor(Motion::WordRight, false);
        assert_eq!(b.cursor().col, 2, "over the indent");
    }

    #[test]
    fn up_and_down_keep_the_column_across_tabs_and_short_lines() {
        let mut b = Buffer::from_text("\tabc\nx\n12345678");
        b.set_cursor(Pos::new(0, 3), false); // after "\tab": column 6
        assert_eq!(b.column(b.cursor()), 6);
        b.move_cursor(Motion::Down, false);
        assert_eq!(b.cursor(), Pos::new(1, 1), "short line: its end");
        b.move_cursor(Motion::Down, false);
        assert_eq!(b.cursor(), Pos::new(2, 6), "back to column 6");
        b.move_cursor(Motion::Down, false);
        assert_eq!(b.cursor(), Pos::new(2, 8), "last line: its end");
    }

    #[test]
    fn non_ascii_text_moves_by_characters() {
        let mut b = Buffer::from_text("año ñ");
        b.move_cursor(Motion::Right, false);
        b.move_cursor(Motion::Right, false);
        assert_eq!(b.cursor().col, "añ".len());
        b.backspace(false);
        assert_eq!(text(&b), "ao ñ");
        b.select_word(Pos::new(0, 4));
        assert_eq!(b.selected_text().as_deref(), Some("ñ"));
    }

    #[test]
    fn tab_indents_like_the_file() {
        let mut spaces = Buffer::from_text("  a");
        spaces.set_cursor(Pos::new(0, 2), false);
        spaces.tab();
        assert_eq!(text(&spaces), "    a");
        let mut tabs = Buffer::from_text("\ta\n\tb");
        tabs.tab();
        assert_eq!(text(&tabs), "\t\ta\n\tb");
    }

    #[test]
    fn tabs_expand_to_the_next_stop() {
        assert_eq!(visible_columns("\tx\tyz", 0, 20), [(4, 'x'), (8, 'y'), (9, 'z')]);
        assert_eq!(display_width("ab\t"), 4);
    }
}
