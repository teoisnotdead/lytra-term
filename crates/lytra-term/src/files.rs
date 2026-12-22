//! The file panel at the right of a tab: the files picked in the sidebar,
//! one tab each, editable, like Warp's.
//!
//! Where everything goes ([`Files::layout`], [`Files::hit`]) and what keys
//! do are plain data and unit-tested; only [`Files::paint`] draws. The text
//! itself is a [`Buffer`].

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use lytra_ui_core::{CellSize, Rect};
use lytra_ui_markdown::{Markdown, Painted};
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_text::buffer::{self, Buffer, Motion, Pos};
use lytra_ui_theme::Theme;
use lytra_ui_widgets::glyph;
use lytra_ui_widgets::ime::Caret;
use lytra_ui_widgets::tooltip::Tip;

use crate::chrome;

/// Files larger than this are not opened.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// A NUL byte in the start of a file means it is not text.
const SNIFF_BYTES: usize = 8 * 1024;
/// Share of the tab's width the panel takes.
pub const SHARE: f32 = 0.5;
/// Share the editor and Markdown panels take together, both open.
pub const SHARE_BOTH: f32 = 0.62;
/// Sizes in logical pixels (multiplied by the display scale).
const TAB_MAX_WIDTH: f32 = 170.0;
const TAB_MIN_WIDTH: f32 = 56.0;
const TAB_CLOSE_WIDTH: f32 = 26.0;
const PANEL_CLOSE_WIDTH: f32 = 34.0;
const MODE_WIDTH: f32 = 70.0;
/// Space above and below the tab pills, and between them.
const TAB_INSET: f32 = 5.0;
const TAB_GAP: f32 = 4.0;
/// Rough width of a character of a tab name, to size the tab.
const TAB_CHAR_WIDTH: f32 = 7.0;
const MODE_HEIGHT: f32 = 22.0;
const GUTTER_PAD: f32 = 12.0;
const TEXT_PAD: f32 = 16.0;
const TOP_PAD: f32 = 6.0;
const TITLE_FONT_SIZE: f32 = 12.5;
/// Opacity of the band behind the cursor's line.
const CURSOR_LINE: f32 = 0.45;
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
    /// Shown formatted (Markdown in its panel); `None`: the text itself.
    rendered: Option<Rendered>,
}

/// A Markdown file shown formatted.
#[derive(Debug)]
struct Rendered {
    md: Markdown,
    /// Pixels scrolled down.
    scroll: f32,
    /// What the last frame drew: heights, links, headings.
    painted: RefCell<Painted>,
}

impl Rendered {
    fn new(text: &str, scroll: f32) -> Self {
        Self { md: lytra_ui_markdown::parse(text), scroll, painted: RefCell::default() }
    }

    /// Scrolls by `dy` pixels (positive: down), within the document.
    fn scroll_by(&mut self, dy: f32) {
        let painted = self.painted.borrow();
        let max = (painted.height - painted.view).max(0.0);
        self.scroll = (self.scroll + dy).clamp(0.0, max);
    }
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
        Self {
            path: path.to_owned(),
            name,
            content: load(path),
            scroll: 0,
            hscroll: 0,
            rendered: None,
        }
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

    /// Shows the file formatted (`true`) or as text. Formatting reads the
    /// text as it is now, saved or not.
    fn set_rendered(&mut self, on: bool) {
        let scroll = self.rendered.as_ref().map_or(0.0, |r| r.scroll);
        self.rendered = match (on, self.buffer()) {
            (true, Some(buffer)) => Some(Rendered::new(&buffer.to_text(), scroll)),
            _ => None,
        };
    }

    pub fn is_rendered(&self) -> bool {
        self.rendered.is_some()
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
        if self.rendered.is_some() {
            self.set_rendered(true);
        }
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
    /// The Markdown panel's switch: "Rendered" and "Raw".
    pub modes: Option<[Rect; 2]>,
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
    /// The switch: `true` for "Rendered".
    Mode(bool),
    Text(Pos),
    /// A link of the formatted Markdown: its index.
    Link(usize),
    /// The panel, nowhere in particular.
    Panel,
}

#[derive(Debug, Default)]
pub struct Files {
    docs: Vec<Doc>,
    active: usize,
    /// The Markdown panel: files open formatted, with a switch to their
    /// text.
    markdown: bool,
}

impl Files {
    pub fn markdown() -> Self {
        Self { markdown: true, ..Self::default() }
    }

    /// A file alone: the header shows its name, not a tab.
    fn title_only(&self) -> bool {
        self.docs.len() == 1
    }

