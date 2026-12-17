//! The file panel at the right of a tab: the files picked in the sidebar,
//! one tab each, editable, like Warp's.
//!
//! Where everything goes ([`Files::layout`], [`Files::hit`]) and what keys
//! do are plain data and unit-tested; only [`Files::paint`] draws. The text
//! itself is a [`Buffer`].

use std::path::{Path, PathBuf};

use lytra_term_config::Theme;
use lytra_term_core::{CellSize, Rect};
use lytra_term_render::{FontKind, Painter, TextStyle};

use crate::buffer::{self, Buffer, Motion, Pos};
use crate::chrome;

/// Files larger than this are not opened.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// A NUL byte in the start of a file means it is not text.
const SNIFF_BYTES: usize = 8 * 1024;
/// Share of the tab's width the panel takes.
pub const SHARE: f32 = 0.5;
/// Sizes in logical pixels (multiplied by the display scale).
const TAB_MAX_WIDTH: f32 = 170.0;
const TAB_MIN_WIDTH: f32 = 70.0;
const TAB_CLOSE_WIDTH: f32 = 26.0;
const PANEL_CLOSE_WIDTH: f32 = 34.0;
const GUTTER_PAD: f32 = 12.0;
const TEXT_PAD: f32 = 16.0;
const TOP_PAD: f32 = 6.0;
const TITLE_FONT_SIZE: f32 = 12.5;
/// Columns kept visible right of the cursor when scrolling sideways.
const SIDE_MARGIN_COLS: usize = 4;

/// One open file.
#[derive(Debug)]
pub struct Doc {
    path: PathBuf,
    name: String,
    content: Content,
    /// First line shown.
    scroll: usize,
    /// First column shown.
    hscroll: usize,
}

#[derive(Debug)]
enum Content {
    Text(Buffer),
    /// Why the file cannot be shown.
    Unavailable(String),
}

impl Doc {
    fn open(path: &Path) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        Self { path: path.to_owned(), name, content: load(path), scroll: 0, hscroll: 0 }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_dirty(&self) -> bool {
        matches!(&self.content, Content::Text(b) if b.is_dirty())
    }

    fn buffer(&self) -> Option<&Buffer> {
        match &self.content {
            Content::Text(b) => Some(b),
            Content::Unavailable(_) => None,
        }
    }

    fn buffer_mut(&mut self) -> Option<&mut Buffer> {
        match &mut self.content {
            Content::Text(b) => Some(b),
            Content::Unavailable(_) => None,
        }
    }

    fn line_count(&self) -> usize {
        self.buffer().map_or(0, |b| b.lines().len())
    }

    /// Reads the file again when it has no unsaved changes (a command may
    /// have changed it), keeping the cursor and scroll where they can be.
    fn reload_if_clean(&mut self) -> bool {
        if self.is_dirty() {
            return false;
        }
        let fresh = load(&self.path);
        let same = match (&self.content, &fresh) {
            (Content::Text(old), Content::Text(new)) => old.lines() == new.lines(),
            (Content::Unavailable(a), Content::Unavailable(b)) => a == b,
            _ => false,
        };
        if same {
            return false;
        }
        let cursor = self.buffer().map(Buffer::cursor);
        self.content = fresh;
        if let (Some(cursor), Some(buffer)) = (cursor, self.buffer_mut()) {
            buffer.set_cursor(cursor, false);
        }
        self.scroll = self.scroll.min(self.line_count().saturating_sub(1));
        true
    }
}

/// What a key does in the file panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocKey {
    Move(Motion, bool),
    /// Up or down a page; `true` selects.
    PageUp(bool),
    PageDown(bool),
    Insert(String),
    Newline,
    Tab,
    /// `true`: a whole word.
    Backspace(bool),
    Delete(bool),
    Undo,
    Redo,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Save,
    CloseDoc,
    Escape,
}

/// What [`Files::key`] asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyResult {
    Done,
    /// Put this text in the clipboard.
    Copy(String),
    /// Insert the clipboard's text.
    Paste,
    Save,
    CloseDoc,
    /// Give the keyboard back to the terminal.
    Leave,
}

