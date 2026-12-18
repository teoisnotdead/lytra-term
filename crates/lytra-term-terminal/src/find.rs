//! Text search in a terminal's screen and history.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;

use crate::integration::parse_block_uri;

/// A cell of the whole text. Rows count from the oldest line kept, so they
/// stay the same while new output arrives (until the history is full).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPoint {
    pub row: usize,
    pub col: u16,
}

/// Text found by a search, both ends included. It may wrap over rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextMatch {
    pub start: TextPoint,
    pub end: TextPoint,
}

/// Where `query` appears, oldest first, whatever the case of its letters.
/// The prompt waiting for a command is left out: the input box hides it.
pub(crate) fn find<T>(term: &Term<T>, query: &str) -> Vec<TextMatch> {
    let query: Vec<char> = query.chars().map(fold).collect();
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    let grid = term.grid();
    let top = grid.topmost_line().0;
    let end = prompt_line(term).unwrap_or(grid.bottommost_line().0 + 1);
    let last_col = grid.columns() - 1;
    let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;

    // One line of text at a time, joining the rows it wraps over.
    let (mut text, mut cells) = (Vec::new(), Vec::new());
    for (abs, line) in (top..end).enumerate() {
        let row = &grid[Line(line)];
        for col in 0..=last_col {
            let cell = &row[Column(col)];
            if !cell.flags.intersects(spacers) {
                text.push(fold(cell.c));
                cells.push(TextPoint { row: abs, col: col as u16 });
            }
        }
        if row[Column(last_col)].flags.contains(Flags::WRAPLINE) && line + 1 < end {
            continue;
        }
        let mut at = 0;
        while at + query.len() <= text.len() {
            if text[at..at + query.len()] == query[..] {
                found.push(TextMatch { start: cells[at], end: cells[at + query.len() - 1] });
                at += query.len();
            } else {
                at += 1;
            }
        }
        text.clear();
        cells.clear();
    }
    found
}

/// Lowercase, keeping one character for each.
fn fold(ch: char) -> char {
    match ch {
        '\0' => ' ',
        _ if ch.is_ascii() => ch.to_ascii_lowercase(),
        _ => ch.to_lowercase().next().unwrap_or(ch),
    }
}

/// Grid line where the header of the waiting prompt starts: the shell waits
/// when the cursor is at the start of the line right under a header.
pub(crate) fn prompt_line<T>(term: &Term<T>) -> Option<i32> {
    let grid = term.grid();
    let cursor = grid.cursor.point;
    let tagged = |line: i32| {
        line >= grid.topmost_line().0
            && grid[Line(line)][Column(0)]
                .hyperlink()
                .is_some_and(|link| parse_block_uri(link.uri()).is_some())
    };
    if cursor.column != Column(0) || !tagged(cursor.line.0 - 1) {
        return None;
    }
    let mut line = cursor.line.0 - 1;
    while tagged(line - 1) {
        line -= 1;
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    fn term(cols: usize, rows: usize, output: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize::new(cols, rows), VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, output.as_bytes());
        term
    }

    /// Start and end of each match, as (row, col).
    fn found(term: &Term<VoidListener>, query: &str) -> Vec<[(usize, u16); 2]> {
        let at = |p: TextPoint| (p.row, p.col);
        find(term, query).iter().map(|m| [at(m.start), at(m.end)]).collect()
    }

    #[test]
    fn finds_in_the_history_and_the_screen_whatever_the_case() {
        let term = term(20, 2, "Error: uno\r\nnada\r\nun error\r\nERROR ERROR");
        assert_eq!(
            found(&term, "error"),
            [[(0, 0), (0, 4)], [(2, 3), (2, 7)], [(3, 0), (3, 4)], [(3, 6), (3, 10)]]
        );
        assert!(found(&term, "").is_empty());
        assert!(found(&term, "otro").is_empty());
    }

    #[test]
    fn finds_text_that_wraps_but_not_across_lines() {
        let term = term(6, 5, "abcdefgh\r\nij");
        assert_eq!(found(&term, "EFGH"), [[(0, 4), (1, 1)]]);
        assert!(found(&term, "hij").is_empty());
    }

    #[test]
    fn wide_characters_and_accents() {
        let term = term(20, 2, "日本 CANCIÓN");
        assert_eq!(found(&term, "canción"), [[(0, 5), (0, 11)]]);
        assert_eq!(found(&term, "本"), [[(0, 2), (0, 2)]]);
    }

    #[test]
    fn the_waiting_prompt_is_left_out() {
        let header = "\x1b]8;;lytra-term:block?s=-\x1b\\~\\casa\x1b]8;;\x1b\\\r\n";
        let waiting = term(20, 8, &format!("{header}ls casa\r\n\r\n{header}"));
        assert_eq!(prompt_line(&waiting), Some(3));
        assert_eq!(found(&waiting, "casa"), [[(0, 2), (0, 5)], [(1, 3), (1, 6)]]);
        let running = term(20, 8, &format!("{header}ls\r\n"));
        assert_eq!(prompt_line(&running), None);
    }
}
