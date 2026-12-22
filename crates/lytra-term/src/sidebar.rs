//! The sidebar on the left: a file explorer, like Warp's, and the search in
//! the files (`file_search.rs`). The icons on top switch between them.
//!
//! It shows the folder of the focused shell as a tree. Folders open and
//! close with a click; the app decides what a double click does. The tree
//! (what rows there are, which row is where) is plain data and is
//! unit-tested; only [`Sidebar::paint`] draws.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use lytra_ui_core::Rect;
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_theme::Theme;
use lytra_ui_widgets::glyph::{self, ICON_CLOSE};
use lytra_ui_widgets::icons;
use lytra_ui_widgets::ime::Caret;
use lytra_ui_widgets::tooltip::Tip;

use crate::file_search::FileSearch;
use crate::keymap::{self, Action};

/// Sizes in logical pixels (multiplied by the display scale).
const WIDTH: f32 = 240.0;
/// Narrower than this, the names and the buttons on top do not fit.
const MIN_WIDTH: f32 = 140.0;
const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 16.0;
const LEFT_PAD: f32 = 8.0;
/// The bar with the icons, on top.
const HEADER: f32 = 36.0;
const BUTTON: f32 = 26.0;
const FONT_SIZE: f32 = 12.5;

/// One line of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    /// 0 for the folder at the top, 1 for what is in it, and so on.
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
    /// Left out by `.gitignore`, itself or a folder it is in: shown dimmed.
    pub ignored: bool,
}

/// What the sidebar shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Files,
    Search,
}

/// A button of the bar on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Show(View),
    Close,
}

const BUTTONS: [Button; 3] = [Button::Show(View::Files), Button::Show(View::Search), Button::Close];

#[derive(Debug, Default)]
pub struct Sidebar {
    pub open: bool,
    pub view: View,
    pub search: FileSearch,
    /// Set by dragging its line; `None`: [`WIDTH`].
    width: Option<f32>,
    button_hover: Option<Button>,
    root: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    /// First row shown: rows above it are scrolled out.
    scroll: usize,
    selected: Option<PathBuf>,
    hover: Option<usize>,
}

/// Where `button` is when the sidebar fills `area`.
fn button_rect(button: Button, area: Rect, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round();
    let size = s(BUTTON);
    let x = match button {
        Button::Show(View::Files) => area.x + s(LEFT_PAD),
        Button::Show(View::Search) => area.x + s(LEFT_PAD) + size + s(4.0),
        Button::Close => area.x + area.w - s(LEFT_PAD) - size,
    };
    Rect::new(x, area.y + ((s(HEADER) - size) / 2.0).round(), size, size)
}

impl Sidebar {
    /// In logical pixels.
    pub fn width(&self) -> f32 {
        self.width.unwrap_or(WIDTH)
    }

    /// Makes it `width` wide, within what is usable: at most half of the
    /// window. Returns whether it changed. Both in logical pixels.
    pub fn set_width(&mut self, width: f32, window: f32) -> bool {
        let width = width.min(window / 2.0).max(MIN_WIDTH);
        let changed = width != self.width();
        self.width = Some(width);
        changed
    }

    /// The search box has the keyboard.
    pub fn typing(&self) -> bool {
        self.open && self.view == View::Search && self.search.focused
    }

    /// The part of `area` below the bar with the icons.
    pub fn body(area: Rect, scale: f32) -> Rect {
        let header = (HEADER * scale).round();
        Rect { y: area.y + header, h: (area.h - header).max(0.0), ..area }
    }

    pub fn button_at(area: Rect, scale: f32, x: f32, y: f32) -> Option<Button> {
        BUTTONS.into_iter().find(|&b| button_rect(b, area, scale).contains(x, y))
    }

    /// What the button under the pointer does.
    pub fn tip(&self, area: Rect, scale: f32) -> Option<Tip> {
        let Some(button) = self.button_hover else {
            let searching = self.view == View::Search;
            return searching.then(|| self.search.tip(Self::body(area, scale), scale)).flatten();
        };
        let (label, keys) = match button {
            Button::Show(View::Files) => ("File explorer", None),
            Button::Show(View::Search) => ("Search in files", keymap::keys(Action::FindInFiles)),
            Button::Close => ("Hide sidebar", keymap::keys(Action::ToggleSidebar)),
        };
        Some(Tip::new(button_rect(button, area, scale), label, keys))
    }

    /// Sets the button under the pointer. Returns whether it changed.
    pub fn set_button_hover(&mut self, button: Option<Button>) -> bool {
        let changed = self.button_hover != button;
        self.button_hover = button;
        changed
    }

