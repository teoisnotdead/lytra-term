//! Links in the terminal's text: addresses written in the output, also when
//! they wrap over several rows, and the links programs tag with OSC 8.

use std::ops::Range;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;

use crate::integration::BLOCK_URI_PREFIX;

const SCHEMES: [&str; 3] = ["https://", "http://", "mailto:"];
/// Rows looked at above and below for the rest of a wrapped line.
const MAX_WRAPPED_ROWS: i32 = 32;

/// The address at `at` and the grid cells its text takes. The address comes
/// from a program: check its scheme before opening it.
pub(crate) fn link_at<T>(term: &Term<T>, at: Point) -> Option<(String, Vec<Point>)> {
    let grid = term.grid();
    let last_col = Column(grid.columns().checked_sub(1)?);
    let wraps = |line: i32| grid[Line(line)][last_col].flags.contains(Flags::WRAPLINE);

    // The whole line of text, joining the rows it wraps over.
    let (mut first, mut last) = (at.line.0, at.line.0);
    while first > grid.topmost_line().0 && at.line.0 - first < MAX_WRAPPED_ROWS && wraps(first - 1)
    {
        first -= 1;
    }
    while last < grid.bottommost_line().0 && last - at.line.0 < MAX_WRAPPED_ROWS && wraps(last) {
        last += 1;
    }
    let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
    let cells: Vec<Point> = (first..=last)
        .flat_map(|line| (0..=last_col.0).map(move |col| Point::new(Line(line), Column(col))))
        .filter(|&point| !grid[point].flags.intersects(spacers))
        .collect();
    let index = cells.iter().position(|&point| point == at)?;

    let tag = |i: usize| {
        grid[cells[i]].hyperlink().filter(|link| !link.uri().starts_with(BLOCK_URI_PREFIX))
    };
    if let Some(link) = tag(index) {
        let same = |&i: &usize| tag(i).as_ref() == Some(&link);
        let start = (0..index).rev().take_while(same).last().unwrap_or(index);
        let end = (index..cells.len()).take_while(same).last().unwrap_or(index) + 1;
        return Some((link.uri().to_owned(), cells[start..end].to_vec()));
    }

    let text: Vec<char> = cells.iter().map(|&point| grid[point].c).collect();
    let range = address_at(&text, index)?;
    Some((text[range.clone()].iter().collect(), cells[range].to_vec()))
}

/// The web or mail address in `text` that covers `index`.
fn address_at(text: &[char], index: usize) -> Option<Range<usize>> {
    let mut start = 0;
    while start <= index {
        let after_word = start > 0 && text[start - 1].is_alphanumeric();
        let scheme = SCHEMES.iter().find(|s| !after_word && starts_with(&text[start..], s));
        let Some(scheme) = scheme else {
            start += 1;
            continue;
        };
        let body = start + scheme.len();
        let end = body + text[body..].iter().take_while(|&&ch| in_address(ch)).count();
        let end = trim_end(text, body, end);
        if end > body && (start..end).contains(&index) {
            return Some(start..end);
        }
        start = end;
    }
    None
}

fn starts_with(text: &[char], prefix: &str) -> bool {
    text.len() >= prefix.len() && prefix.chars().zip(text).all(|(p, c)| c.eq_ignore_ascii_case(&p))
}

/// Characters an address may have; quotes, brackets like `<>` and the lines
/// of tables end it.
fn in_address(ch: char) -> bool {
    !ch.is_whitespace()
        && !ch.is_control()
        && !matches!(ch, '<' | '>' | '"' | '`' | '{' | '}' | '|' | '\\' | '^')
        && !('\u{2500}'..='\u{259f}').contains(&ch)
}

/// Leaves out the punctuation of the sentence around the address: a final
/// period, or the `)` of a parenthesis opened before it.
fn trim_end(text: &[char], start: usize, mut end: usize) -> usize {
    while end > start {
        let address = &text[start..end];
        let count = |ch: char| address.iter().filter(|&&c| c == ch).count();
        let extra = match text[end - 1] {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => true,
            ')' => count(')') > count('('),
            ']' => count(']') > count('['),
            _ => false,
        };
        if !extra {
            break;
        }
        end -= 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};

    use super::*;

    fn address(text: &str, at: &str) -> Option<String> {
        let chars: Vec<char> = text.chars().collect();
        let index = text[..text.find(at).expect("in the text")].chars().count();
        address_at(&chars, index).map(|range| chars[range].iter().collect())
    }

    fn term(cols: usize, output: &str) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize::new(cols, 5), VoidListener);
        Processor::<StdSyncHandler>::new().advance(&mut term, output.as_bytes());
        term
    }

    fn at(line: i32, col: usize) -> Point {
        Point::new(Line(line), Column(col))
    }

    #[test]
    fn finds_the_address_under_the_pointer() {
        let text = "Local: http://localhost:5173/ and HTTPS://b.dev/x?y=1#z";
        assert_eq!(address(text, "localhost").as_deref(), Some("http://localhost:5173/"));
        assert_eq!(address(text, "b.dev").as_deref(), Some("HTTPS://b.dev/x?y=1#z"));
        assert_eq!(address(text, "Local"), None);
        assert_eq!(address(text, "and"), None);
        assert_eq!(address("http:// alone", "http"), None);
        assert_eq!(address("xhttp://a.b", "a.b"), None);
    }

    #[test]
    fn leaves_out_what_surrounds_the_address() {
        assert_eq!(address("See https://a.b/c.", "a.b").as_deref(), Some("https://a.b/c"));
        assert_eq!(address("(https://a.b/c), ok", "a.b").as_deref(), Some("https://a.b/c"));
        assert_eq!(address("https://a.b/c_(d)", "a.b").as_deref(), Some("https://a.b/c_(d)"));
        assert_eq!(address("[x](https://a.b)", "a.b").as_deref(), Some("https://a.b"));
        assert_eq!(address("│https://a.b│", "a.b").as_deref(), Some("https://a.b"));
        assert_eq!(address("\"https://a.b\"", "a.b").as_deref(), Some("https://a.b"));
    }

    #[test]
    fn joins_an_address_that_wraps() {
        let term = term(10, "https://example.com/a b\r\nnext");
        for point in [at(0, 3), at(1, 0), at(2, 0)] {
            let (uri, cells) = link_at(&term, point).expect("a link");
            assert_eq!(uri, "https://example.com/a");
            assert_eq!((cells[0], cells[cells.len() - 1]), (at(0, 0), at(2, 0)));
        }
        assert!(link_at(&term, at(2, 2)).is_none());
        assert!(link_at(&term, at(3, 0)).is_none());
    }

    #[test]
    fn wide_characters_do_not_shift_the_address() {
        let (uri, cells) = link_at(&term(30, "日本 https://a.b"), at(0, 6)).expect("a link");
        assert_eq!((uri.as_str(), cells[0]), ("https://a.b", at(0, 5)));
    }

    #[test]
    fn tagged_text_links_to_its_target_but_block_headers_do_not() {
        let osc = |uri: &str| format!("a \x1b]8;;{uri}\x1b\\docs\x1b]8;;\x1b\\ b");
        let tagged = term(30, &osc("https://a.b"));
        let (uri, cells) = link_at(&tagged, at(0, 4)).expect("a link");
        assert_eq!((uri.as_str(), cells.len(), cells[0]), ("https://a.b", 4, at(0, 2)));
        assert!(link_at(&tagged, at(0, 0)).is_none());
        assert!(link_at(&term(30, &osc("lytra-term:block?s=1&d=5")), at(0, 4)).is_none());
    }
}