/// Where the parts of the panel are, for a given area and font.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub header: Rect,
    /// Each tab and its X.
    pub tabs: Vec<(Rect, Rect)>,
    pub panel_close: Rect,
    gutter_right: f32,
    text_x: f32,
    text_w: f32,
    body_top: f32,
    body: Rect,
    line_h: f32,
    char_w: f32,
    visible_lines: usize,
    visible_cols: usize,
}

/// What is under the pointer in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Tab(usize),
    CloseTab(usize),
    ClosePanel,
    Text(Pos),
    /// The panel, nowhere in particular.
    Panel,
}

#[derive(Debug, Default)]
pub struct Files {
    docs: Vec<Doc>,
    active: usize,
}

impl Files {
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn active(&self) -> Option<&Doc> {
        self.docs.get(self.active)
    }

    fn active_mut(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.active)
    }

    /// Shows `path`, opening a tab for it unless it has one.
    pub fn open(&mut self, path: &Path) {
        if let Some(index) = self.docs.iter().position(|d| d.path == path) {
            self.active = index;
            return;
        }
        // Next to the current tab, like editors do.
        let at = if self.docs.is_empty() { 0 } else { self.active + 1 };
        self.docs.insert(at, Doc::open(path));
        self.active = at;
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn select(&mut self, index: usize) {
        if index < self.docs.len() {
            self.active = index;
        }
    }

    /// Tab of the file at `path`.
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.docs.iter().position(|d| d.path == path)
    }

    pub fn doc(&self, index: usize) -> Option<&Doc> {
        self.docs.get(index)
    }

    /// Closes tab `index`, unsaved changes and all: ask first.
    pub fn close(&mut self, index: usize) {
        if index >= self.docs.len() {
            return;
        }
        self.docs.remove(index);
        if self.active > index || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    /// The files with unsaved changes.
    pub fn dirty(&self) -> impl Iterator<Item = &Doc> {
        self.docs.iter().filter(|d| d.is_dirty())
    }

    /// Writes the active file. Returns its name.
    pub fn save(&mut self) -> std::io::Result<String> {
        self.save_at(self.active)
    }

    /// Writes the file of tab `index`. Returns its name.
    pub fn save_at(&mut self, index: usize) -> std::io::Result<String> {
        let Some(doc) = self.docs.get_mut(index) else { return Ok(String::new()) };
        let Content::Text(buffer) = &mut doc.content else { return Ok(doc.name.clone()) };
        std::fs::write(&doc.path, buffer.to_text())?;
        buffer.mark_saved();
        Ok(doc.name.clone())
    }

    /// Writes every file with unsaved changes. On failure, says which file
    /// and why.
    pub fn save_dirty(&mut self) -> Result<(), String> {
        for index in 0..self.docs.len() {
            if self.docs[index].is_dirty() {
                self.save_at(index).map_err(|err| format!("{}: {err}", self.docs[index].name))?;
            }
        }
        Ok(())
    }

    /// Reads again the files without unsaved changes. Returns whether any
    /// changed.
    pub fn reload_clean(&mut self) -> bool {
        // Every file is read: no stopping at the first that changed.
        let mut changed = false;
        for doc in &mut self.docs {
            changed |= doc.reload_if_clean();
        }
        changed
    }

    // --- Layout ------------------------------------------------------------

    pub fn layout(&self, area: Rect, scale: f32, cell: CellSize) -> Layout {
        let s = |v: f32| (v * scale).round();
        let header = Rect { h: s(chrome::PANE_HEADER_HEIGHT), ..area };
        let panel_close = Rect {
            x: header.x + header.w - s(PANEL_CLOSE_WIDTH),
            w: s(PANEL_CLOSE_WIDTH),
            ..header
        };
        let room = (panel_close.x - header.x).max(0.0);
        let count = self.docs.len().max(1) as f32;
        let tab_w = (room / count).clamp(s(TAB_MIN_WIDTH), s(TAB_MAX_WIDTH)).floor();
        let close_w = s(TAB_CLOSE_WIDTH);
        let tabs = (0..self.docs.len())
            .map(|i| {
                let body = Rect { x: header.x + i as f32 * tab_w, w: tab_w, ..header };
                let close = Rect { x: body.x + body.w - close_w, w: close_w, ..body };
                (body, close)
            })
            .collect();

        let (line_h, char_w) = (cell.height, cell.width.max(1.0));
        let digits = self.active().map_or(1, |d| d.line_count().max(1).to_string().len());
        let gutter_right = area.x + s(GUTTER_PAD) + char_w * digits.max(2) as f32;
        let text_x = gutter_right + s(TEXT_PAD);
        let text_w = (area.x + area.w - text_x - s(GUTTER_PAD)).max(0.0);
        let body_top = header.y + header.h + s(TOP_PAD);
        let body = Rect::new(area.x, header.y + header.h, area.w, (area.h - header.h).max(0.0));
        let visible_lines = ((area.y + area.h - body_top) / line_h).floor().max(1.0) as usize;
        let visible_cols = (text_w / char_w).floor().max(1.0) as usize;
        Layout {
            header,
            tabs,
            panel_close,
            gutter_right,
            text_x,
            text_w,
            body_top,
            body,
            line_h,
            char_w,
            visible_lines,
            visible_cols,
        }
    }

    pub fn hit(&self, layout: &Layout, x: f32, y: f32) -> Hit {
        if layout.panel_close.contains(x, y) {
            return Hit::ClosePanel;
        }
        for (i, (body, close)) in layout.tabs.iter().enumerate() {
            if close.contains(x, y) {
                return Hit::CloseTab(i);
            }
            if body.contains(x, y) {
                return Hit::Tab(i);
            }
        }
        if layout.body.contains(x, y)
            && let Some(pos) = self.pos_at(layout, x, y)
        {
            return Hit::Text(pos);
        }
        Hit::Panel
    }

    /// The text position at `(x, y)`, clamped to the text: also works while
    /// a drag goes past the panel's edges.
    pub fn pos_at(&self, layout: &Layout, x: f32, y: f32) -> Option<Pos> {
        let doc = self.active()?;
        let buffer = doc.buffer()?;
        let row = ((y - layout.body_top) / layout.line_h).floor().max(0.0) as usize;
        let line = (doc.scroll + row).min(buffer.lines().len() - 1);
        let column = ((x - layout.text_x) / layout.char_w).round().max(0.0) as usize;
        Some(buffer.pos_at_column(line, doc.hscroll + column))
    }

    // --- Editing -----------------------------------------------------------

    /// Applies `key` to the active file; `layout` says how much is visible,
    /// to scroll so the cursor stays in view.
    pub fn key(&mut self, key: DocKey, layout: &Layout) -> KeyResult {
        let page = layout.visible_lines.saturating_sub(1).max(1);
        match key {
            DocKey::Save => return KeyResult::Save,
            DocKey::CloseDoc => return KeyResult::CloseDoc,
            DocKey::Paste => return KeyResult::Paste,
            _ => {}
        }
        let Some(doc) = self.active_mut() else { return KeyResult::Leave };
        let Some(buffer) = doc.buffer_mut() else {
            return if key == DocKey::Escape { KeyResult::Leave } else { KeyResult::Done };
        };
        let result = match key {
            DocKey::Move(motion, select) => {
                buffer.move_cursor(motion, select);
                KeyResult::Done
            }
            DocKey::PageUp(select) => {
                buffer.move_cursor(Motion::PageUp(page), select);
                KeyResult::Done
            }
            DocKey::PageDown(select) => {
                buffer.move_cursor(Motion::PageDown(page), select);
                KeyResult::Done
            }
            DocKey::Insert(text) => {
                buffer.insert(&text);
                KeyResult::Done
            }
            DocKey::Newline => {
                buffer.newline();
                KeyResult::Done
            }
            DocKey::Tab => {
                buffer.tab();
                KeyResult::Done
            }
            DocKey::Backspace(word) => {
                buffer.backspace(word);
                KeyResult::Done
            }
            DocKey::Delete(word) => {
                buffer.delete(word);
                KeyResult::Done
            }
            DocKey::Undo => {
                buffer.undo();
                KeyResult::Done
            }
            DocKey::Redo => {
                buffer.redo();
                KeyResult::Done
            }
            DocKey::SelectAll => {
                buffer.select_all();
                KeyResult::Done
            }
            DocKey::Copy => buffer.selected_text().map_or(KeyResult::Done, KeyResult::Copy),
            DocKey::Cut => buffer.cut().map_or(KeyResult::Done, KeyResult::Copy),
            // Escape drops a selection first; then leaves.
            DocKey::Escape if buffer.selection().is_some() => {
                let cursor = buffer.cursor();
                buffer.set_cursor(cursor, false);
                KeyResult::Done
            }
            DocKey::Escape => KeyResult::Leave,
            DocKey::Save | DocKey::CloseDoc | DocKey::Paste => KeyResult::Done,
        };
        self.reveal_cursor(layout);
        result
    }

    /// Pastes `text` in the active file.
    pub fn paste(&mut self, text: &str, layout: &Layout) {
        if let Some(buffer) = self.active_mut().and_then(Doc::buffer_mut) {
            buffer.insert(text);
        }
        self.reveal_cursor(layout);
    }

    /// A click (or, with `select`, a drag or Shift+click) at `pos`.
    pub fn click(&mut self, pos: Pos, select: bool, layout: &Layout) {
        if let Some(buffer) = self.active_mut().and_then(Doc::buffer_mut) {
            buffer.set_cursor(pos, select);
        }
        self.reveal_cursor(layout);
    }

    pub fn select_word(&mut self, pos: Pos) {
        if let Some(buffer) = self.active_mut().and_then(Doc::buffer_mut) {
            buffer.select_word(pos);
        }
    }

    /// Moves the view by `lines` (positive: up), leaving the cursor.
    pub fn scroll(&mut self, lines: i32, layout: &Layout) {
        let Some(doc) = self.active_mut() else { return };
        let max = doc.line_count().saturating_sub(layout.visible_lines.max(1));
        doc.scroll = (doc.scroll as i64 - i64::from(lines)).clamp(0, max as i64) as usize;
    }

    /// Scrolls so the cursor is in view.
    fn reveal_cursor(&mut self, layout: &Layout) {
        let Some(doc) = self.active_mut() else { return };
        let Some(buffer) = doc.buffer() else { return };
        let cursor = buffer.cursor();
        let column = buffer.column(cursor);
        let visible = layout.visible_lines.max(1);
        if cursor.line < doc.scroll {
            doc.scroll = cursor.line;
        } else if cursor.line >= doc.scroll + visible {
            doc.scroll = cursor.line + 1 - visible;
        }
        let cols = layout.visible_cols.max(1);
        if column < doc.hscroll {
            doc.hscroll = column.saturating_sub(SIDE_MARGIN_COLS);
        } else if column >= doc.hscroll + cols {
            doc.hscroll = column + SIDE_MARGIN_COLS.min(cols / 2) + 1 - cols;
        }
    }

    // --- Drawing -----------------------------------------------------------

    /// Draws the panel in `area`, laid out as `layout`, its text in `mono`.
    /// `focused`: the keyboard is here, so the cursor shows (`cursor_on`
    /// is its blink).
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        layout: &Layout,
        scale: f32,
        mono: TextStyle,
        focused: bool,
        cursor_on: bool,
        hover: Option<Hit>,
    ) {
        let s = |v: f32| (v * scale).round();
        self.paint_header(p, theme, layout, scale, hover);

        let Some(doc) = self.active() else { return };
        let buffer = match &doc.content {
            Content::Text(buffer) => buffer,
            Content::Unavailable(why) => {
                let style =
                    TextStyle { font: FontKind::Ui, size: s(TITLE_FONT_SIZE), color: theme.muted };
                let x = layout.body.x + s(TEXT_PAD);
                p.text_clipped(
                    x,
                    layout.body_top + s(8.0),
                    why,
                    style,
                    layout.body.w - 2.0 * s(TEXT_PAD),
                );
                return;
            }
        };

        let (line_h, char_w) = (layout.line_h, layout.char_w);
        let dy = ((line_h - p.line_height(mono)) / 2.0).round();
        let cursor = buffer.cursor();
        let selection = buffer.selection();
        let text_right = layout.text_x + layout.text_w;
        // Screen x of display column `col`, kept within the text area.
        let x_of = |col: usize| {
            let x = layout.text_x + (col as f32 - doc.hscroll as f32) * char_w;
            x.clamp(layout.text_x, text_right)
        };

        let gutter = TextStyle { color: theme.muted, ..mono };
        let lines = buffer.lines();
        let last = (doc.scroll + layout.visible_lines).min(lines.len());
        for (i, line) in lines.iter().enumerate().take(last).skip(doc.scroll) {
            let y = layout.body_top + (i - doc.scroll) as f32 * line_h;
            let is_cursor_line = i == cursor.line;

            if is_cursor_line && selection.is_none() {
                let band = Rect::new(layout.body.x, y, layout.body.w, line_h);
                p.rounded_rect(band, 0.0, theme.surface, 0.45);
            }
            if let Some((start, end)) = selection
                && (start.line..=end.line).contains(&i)
            {
                let from = if i == start.line { buffer.column(start) } else { 0 };
                let width = buffer::display_width(line);
                let to = if i == end.line { buffer.column(end) } else { width + 1 };
                let (x0, x1) = (x_of(from), x_of(to));
                if x1 > x0 {
                    p.rect(x0, y, x1 - x0, line_h, theme.selection);
                }
            }

            // The line number, brighter on the cursor's line.
            let number = (i + 1).to_string();
            let number_style = if is_cursor_line { mono } else { gutter };
            let number_x = layout.gutter_right - char_w * number.len() as f32;
            p.text(number_x, y + dy, &number, number_style);

            let shown: String = buffer::expand_tabs(line).chars().skip(doc.hscroll).collect();
            if !shown.is_empty() && layout.text_w > 0.0 {
                p.text_clipped(layout.text_x, y + dy, &shown, mono, layout.text_w);
            }
        }

        // The cursor: a bar, like the input box's.
        let row = cursor.line.wrapping_sub(doc.scroll);
        let column = buffer.column(cursor);
        if focused && cursor_on && row < layout.visible_lines && column >= doc.hscroll {
            let x = layout.text_x + (column - doc.hscroll) as f32 * char_w;
            if x < text_right {
                let y = layout.body_top + row as f32 * line_h;
                p.rect(x.round(), y, s(2.0).max(1.0), line_h, theme.accent);
            }
        }
    }

    fn paint_header(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        layout: &Layout,
        scale: f32,
        hover: Option<Hit>,
    ) {
        let s = |v: f32| (v * scale).round();
        let header = layout.header;
        p.rect(header.x, header.y, header.w, header.h, theme.background.mix(theme.surface, 0.5));
        p.rect(header.x, header.y + header.h - 1.0, header.w, 1.0, theme.border);
        let style = TextStyle { font: FontKind::Ui, size: s(TITLE_FONT_SIZE), color: theme.muted };
        let text_h = p.line_height(style);

        for (i, (doc, (body, close))) in self.docs.iter().zip(&layout.tabs).enumerate() {
            let active = i == self.active;
            let hovered = matches!(hover, Some(Hit::Tab(h) | Hit::CloseTab(h)) if h == i);
            if active {
                p.rect(body.x, body.y, body.w, body.h, theme.background);
                p.rect(body.x, body.y, body.w, s(2.0).max(2.0), theme.accent);
            } else if hovered {
                p.rounded_rect(*body, 0.0, theme.surface, 0.6);
            }
            p.rect(body.x + body.w - 1.0, body.y + s(7.0), 1.0, body.h - s(14.0), theme.border);

            let color = if active { theme.foreground } else { theme.muted };
            let x = body.x + s(12.0);
            let room = (close.x - x).max(0.0);
            let y = body.y + ((body.h - text_h) / 2.0).round();
            p.text_clipped(x, y, &doc.name, TextStyle { color, ..style }, room);

            // A dot for unsaved changes; the X when the pointer is on the
            // tab.
            let close_hovered = hover == Some(Hit::CloseTab(i));
            if doc.is_dirty() && !hovered {
                let dot = s(8.0);
                p.rounded_rect(close.centered(dot, dot), dot / 2.0, color, 1.0);
            } else if active || hovered {
                if close_hovered {
                    let size = s(18.0);
                    p.rounded_rect(close.centered(size, size), s(4.0), theme.border, 1.0);
                }
                chrome::button_icon(p, *close, chrome::ICON_CLOSE, s(7.0), color);
            }
        }

        let close = layout.panel_close;
        if hover == Some(Hit::ClosePanel) {
            let size = s(20.0);
            p.rounded_rect(close.centered(size, size), s(4.0), theme.border, 1.0);
        }
        chrome::button_icon(p, close, chrome::ICON_CLOSE, s(8.0), theme.foreground);
    }
}