    fn paint_buttons(&self, p: &mut Painter<'_>, theme: &Theme, area: Rect, scale: f32) {
        let s = |v: f32| (v * scale).round();
        for button in BUTTONS {
            let rect = button_rect(button, area, scale);
            let active = button == Button::Show(self.view);
            let hovered = self.button_hover == Some(button);
            let behind = if active || hovered { theme.surface } else { theme.background };
            p.rounded_rect(rect, s(5.0), behind, 1.0);
            let color = if active || hovered { theme.foreground } else { theme.muted };
            match button {
                Button::Show(View::Files) => icons::file(p, rect, s(15.0), color, behind),
                Button::Show(View::Search) => icons::search(p, rect, s(15.0), color, behind),
                Button::Close => glyph::paint(p, rect, ICON_CLOSE, s(9.0), color),
            }
        }
    }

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
        self.rows.push(Row {
            path: root.clone(),
            name,
            depth: 0,
            is_dir: true,
            expanded,
            ignored: false,
        });
        if expanded {
            self.push_children(&root, 1, false);
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(1));
        self.hover = None;
    }

    /// `dir_ignored`: the folder is ignored, and so is all that is in it.
    fn push_children(&mut self, dir: &Path, depth: usize, dir_ignored: bool) {
        // No need to look inside an ignored folder, often a huge one.
        let kept = if dir_ignored { HashSet::new() } else { not_ignored(dir) };
        for (path, is_dir) in list_dir(dir) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let expanded = is_dir && self.expanded.contains(&path);
            let ignored = path.file_name().is_none_or(|name| !kept.contains(name));
            self.rows.push(Row {
                path: path.clone(),
                name: name.unwrap_or_default(),
                depth,
                is_dir,
                expanded,
                ignored,
            });
            if expanded {
                self.push_children(&path, depth + 1, ignored);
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
        let visible = Self::body(area, scale).h / (ROW_HEIGHT * scale).round();
        let max = self.rows.len().saturating_sub(visible.floor().max(1.0) as usize);
        let next = self.scroll as i64 - i64::from(lines);
        self.scroll = next.clamp(0, max as i64) as usize;
    }

    /// The row at `(x, y)` when the sidebar fills `area`.
    pub fn row_at(&self, area: Rect, scale: f32, x: f32, y: f32) -> Option<usize> {
        if !area.contains(x, y) {
            return None;
        }
        let top = Self::body(area, scale).y;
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

    /// Returns the cursor of the search box, when it shows.
    pub fn paint(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        area: Rect,
        scale: f32,
        cursor_visible: bool,
    ) -> Option<Caret<'_>> {
        p.rect(area.x + area.w - 1.0, area.y, 1.0, area.h, theme.border);
        self.paint_buttons(p, theme, area, scale);
        let body = Self::body(area, scale);
        match self.view {
            View::Files => {
                self.paint_tree(p, theme, body, scale);
                None
            }
            View::Search => {
                Some(self.search.paint(p, theme, body, scale, self.root(), cursor_visible))
            }
        }
    }

    fn paint_tree(&self, p: &mut Painter<'_>, theme: &Theme, area: Rect, scale: f32) {
        let s = |v: f32| (v * scale).round();
        let style = TextStyle { font: FontKind::Ui, size: s(FONT_SIZE), color: theme.foreground };
        let text_h = p.line_height(style);
        let row_h = s(ROW_HEIGHT);
        let icon_box = s(16.0);
        let right = area.x + area.w - s(LEFT_PAD);

        let mut y = area.y;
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

            let (text, icon) = if row.ignored {
                (theme.muted.mix(behind, 0.25), theme.muted.mix(behind, 0.5))
            } else {
                (theme.foreground, theme.muted)
            };

            let mut x = area.x + s(LEFT_PAD) + row.depth as f32 * s(INDENT);
            let slot = |x: f32| Rect::new(x, y, icon_box, row_h);
            if row.is_dir {
                icons::chevron(p, slot(x), s(14.0), row.expanded, icon);
            }
            x += icon_box;
            let (icon_rect, size) = (slot(x), s(15.0));
            if row.is_dir {
                icons::folder(p, icon_rect, size, icon, behind);
            } else {
                icons::for_file(p, &row.path, icon_rect, size, icon, behind);
            }
            x += icon_box + s(6.0);
            if x < right {
                p.text_clipped(
                    x,
                    y + ((row_h - text_h) / 2.0).round(),
                    &row.name,
                    TextStyle { color: text, ..style },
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
        .map(|entry| {
            let path = entry.path();
            // The listing already tells folders from files. Only links are
            // looked up, one by one, which is slow: a link to a folder opens
            // like one.
            let is_dir = match entry.file_type() {
                Ok(kind) if !kind.is_symlink() => kind.is_dir(),
                _ => path.is_dir(),
            };
            (path, is_dir)
        })
        .collect();
    items.sort_by_cached_key(|(path, is_dir)| {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
        (!is_dir, name)
    });
    items
}

/// The names in `dir` that git's ignore files, there or in the folders above,
/// do not leave out.
fn not_ignored(dir: &Path) -> HashSet<OsString> {
    WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(false)
        .ignore(false)
        .require_git(false)
        .build()
        .flatten()
        .filter(|entry| entry.depth() == 1)
        .map(|entry| entry.file_name().to_owned())
        .collect()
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
    fn a_folder_with_thousands_of_files_shows_them_all() {
        let root = temp_tree("many");
        // Written last to first, so that the order of the disk is not enough.
        let files: Vec<String> = (0..2500).map(|i| format!("nota {i:04}.md")).collect();
        for file in files.iter().rev() {
            std::fs::write(root.join(file), "").expect("file");
        }
        std::fs::create_dir(root.join("zz last")).expect("folder");
        let mut sidebar = Sidebar::default();
        sidebar.set_root(root.clone());
        let shown = names(&sidebar);
        assert_eq!(&shown[1..5], [(1, "assets"), (1, "Docs"), (1, "src"), (1, "zz last")]);
        let notes: Vec<&str> =
            shown.iter().map(|(_, name)| *name).filter(|name| name.starts_with("nota")).collect();
        assert_eq!(notes.len(), files.len());
        assert_eq!(notes, files);
        std::fs::remove_dir_all(root).expect("clean up");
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
    fn what_gitignore_leaves_out_is_marked() {
        let root = temp_tree("ignored");
        std::fs::write(root.join(".gitignore"), "/assets/\n*.txt\n!keep.txt\ndeep.rs\n")
            .expect("file");
        for file in ["keep.txt", "assets/logo.svg"] {
            std::fs::write(root.join(file), "").expect("file");
        }
        let mut sidebar = Sidebar::default();
        sidebar.set_root(root.clone());
        for folder in ["assets", "src", "inner"] {
            let row = sidebar.rows().iter().position(|r| r.name == folder).expect("folder");
            sidebar.click(row);
        }
        let ignored = |sidebar: &Sidebar| -> Vec<String> {
            sidebar.rows().iter().filter(|r| r.ignored).map(|r| r.name.clone()).collect()
        };
        assert_eq!(ignored(&sidebar), ["assets", "logo.svg", "deep.rs", "b.txt"]);

        // The rules of the folders above count too.
        sidebar.set_root(root.join("src/inner"));
        assert_eq!(ignored(&sidebar), ["deep.rs"]);
    }

    #[test]
    fn rows_are_found_under_the_pointer_and_scroll() {
        let root = temp_tree("hit");
        let mut sidebar = Sidebar::default();
        sidebar.set_root(root);
        let area = Rect::new(0.0, 40.0, 240.0, 36.0 + 3.0 * 24.0);
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 36.0 + 1.0), Some(0));
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 36.0 + 24.0 * 2.0 + 1.0), Some(2));
        assert_eq!(sidebar.row_at(area, 1.0, 300.0, 60.0), None, "right of the sidebar");

        // 6 rows, 3 fit: scrolls at most 3 down.
        sidebar.scroll(-10, area, 1.0);
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 36.0 + 1.0), Some(3));
        sidebar.scroll(10, area, 1.0);
        assert_eq!(sidebar.row_at(area, 1.0, 10.0, 40.0 + 36.0 + 1.0), Some(0));
    }

    #[test]
    fn its_width_stays_usable() {
        let mut sidebar = Sidebar::default();
        assert_eq!(sidebar.width(), WIDTH);
        assert!(!sidebar.set_width(WIDTH, 1000.0), "the same");
        assert!(sidebar.set_width(320.0, 1000.0));
        assert_eq!(sidebar.width(), 320.0);
        sidebar.set_width(900.0, 1000.0);
        assert_eq!(sidebar.width(), 500.0, "half of the window");
        sidebar.set_width(-20.0, 1000.0);
        assert_eq!(sidebar.width(), MIN_WIDTH);
    }

    #[test]
    fn the_buttons_are_above_the_rows() {
        let area = Rect::new(0.0, 40.0, 240.0, 400.0);
        let at = |x: f32| Sidebar::button_at(area, 1.0, x, 58.0);
        assert_eq!(at(20.0), Some(Button::Show(View::Files)));
        assert_eq!(at(50.0), Some(Button::Show(View::Search)));
        assert_eq!(at(220.0), Some(Button::Close));
        assert_eq!(at(120.0), None);
        assert_eq!(Sidebar::button_at(area, 1.0, 20.0, 80.0), None);
    }
}
