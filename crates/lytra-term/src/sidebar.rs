//! The sidebar on the left: a file explorer, like Warp's.
//!
//! It shows the folder of the focused shell as a tree. Folders open and
//! close with a click; the app decides what a double click does. The tree
//! (what rows there are, which row is where) is plain data and is
//! unit-tested; only [`Sidebar::paint`] draws.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use lytra_term_config::Theme;
use lytra_term_core::Rect;
use lytra_term_render::{FontKind, Painter, TextStyle};

use crate::icons;

/// Sizes in logical pixels (multiplied by the display scale).
pub const WIDTH: f32 = 240.0;
const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 16.0;
const LEFT_PAD: f32 = 8.0;
const TOP_PAD: f32 = 8.0;
const FONT_SIZE: f32 = 12.5;
/// A folder with more entries than this shows only the first ones.
const MAX_ENTRIES: usize = 2000;

/// One line of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    /// 0 for the folder at the top, 1 for what is in it, and so on.
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

#[derive(Debug, Default)]
pub struct Sidebar {
    pub open: bool,
    root: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    /// First row shown: rows above it are scrolled out.
    scroll: usize,
    selected: Option<PathBuf>,
    hover: Option<usize>,
}

impl Sidebar {
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Shows the tree of `root`. Returns whether it changed.
    pub fn set_root(&mut self, root: PathBuf) -> bool {
        if self.root.as_ref() == Some(&root) {
            return false;
        }
        self.expanded.clear();
        self.expanded.insert(root.clone());
        self.root = Some(root);
        self.scroll = 0;
        self.selected = None;
        self.refresh();
        true
    }

    /// Reads the folders again, keeping which ones are open.
    pub fn refresh(&mut self) {
        self.rows.clear();
        let Some(root) = self.root.clone() else { return };
        let name = root
            .file_name()
            .map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        let expanded = self.expanded.contains(&root);
        self.rows.push(Row { path: root.clone(), name, depth: 0, is_dir: true, expanded });
        if expanded {
            self.push_children(&root, 1);
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(1));
        self.hover = None;
    }

    fn push_children(&mut self, dir: &Path, depth: usize) {
        for (path, is_dir) in list_dir(dir) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let expanded = is_dir && self.expanded.contains(&path);
            self.rows.push(Row {
                path: path.clone(),
                name: name.unwrap_or_default(),
                depth,
                is_dir,
                expanded,
            });
            if expanded {
                self.push_children(&path, depth + 1);
            }
        }
    }

    /// Opens or closes the folder of row `index`; a file is only selected.
    pub fn click(&mut self, index: usize) {
        let Some(row) = self.rows.get(index) else { return };
        self.selected = Some(row.path.clone());
        if row.is_dir {
            let path = row.path.clone();
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            self.refresh();
        }
    }

    /// Moves the rows by `lines` (positive: up, like the terminal's wheel).
    pub fn scroll(&mut self, lines: i32, area: Rect, scale: f32) {
        let visible = (area.h - TOP_PAD * scale) / (ROW_HEIGHT * scale).round();
        let max = self.rows.len().saturating_sub(visible.floor().max(1.0) as usize);
        let next = self.scroll as i64 - i64::from(lines);
        self.scroll = next.clamp(0, max as i64) as usize;
    }

    /// The row at `(x, y)` when the sidebar fills `area`.
    pub fn row_at(&self, area: Rect, scale: f32, x: f32, y: f32) -> Option<usize> {
        if !area.contains(x, y) {
            return None;
        }
        let top = area.y + (TOP_PAD * scale).round();
        if y < top {
            return None;
        }
        let index = self.scroll + ((y - top) / (ROW_HEIGHT * scale).round()) as usize;
        (index < self.rows.len()).then_some(index)
    }

    /// Sets the row under the pointer. Returns whether it changed.
    pub fn set_hover(&mut self, row: Option<usize>) -> bool {
        let changed = self.hover != row;
        self.hover = row;
        changed
    }

    pub fn paint(&self, p: &mut Painter<'_>, theme: &Theme, area: Rect, scale: f32) {
        let s = |v: f32| (v * scale).round();
        p.rect(area.x + area.w - 1.0, area.y, 1.0, area.h, theme.border);
        let style = TextStyle { font: FontKind::Ui, size: s(FONT_SIZE), color: theme.foreground };
        let text_h = p.line_height(style);
        let row_h = s(ROW_HEIGHT);
        let icon_box = s(16.0);
        let right = area.x + area.w - s(LEFT_PAD);

        let mut y = area.y + s(TOP_PAD);
        for (index, row) in self.rows.iter().enumerate().skip(self.scroll) {
            if y + row_h > area.y + area.h {
                break;
            }
            let line = Rect::new(area.x + s(4.0), y, area.w - s(8.0) - 1.0, row_h);
            // The row's color, also what the icons are hollowed with.
            let behind = if self.selected.as_ref() == Some(&row.path) {
                p.rounded_rect(line, s(4.0), theme.surface, 1.0);
                theme.surface
            } else if self.hover == Some(index) {
                p.rounded_rect(line, s(4.0), theme.surface, 0.5);
                theme.background.mix(theme.surface, 0.5)
            } else {
                theme.background
            };

            let mut x = area.x + s(LEFT_PAD) + row.depth as f32 * s(INDENT);
            let slot = |x: f32| Rect::new(x, y, icon_box, row_h);
            if row.is_dir {
                icons::chevron(p, slot(x), s(14.0), row.expanded, theme.muted);
            }
            x += icon_box;
            let (icon_rect, size) = (slot(x), s(15.0));
            if row.is_dir {
                icons::folder(p, icon_rect, size, theme.muted, behind);
            } else if icons::is_markdown(&row.path) {
                icons::markdown(p, icon_rect, size, theme.muted, behind);
            } else {
                icons::file(p, icon_rect, size, theme.muted, behind);
            }
            x += icon_box + s(6.0);
            if x < right {
                p.text_clipped(
                    x,
                    y + ((row_h - text_h) / 2.0).round(),
                    &row.name,
                    style,
                    right - x,
                );
            }
            y += row_h;
        }
    }
}