    /// What the pointer on tab `index` shows: alone, the file's full path;
    /// among others, its path from the folder they all share (just the
    /// name when they sit together).
    fn tooltip(&self, index: usize) -> Option<String> {
        let doc = self.docs.get(index)?;
        if self.docs.len() == 1 {
            return Some(doc.path.display().to_string());
        }
        let mut shared = doc.path.parent()?.to_path_buf();
        for other in &self.docs {
            while !other.path.starts_with(&shared) {
                if !shared.pop() {
                    break;
                }
            }
        }
        let relative = doc.path.strip_prefix(&shared).unwrap_or(&doc.path);
        Some(relative.display().to_string())
    }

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
        let mut doc = Doc::open(path);
        if self.markdown {
            doc.set_rendered(true);
        }
        // Next to the current tab, like editors do.
        let at = if self.docs.is_empty() { 0 } else { self.active + 1 };
        self.docs.insert(at, doc);
        self.active = at;
    }

    /// Shows the active file formatted (`true`) or as its text.
    pub fn set_rendered(&mut self, on: bool) {
        if let Some(doc) = self.active_mut() {
            doc.set_rendered(on);
        }
    }

    /// Where link `index` of the active file goes, as written.
    pub fn link(&self, index: usize) -> Option<&str> {
        let rendered = self.active()?.rendered.as_ref()?;
        rendered.md.links.get(index).map(String::as_str)
    }