fn load(path: &Path) -> Content {
    let too_big = std::fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_BYTES);
    if too_big {
        return Content::Unavailable("This file is too large to open.".into());
    }
    match std::fs::read(path) {
        Ok(bytes) if bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0) => {
            Content::Unavailable("This file is not text.".into())
        }
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Content::Text(Buffer::from_text(&text)),
            // Saving would change the bytes it could not read.
            Err(_) => Content::Unavailable("This file is not UTF-8 text.".into()),
        },
        Err(err) => Content::Unavailable(format!("Could not read the file: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lytra-term-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write");
        path
    }

    fn layout(files: &Files) -> Layout {
        let cell = CellSize { width: 8.0, height: 16.0 };
        files.layout(Rect::new(500.0, 40.0, 500.0, 30.0 + 6.0 + 10.0 * 16.0), 1.0, cell)
    }

    #[test]
    fn opening_files_adds_tabs_once() {
        let a = temp_file("a.txt", "a");
        let b = temp_file("b.txt", "b");
        let mut files = Files::default();
        files.open(&a);
        files.open(&b);
        files.open(&a);
        assert_eq!(files.docs.len(), 2);
        assert_eq!(files.active().map(Doc::name), Some("a.txt"));
    }

    #[test]
    fn editing_saving_and_closing() {
        let path = temp_file("edit.txt", "hello\r\n");
        let mut files = Files::default();
        files.open(&path);
        let l = layout(&files);
        files.key(DocKey::Move(Motion::End, false), &l);
        files.key(DocKey::Insert("!".into()), &l);
        assert!(files.active().is_some_and(Doc::is_dirty));

        assert_eq!(files.dirty().count(), 1);
        assert_eq!(files.index_of(&path), Some(0));
        files.save_dirty().expect("saved");
        assert_eq!(files.dirty().count(), 0);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "hello!\r\n");
        files.key(DocKey::Insert("?".into()), &l);
        assert_eq!(files.save().expect("saved"), "edit.txt");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "hello!?\r\n");
        files.close(0);
        assert!(files.is_empty());
    }

    #[test]
    fn clean_files_follow_the_disk_and_dirty_ones_do_not() {
        let path = temp_file("reload.txt", "one");
        let mut files = Files::default();
        files.open(&path);
        std::fs::write(&path, "two").expect("write");
        assert!(files.reload_clean());
        let l = layout(&files);
        files.key(DocKey::Insert("x".into()), &l);
        std::fs::write(&path, "three").expect("write");
        assert!(!files.reload_clean(), "unsaved changes win");
    }

    #[test]
    fn clicks_find_tabs_and_text_positions() {
        let path = temp_file("hit.txt", "abcdef\nxy");
        let mut files = Files::default();
        files.open(&path);
        let l = layout(&files);
        assert_eq!(files.hit(&l, 510.0, 50.0), Hit::Tab(0));
        assert_eq!(files.hit(&l, 995.0, 50.0), Hit::ClosePanel);
        // Line 2, past its end: its end.
        let y = l.body_top + 16.0 + 4.0;
        assert_eq!(files.hit(&l, l.text_x + 8.0 * 10.0, y), Hit::Text(Pos::new(1, 2)));
        assert_eq!(
            files.hit(&l, l.text_x + 8.0 * 2.0 + 1.0, l.body_top + 1.0),
            Hit::Text(Pos::new(0, 2))
        );
    }

    #[test]
    fn the_view_follows_the_cursor() {
        let text: String = (0..50).map(|i| format!("line {i}\n")).collect();
        let path = temp_file("scroll.txt", &text);
        let mut files = Files::default();
        files.open(&path);
        let l = layout(&files);
        files.key(DocKey::Move(Motion::DocEnd, false), &l);
        let doc = files.active().expect("doc");
        assert_eq!(doc.scroll, 50 - l.visible_lines, "last line at the bottom");
        files.key(DocKey::Move(Motion::DocStart, false), &l);
        assert_eq!(files.active().expect("doc").scroll, 0);
    }

    #[test]
    fn non_utf8_and_binary_files_are_not_editable() {
        let latin1 = temp_file("latin1.txt", "");
        std::fs::write(&latin1, b"caf\xe9").expect("write");
        assert!(matches!(load(&latin1), Content::Unavailable(_)));
        let binary = temp_file("bin.dat", "");
        std::fs::write(&binary, b"\x89PNG\0").expect("write");
        assert!(matches!(load(&binary), Content::Unavailable(_)));
    }
}
