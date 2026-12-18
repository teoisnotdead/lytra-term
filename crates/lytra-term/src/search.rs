//! The search bar of a pane (Ctrl+F): what is searched, what was found and
//! which match is the current one. `lytra_term_terminal` finds the text.

use lytra_term_config::Theme;
use lytra_term_core::{Rect, ScreenSnapshot};
use lytra_term_render::{FontKind, Painter, TextStyle};
use lytra_term_terminal::{TextMatch, TextPoint};

use crate::chrome::{self, ICON_CLOSE, Icon};
use crate::editor::Editor;
use crate::tooltip::Tip;

const ICON_UP: Icon = Icon { glyph: '\u{E70E}', fallback: '↑' };
const ICON_DOWN: Icon = Icon { glyph: '\u{E70D}', fallback: '↓' };

/// What is under the pointer in the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Text,
    Older,
    Newer,
    Close,
}

#[derive(Debug)]
pub struct Search {
    pub query: Editor,
    /// The bar has the keyboard.
    pub focused: bool,
    /// The text changed since it was searched.
    pub stale: bool,
    /// Oldest first.
    matches: Vec<TextMatch>,
    current: Option<usize>,
    /// Row the search goes up from: the bottom of the view when it opened,
    /// then the current match.
    anchor: usize,
}

impl Search {
    pub fn new(anchor: usize) -> Self {
        Self {
            query: Editor::default(),
            focused: true,
            stale: false,
            matches: Vec::new(),
            current: None,
            anchor,
        }
    }

    /// Matches of a query just typed: the current one is the nearest going
    /// up, since the latest output is at the bottom.
    pub fn set_matches(&mut self, matches: Vec<TextMatch>) {
        let above = matches.partition_point(|m| m.start.row <= self.anchor);
        self.current = (!matches.is_empty()).then(|| above.saturating_sub(1));
        self.matches = matches;
        self.stale = false;
    }

    /// Matches of the same query after new output: the current one stays.
    pub fn refresh(&mut self, matches: Vec<TextMatch>) {
        let kept = self.current().and_then(|m| matches.binary_search(&m).ok());
        self.set_matches(matches);
        if kept.is_some() {
            self.current = kept;
        }
    }

    pub fn current(&self) -> Option<TextMatch> {
        self.matches.get(self.current?).copied()
    }

    /// Goes to the next match up (older) or down, around the ends.
    pub fn step(&mut self, older: bool) {
        let (Some(at), count) = (self.current, self.matches.len()) else { return };
        let next = if older { at + count - 1 } else { at + 1 } % count;
        self.current = Some(next);
        self.anchor = self.matches[next].start.row;
    }

    /// "3/12", counting from the top.
    fn count(&self) -> Option<String> {
        let at = self.current.map_or(0, |at| at + 1);
        (!self.query.text().is_empty()).then(|| format!("{at}/{}", self.matches.len()))
    }

    /// Colors the matches in `screen`, whose first row is `top`.
    pub fn highlight(&self, screen: &mut ScreenSnapshot, top: usize, theme: &Theme) {
        let size = screen.size();
        let bottom = top + usize::from(size.rows);
        let first = self.matches.partition_point(|m| m.end.row < top);
        let visible = self.matches[first..].iter().take_while(|m| m.start.row < bottom);
        for (i, found) in visible.enumerate() {
            let current = self.current == Some(first + i);
            let mut at = found.start;
            while at <= found.end {
                let row = at.row.checked_sub(top).and_then(|row| u16::try_from(row).ok());
                if let Some(cell) = row.and_then(|row| screen.get_mut(at.col, row)) {
                    if current {
                        (cell.fg, cell.bg) = (theme.background, theme.accent);
                    } else {
                        cell.bg = theme.background.mix(theme.accent, 0.35);
                    }
                }
                at = if at.col + 1 < size.cols {
                    TextPoint { col: at.col + 1, ..at }
                } else {
                    TextPoint { row: at.row + 1, col: 0 }
                };
            }
        }
    }
}

/// Where the bar goes: the top right corner of the text.
#[derive(Debug, Clone, Copy)]
pub struct Bar {
    rect: Rect,
    older: Rect,
    newer: Rect,
    close: Rect,
}

impl Bar {
    pub fn layout(area: Rect, scale: f32) -> Self {
        let s = |v: f32| (v * scale).round();
        let margin = s(10.0);
        let w = s(340.0).min((area.w - 2.0 * margin).max(0.0));
        let rect = Rect::new(area.x + area.w - w - margin, area.y + margin, w, s(36.0));
        let (button, inset) = (s(28.0), s(4.0));
        let at = |n: f32| Rect {
            x: rect.x + rect.w - inset - n * button,
            y: rect.y + inset,
            w: button,
            h: rect.h - 2.0 * inset,
        };
        Self { rect, older: at(3.0), newer: at(2.0), close: at(1.0) }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let buttons =
            [(self.older, Hit::Older), (self.newer, Hit::Newer), (self.close, Hit::Close)];
        let button = buttons.into_iter().find(|(rect, _)| rect.contains(x, y));
        Some(button.map_or(Hit::Text, |(_, hit)| hit))
    }

    /// What the button under the pointer does.
    pub fn tip(&self, hit: Hit) -> Option<Tip> {
        Some(match hit {
            Hit::Older => Tip::new(self.older, "Previous result", Some("Enter")),
            Hit::Newer => Tip::new(self.newer, "Next result", Some("Shift+Enter")),
            Hit::Close => Tip::new(self.close, "Close", Some("Esc")),
            Hit::Text => return None,
        })
    }