/// What is in `dir`: folders first, then files, each by name ignoring case.
fn list_dir(dir: &Path) -> Vec<(PathBuf, bool)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut items: Vec<(PathBuf, bool)> = entries
        .flatten()
        .take(MAX_ENTRIES)
        .map(|entry| {
            // Follows links: a link to a folder opens like one.
            let is_dir = entry.path().is_dir();
            (entry.path(), is_dir)
        })
        .collect();
    items.sort_by_cached_key(|(path, is_dir)| {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
        (!is_dir, name)
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_tree(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lytra-term-sidebar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["src/inner", "Docs", "assets"] {
            std::fs::create_dir_all(dir.join(sub)).expect("dirs");
        }
        for file in ["b.txt", "A.md", "src/main.rs", "src/inner/deep.rs"] {
            std::fs::write(dir.join(file), "").expect("file");
        }
        dir
    }

    fn names(sidebar: &Sidebar) -> Vec<(usize, &str)> {
        sidebar.rows().iter().map(|r| (r.depth, r.name.as_str())).collect()
    }

    #[test]
    fn folders_come_first_and_names_ignore_case() {
        let root = temp_tree("order");
        let mut sidebar = Sidebar::default();
        assert!(sidebar.set_root(root.clone()));
        let top = names(&sidebar);
        assert_eq!(top[0].0, 0, "the folder itself on top");
        assert_eq!(&top[1..], [(1, "assets"), (1, "Docs"), (1, "src"), (1, "A.md"), (1, "b.txt")]);
        assert!(!sidebar.set_root(root), "same folder: nothing to do");
    }

    #[test]
    fn clicking_a_folder_opens_and_closes_it() {
        let root = temp_tree("click");
        let mut sidebar = Sidebar::default();
        sidebar.set_root(root);
        let src = sidebar.rows().iter().position(|r| r.name == "src").expect("src");
        sidebar.click(src);
        let rows = names(&sidebar);
        assert_eq!(&rows[src..src + 3], [(1, "src"), (2, "inner"), (2, "main.rs")]);

        // Open folders stay open when the tree is read again.
        sidebar.click(src + 1);
        sidebar.refresh();
        assert_eq!(names(&sidebar)[src + 2], (3, "deep.rs"));

        sidebar.click(src);
        assert_eq!(names(&sidebar).len(), 6, "closed again");
    }

    #[test]
    fn rows_are_found_under_the_pointer_and_scroll() {
        let root = temp_tree("hit");
        let mut sidebar = Sidebar::default();
        sidebar.set_root(root);
        let area = Rect::new(0.0, 40.0, 240.0, 8.0 + 3.0 * 24.0);
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 8.0 + 1.0), Some(0));
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 8.0 + 24.0 * 2.0 + 1.0), Some(2));
        assert_eq!(sidebar.row_at(area, 1.0, 300.0, 60.0), None, "right of the sidebar");

        // 6 rows, 3 fit: scrolls at most 3 down.
        sidebar.scroll(-10, area, 1.0);
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 8.0 + 1.0), Some(3));
        sidebar.scroll(10, area, 1.0);
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 8.0 + 1.0), Some(0));
    }
}
