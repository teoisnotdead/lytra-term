//! The list that opens above the input box: past commands (Up) or
//! completions (Tab). Pure state; `input_box.rs` draws it.

use std::ops::Range;

use crate::complete::Completion;
use crate::history::Entry;

/// Rows shown at once; the list scrolls past that.
pub const MAX_ROWS: usize = 12;
/// Rows kept visible beyond the selection while scrolling, so the next one
/// is always in sight.
const MARGIN: usize = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuKind {
    History,
    /// Replaces this byte range of the line (the word being completed).
    Completion {
        range: Range<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub replacement: String,
    pub is_dir: bool,
    /// When a past command last ran (Unix seconds), if known.
    pub time: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub kind: MenuKind,
    pub items: Vec<Item>,
    pub selected: usize,
    /// First row shown.
    top: usize,
}

impl Menu {
    /// Past commands, oldest first; the newest (at the bottom) is selected.
    pub fn history(entries: Vec<Entry>) -> Option<Self> {
        let items: Vec<Item> = entries
            .into_iter()
            .map(|e| Item {
                label: e.command.clone(),
                replacement: e.command,
                is_dir: false,
                time: e.time,
            })
            .collect();
        let last = items.len().checked_sub(1)?;
        let mut menu = Self { kind: MenuKind::History, items, selected: 0, top: 0 };
        menu.select(last);
        Some(menu)
    }

    /// Completions, the first one selected.
    pub fn completion(completion: Completion) -> Option<Self> {
        if completion.items.is_empty() {
            return None;
        }
        let items = completion
            .items
            .into_iter()
            .map(|c| Item {
                label: c.label,
                replacement: c.replacement,
                is_dir: c.is_dir,
                time: None,
            })
            .collect();
        Some(Self {
            kind: MenuKind::Completion { range: completion.range },
            items,
            selected: 0,
            top: 0,
        })
    }

    pub fn is_history(&self) -> bool {
        self.kind == MenuKind::History
    }

    pub fn selected_item(&self) -> &Item {
        &self.items[self.selected]
    }

    /// Moves the selection up; completions wrap around.
    pub fn up(&mut self) {
        let last = self.items.len() - 1;
        let to = match (self.selected, &self.kind) {
            (0, MenuKind::Completion { .. }) => last,
            (i, _) => i.saturating_sub(1),
        };
        self.select(to);
    }

    /// Moves the selection down. Returns `false` when going past the
    /// newest command, which closes the history.
    pub fn down(&mut self) -> bool {
        let last = self.items.len() - 1;
        match (self.selected, &self.kind) {
            (i, MenuKind::History) if i == last => false,
            (i, MenuKind::Completion { .. }) if i == last => {
                self.select(0);
                true
            }
            (i, _) => {
                self.select(i + 1);
                true
            }
        }
    }

    /// Rows to draw: a window of at most [`MAX_ROWS`] around the selection.
    pub fn visible(&self) -> Range<usize> {
        self.top..(self.top + MAX_ROWS).min(self.items.len())
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        let rows = MAX_ROWS.min(self.items.len());
        let max_top = self.items.len() - rows;
        // Scroll so `MARGIN` rows stay visible on each side of the selection.
        if index < self.top + MARGIN {
            self.top = index.saturating_sub(MARGIN);
        } else if index + MARGIN >= self.top + rows {
            self.top = (index + MARGIN + 1).saturating_sub(rows);
        }
        self.top = self.top.min(max_top);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(n: usize) -> Menu {
        let entries = (0..n).map(|i| Entry { command: format!("cmd{i}"), time: None }).collect();
        Menu::history(entries).expect("menu")
    }

    #[test]
    fn history_starts_at_the_newest_and_scrolls_with_a_margin() {
        let mut m = history(20);
        assert_eq!(m.selected_item().label, "cmd19");
        assert_eq!(m.visible(), 8..20);
        for _ in 0..10 {
            m.up();
        }
        assert_eq!(m.selected, 9);
        assert_eq!(m.visible(), 8..20, "row 8 is still in sight above");
        m.up();
        assert_eq!(m.visible(), 7..19, "scrolls before reaching the edge");
        for _ in 0..30 {
            m.up();
        }
        assert_eq!(m.selected, 0, "stops at the oldest");
        assert_eq!(m.visible(), 0..12);
    }

    #[test]
    fn short_lists_never_scroll() {
        let mut m = history(3);
        m.up();
        m.up();
        assert_eq!(m.visible(), 0..3);
    }

    #[test]
    fn down_past_the_newest_closes_the_history() {
        let mut m = history(2);
        m.up();
        assert!(m.down());
        assert!(!m.down());
        assert_eq!(Menu::history(Vec::new()), None);
    }

    #[test]
    fn completions_wrap_around() {
        let item = |s: &str| crate::complete::Candidate {
            replacement: s.into(),
            label: s.into(),
            is_dir: false,
        };
        let mut m = Menu::completion(Completion { range: 0..1, items: vec![item("a"), item("b")] })
            .expect("menu");
        m.up();
        assert_eq!(m.selected, 1);
        assert!(m.down());
        assert_eq!(m.selected, 0);
    }
}