    pub fn paint(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        scale: f32,
        search: &Search,
        cursor_visible: bool,
        hover: Option<Hit>,
    ) {
        let s = |v: f32| (v * scale).round();
        let r = self.rect;
        let line = s(1.0).max(1.0);
        let edge = if search.focused { theme.accent } else { theme.border };
        p.rounded_rect(r, s(6.0), edge, 1.0);
        let inside = Rect::new(r.x + line, r.y + line, r.w - 2.0 * line, r.h - 2.0 * line);
        p.rounded_rect(inside, s(6.0) - line, theme.surface, 1.0);

        let buttons = [
            (self.older, Hit::Older, ICON_UP),
            (self.newer, Hit::Newer, ICON_DOWN),
            (self.close, Hit::Close, ICON_CLOSE),
        ];
        for (rect, hit, icon) in buttons {
            let hovered = hover == Some(hit);
            if hovered {
                p.rounded_rect(rect, s(4.0), theme.border, 1.0);
            }
            let color = if hovered { theme.foreground } else { theme.muted };
            chrome::button_icon(p, rect, icon, s(9.0), color);
        }

        let mono = |color| TextStyle { font: FontKind::Mono, size: s(13.0), color };
        let text_h = p.line_height(mono(theme.foreground));
        let y = r.y + ((r.h - text_h) / 2.0).round();
        let left = r.x + s(12.0);
        let mut right = self.older.x - s(8.0);
        if let Some(count) = search.count() {
            let color = if search.current.is_some() { theme.muted } else { theme.danger };
            let style = TextStyle { font: FontKind::Ui, size: s(12.0), color };
            right -= p.measure(&count, style);
            let count_y = r.y + ((r.h - p.line_height(style)) / 2.0).round();
            p.text(right, count_y, &count, style);
            right -= s(10.0);
        }

        // A text that does not fit shows the part around the cursor.
        let room = (right - left).max(0.0);
        let advance = p.measure("0", mono(theme.foreground)).max(1.0);
        let fit = (room / advance) as usize;
        let before = search.query.before_cursor().chars().count();
        let skip = before.saturating_sub(fit.saturating_sub(1));
        if search.query.text().is_empty() {
            p.text_clipped(left, y, "Find", mono(theme.muted), room);
        } else {
            let shown: String = search.query.text().chars().skip(skip).take(fit).collect();
            p.text(left, y, &shown, mono(theme.foreground));
        }
        if cursor_visible {
            let x = left + (before - skip) as f32 * advance;
            p.rect(x.round(), y, s(2.0).max(2.0), text_h, theme.accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lytra_term_core::GridSize;

    fn found(row: usize) -> TextMatch {
        TextMatch { start: TextPoint { row, col: 0 }, end: TextPoint { row, col: 2 } }
    }

    fn search(anchor: usize, rows: &[usize]) -> Search {
        let mut search = Search::new(anchor);
        search.set_matches(rows.iter().copied().map(found).collect());
        search
    }

    fn row(search: &Search) -> Option<usize> {
        search.current().map(|m| m.start.row)
    }

    #[test]
    fn starts_at_the_nearest_match_going_up() {
        assert_eq!(row(&search(50, &[3, 20, 80])), Some(20));
        assert_eq!(row(&search(1, &[3, 20])), Some(3), "none above: the first below");
        assert_eq!(row(&search(50, &[])), None);
    }

    #[test]
    fn steps_around_the_ends() {
        let mut s = search(100, &[3, 20, 80]);
        s.step(false);
        assert_eq!(row(&s), Some(3));
        s.step(true);
        s.step(true);
        assert_eq!(row(&s), Some(20));
        let mut none = search(100, &[]);
        none.step(true);
        assert_eq!(row(&none), None);
    }

    #[test]
    fn new_output_keeps_the_current_match() {
        let mut s = search(100, &[3, 20]);
        s.step(true);
        s.refresh([3, 20, 120].map(found).to_vec());
        assert_eq!(row(&s), Some(3));
        s.refresh(vec![found(20)]);
        assert_eq!(row(&s), Some(20), "gone: the nearest one");
    }

    #[test]
    fn highlights_the_visible_part_of_a_match_that_wraps() {
        let theme = Theme::default();
        let mut screen = ScreenSnapshot::default();
        screen.reset(GridSize { cols: 4, rows: 2 }, theme.foreground, theme.background);
        let mut s = Search::new(10);
        let wrapped =
            TextMatch { start: TextPoint { row: 9, col: 2 }, end: TextPoint { row: 10, col: 1 } };
        s.set_matches(vec![wrapped]);
        s.highlight(&mut screen, 10, &theme);
        let lit: Vec<bool> = screen.cells().iter().map(|c| c.bg == theme.accent).collect();
        assert_eq!(lit, [true, true, false, false, false, false, false, false]);
    }

    #[test]
    fn the_bar_has_its_buttons_at_the_right() {
        let bar = Bar::layout(Rect::new(100.0, 50.0, 800.0, 400.0), 1.0);
        assert_eq!(bar.hit(880.0, 78.0), Some(Hit::Close));
        assert_eq!(bar.hit(850.0, 78.0), Some(Hit::Newer));
        assert_eq!(bar.hit(822.0, 78.0), Some(Hit::Older));
        assert_eq!(bar.hit(600.0, 78.0), Some(Hit::Text));
        assert_eq!(bar.hit(300.0, 78.0), None);
    }
}