    /// Scrolls the formatted file to the heading with anchor `slug`.
    /// Returns whether there is one.
    pub fn scroll_to_anchor(&mut self, slug: &str) -> bool {
        let Some(rendered) = self.active_mut().and_then(|d| d.rendered.as_mut()) else {
            return false;
        };
        let top = rendered.painted.borrow().anchors.iter().find(|(s, _)| s == slug).map(|a| a.1);
        let Some(top) = top else { return false };
        let dy = top - rendered.scroll;
        rendered.scroll_by(dy);
        true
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
        // The switch, right of the tabs, in the Markdown panel.
        let modes = self.markdown.then(|| {
            let (w, h) = (s(MODE_WIDTH), s(MODE_HEIGHT));
            let y = header.y + ((header.h - h) / 2.0).round();
            let raw = Rect::new(panel_close.x - s(6.0) - w, y, w, h);
            [Rect { x: raw.x - w, ..raw }, raw]
        });
        let tabs_end = modes.map_or(panel_close.x, |[rendered, _]| rendered.x - s(8.0));
        let (inset, gap) = (s(TAB_INSET), s(TAB_GAP));
        let room = (tabs_end - header.x - gap).max(0.0);
        // Pills a little inside the header, with room between them, each as
        // wide as its name (estimated: the layout cannot measure text),
        // all narrowed together when they do not fit. A Markdown file alone
        // shows only its name: no pill, no X of its own.
        let title_only = self.title_only();
        let close_w = if title_only { 0.0 } else { s(TAB_CLOSE_WIDTH) };
        let natural: Vec<f32> = self
            .docs
            .iter()
            .map(|doc| {
                let text = doc.name.chars().count() as f32 * s(TAB_CHAR_WIDTH);
                (s(10.0) + text + close_w + s(4.0)).clamp(s(TAB_MIN_WIDTH), s(TAB_MAX_WIDTH))
            })
            .collect();
        let wanted: f32 = natural.iter().map(|w| w + gap).sum();
        let shrink = if wanted > room && wanted > 0.0 { room / wanted } else { 1.0 };
        let mut x = header.x + gap;
        let tabs = natural
            .iter()
            .map(|&w| {
                let w = if title_only { room } else { (w * shrink).max(s(TAB_MIN_WIDTH)).floor() };
                let body = Rect::new(x, header.y + inset, w, (header.h - 2.0 * inset).max(0.0));
                x += w + gap;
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
            modes,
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
        if let Some([rendered, raw]) = layout.modes {
            if rendered.contains(x, y) {
                return Hit::Mode(true);
            }
            if raw.contains(x, y) {
                return Hit::Mode(false);
            }
        }
        for (i, (body, close)) in layout.tabs.iter().enumerate() {
            if close.contains(x, y) {
                return Hit::CloseTab(i);
            }
            if body.contains(x, y) {
                return Hit::Tab(i);
            }
        }
        if let Some(rendered) = self.active().and_then(|d| d.rendered.as_ref()) {
            let painted = rendered.painted.borrow();
            let link = painted.links.iter().find(|(rect, _)| rect.contains(x, y));
            return link.map_or(Hit::Panel, |&(_, index)| Hit::Link(index));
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
        if let Some(rendered) = self.active_mut().and_then(|d| d.rendered.as_mut()) {
            return rendered_key(rendered, key, layout);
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

    /// Shows the bytes `range` of `line` in the active file, selected; as
    /// text, also in the Markdown panel: formatted there are no lines.
    pub fn go_to(&mut self, line: usize, range: std::ops::Range<usize>, layout: &Layout) {
        let Some(doc) = self.active_mut() else { return };
        doc.set_rendered(false);
        let Some(buffer) = doc.buffer_mut() else { return };
        buffer.set_cursor(Pos::new(line, range.start), false);
        buffer.set_cursor(Pos::new(line, range.end), true);
        // Not at the very top: with some lines before it.
        doc.scroll = line.min(doc.line_count().saturating_sub(1));
        doc.scroll = doc.scroll.saturating_sub(layout.visible_lines / 3);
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
        if let Some(rendered) = &mut doc.rendered {
            rendered.scroll_by(-(lines as f32) * layout.line_h);
            return;
        }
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
    /// is its blink). Returns the cursor of the text, when it is in view.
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
    ) -> Option<Caret<'_>> {
        self.paint_header(p, theme, layout, scale, hover);
        self.paint_body(p, theme, layout, scale, mono, focused && cursor_on)
    }

    /// What the button under the pointer does, or where the file of the tab
    /// under it is.
    pub fn tip(&self, layout: &Layout, hit: Hit) -> Option<Tip> {
        Some(match hit {
            Hit::Tab(i) => Tip::new(layout.tabs.get(i)?.0, self.tooltip(i)?, None),
            Hit::CloseTab(i) => {
                // The shortcut closes the file being shown.
                let keys = (i == self.active).then_some("Ctrl+W");
                Tip::new(layout.tabs.get(i)?.1, "Close file", keys)
            }
            Hit::ClosePanel => {
                let keys = self.title_only().then_some("Ctrl+W");
                Tip::new(layout.panel_close, "Close panel", keys)
            }
            Hit::Mode(_) | Hit::Text(_) | Hit::Link(_) | Hit::Panel => return None,
        })
    }

    /// The text of the active file, or its formatted view. `show_cursor`: the
    /// cursor shows (the panel has the keyboard, and the blink is on).
    fn paint_body(
        &self,
        p: &mut Painter<'_>,
        theme: &Theme,
        layout: &Layout,
        scale: f32,
        mono: TextStyle,
        show_cursor: bool,
    ) -> Option<Caret<'_>> {
        let s = |v: f32| (v * scale).round();

        let doc = self.active()?;
        if let Some(rendered) = &doc.rendered {
            let area = layout.body;
            let max = {
                let last = rendered.painted.borrow();
                (last.height - area.h).max(0.0)
            };
            let scroll = if max > 0.0 { rendered.scroll.min(max) } else { rendered.scroll };
            let folder = doc.path.parent().map(display_path).unwrap_or_default();
            let title = Some((folder.as_str(), doc.name.as_str()));
            let painted =
                lytra_ui_markdown::paint(p, theme, &rendered.md, area, scroll, scale, title);
            *rendered.painted.borrow_mut() = painted;
            return None;
        }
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
                return None;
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
                p.rounded_rect(band, 0.0, theme.surface, CURSOR_LINE);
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

            if layout.text_w > 0.0 {
                let shown = buffer::visible_columns(line, doc.hscroll, layout.visible_cols);
                p.text_in_columns(layout.text_x, y + dy, shown, mono, char_w);
            }
        }

        // The cursor: a bar, like the input box's.
        let row = cursor.line.wrapping_sub(doc.scroll);
        let column = buffer.column(cursor);
        if row >= layout.visible_lines || column < doc.hscroll {
            return None;
        }
        let x = layout.text_x + (column - doc.hscroll) as f32 * char_w;
        if x >= text_right {
            return None;
        }
        let y = layout.body_top + row as f32 * line_h;
        if show_cursor {
            p.rect(x.round(), y, s(2.0).max(1.0), line_h, theme.accent);
        }
        Some(Caret {
            x,
            y,
            h: line_h,
            left: layout.text_x,
            right: text_right,
            style: mono,
            background: theme.background.mix(theme.surface, CURSOR_LINE),
            column: Some(char_w),
            after: Some(&lines[cursor.line][cursor.col..]),
        })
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
        // The header is the panel's own background, so tabs and text read
        // as one; only the editor keeps a line under it.
        if !self.markdown {
            p.rect(header.x, header.y + header.h - 1.0, header.w, 1.0, theme.border);
        }
        let style = TextStyle { font: FontKind::Ui, size: s(TITLE_FONT_SIZE), color: theme.muted };
        let text_h = p.line_height(style);
        let title_only = self.title_only();

        for (i, (doc, (body, close))) in self.docs.iter().zip(&layout.tabs).enumerate() {
            let active = i == self.active;
            let hovered = matches!(hover, Some(Hit::Tab(h) | Hit::CloseTab(h)) if h == i);
            if title_only {
                let y = body.y + ((body.h - text_h) / 2.0).round();
                let title = TextStyle { color: theme.foreground, ..style };
                let name =
                    if doc.is_dirty() { format!("{} ●", doc.name) } else { doc.name.clone() };
                p.text_clipped(body.x + s(8.0), y, &name, title, body.w - s(8.0));
                continue;
            }
            if active {
                p.rounded_rect(*body, s(6.0), theme.surface.mix(theme.foreground, 0.04), 1.0);
            } else if hovered {
                p.rounded_rect(*body, s(6.0), theme.surface, 0.55);
            }

            let color = if active { theme.foreground } else { theme.muted };
            let x = body.x + s(10.0);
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
                glyph::paint(p, *close, glyph::ICON_CLOSE, s(7.0), color);
            }
        }

        let close = layout.panel_close;
        if hover == Some(Hit::ClosePanel) {
            let size = s(20.0);
            p.rounded_rect(close.centered(size, size), s(4.0), theme.border, 1.0);
        }
        glyph::paint(p, close, glyph::ICON_CLOSE, s(8.0), theme.foreground);

        // The switch between the formatted file and its text.
        if let Some([rendered, raw]) = layout.modes {
            let on = self.active().is_some_and(Doc::is_rendered);
            let track = Rect { w: rendered.w + raw.w, ..rendered };
            // An outlined track: the border box, then the inside over it.
            p.rounded_rect(track, s(6.0), theme.border, 1.0);
            let edge = s(1.0).max(1.0);
            let inside = Rect::new(
                track.x + edge,
                track.y + edge,
                track.w - 2.0 * edge,
                track.h - 2.0 * edge,
            );
            p.rounded_rect(inside, s(6.0) - edge, theme.background, 1.0);
            for (rect, label, selected, mode) in
                [(rendered, "Rendered", on, true), (raw, "Raw", !on, false)]
            {
                let inset = s(2.0);
                let knob = Rect::new(
                    rect.x + inset,
                    rect.y + inset,
                    rect.w - 2.0 * inset,
                    rect.h - 2.0 * inset,
                );
                if selected {
                    p.rounded_rect(knob, s(5.0), theme.surface.mix(theme.foreground, 0.08), 1.0);
                } else if hover == Some(Hit::Mode(mode)) {
                    p.rounded_rect(knob, s(5.0), theme.surface, 0.7);
                }
                let color = if selected { theme.foreground } else { theme.muted };
                let st = TextStyle { color, ..style };
                let at = rect.centered(p.measure(label, st), p.line_height(st));
                p.text(at.x, at.y, label, st);
            }
        }
    }
}

/// A key on a formatted file: it scrolls; nothing edits it.
fn rendered_key(rendered: &mut Rendered, key: DocKey, layout: &Layout) -> KeyResult {
    let line = layout.line_h * 2.0;
    let page = (rendered.painted.borrow().view - line).max(line);
    let dy = match key {
        DocKey::Move(Motion::Up, _) => -line,
        DocKey::Move(Motion::Down, _) => line,
        DocKey::PageUp(_) => -page,
        DocKey::PageDown(_) => page,
        DocKey::Insert(text) if text == " " => page,
        DocKey::Move(Motion::DocStart | Motion::Home, _) => f32::NEG_INFINITY,
        DocKey::Move(Motion::DocEnd | Motion::End, _) => f32::INFINITY,
        DocKey::Escape => return KeyResult::Leave,
        _ => 0.0,
    };
    rendered.scroll_by(dy);
    KeyResult::Done
}

/// A folder or file as shown above formatted Markdown: `~` for the home
/// folder.
pub fn display_path(path: &Path) -> String {
    let home = dirs::home_dir();
    match home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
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

    #[test]
    fn tooltips_show_the_full_path_alone_and_the_shared_folder_apart() {
        let top = temp_file("top.txt", "a");
        let folder = top.parent().expect("folder").join("sub").join("deep");
        std::fs::create_dir_all(&folder).expect("dir");
        let deep = folder.join("deep.txt");
        std::fs::write(&deep, "b").expect("write");

        let mut files = Files::default();
        files.open(&top);
        assert_eq!(files.tooltip(0), Some(top.display().to_string()), "alone: in full");
        files.open(&deep);
        assert_eq!(files.tooltip(0).as_deref(), Some("top.txt"));
        let expected = Path::new("sub").join("deep").join("deep.txt");
        assert_eq!(files.tooltip(1), Some(expected.display().to_string()));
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
